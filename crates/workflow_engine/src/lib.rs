//! Definisi workflow: daftar langkah berurutan yang disimpan sebagai versi. Rencana sebuah run disusun dari sini tahap
//! demi tahap, dan hanya berisi nilai literal. Persetujuan dan pelaksanaannya bukan urusan crate ini.

mod stage;
mod steer;
mod suggest;

use cosmus_approval::{Action, Digest, Part, Plan, PlanError, Step, Taken, Target, canonical};
use cosmus_domain::{
    automation::{LABEL_CHARS, Risk, STEPS_PER_RUN},
    is_readable,
    work::{NOTE_CHARS, is_note},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

pub use stage::{Again, Check, NAME_CHARS, SeenText, Stuck, Take, ValueKind, When};
pub use steer::{Moment, Past, PastEnd, Turn, View, describe, log, situation, steering, turn_schema};
pub use suggest::{Offer, SuggestError, answer_schema, instructions};

const SCHEMA: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StepDraft {
    pub target_id: String,
    pub action: Action,
    /// Pertanyaan yang dijawab pengguna setiap kali mengajukan run. Nilai di aksinya harus kosong.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ask: Option<String>,
    /// Berapa detik kontrolnya ditunggu.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_s: Option<u16>,
    /// Hanya untuk langkah membaca: nilai yang diambil dari teksnya.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub take: Option<Take>,
    /// Nama nilai yang ditulis langkah ini. Nilai di aksinya harus kosong.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fill: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<When>,
}

impl StepDraft {
    pub fn new(target_id: impl Into<String>, action: Action) -> Self {
        let target_id = target_id.into();
        Self { target_id, action, ask: None, wait_s: None, take: None, fill: None, when: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    schema: u32,
    pub steps: Vec<StepDraft>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub again: Option<Again>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub report: Option<Report>,
}

/// Tugas yang dibuat sesudah semua langkahnya selesai. Bahannya teks yang dibaca langkah-langkah itu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub instructions: String,
    pub agent_id: String,
    /// Tugas yang dilanjutkan dengan bacaannya. Kosong untuk tugas baru.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub task_id: Option<String>,
}

impl Report {
    pub fn new(instructions: impl Into<String>, agent_id: impl Into<String>) -> Self {
        Self { instructions: instructions.into(), agent_id: agent_id.into(), task_id: None }
    }
}

/// Nasib satu langkah di antara dua versi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    Same,
    Added,
    Removed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum FlowError {
    #[error(transparent)]
    Plan(#[from] PlanError),
    #[error("aplikasi sebuah langkah belum dipilih atau belum diizinkan")]
    UnknownTarget,
    #[error("pertanyaan hanya untuk langkah mengisi teks, dan harus terbaca")]
    BadQuestion,
    #[error("jumlah jawaban tidak sama dengan jumlah pertanyaan")]
    Values,
    #[error("nilai hanya bisa diambil dari langkah membaca, dengan nama yang belum dipakai")]
    BadTake,
    #[error("nilai yang dipakai belum diambil oleh langkah sebelumnya")]
    UnknownValue,
    #[error("syaratnya belum lengkap atau tidak cocok dengan jenis nilainya")]
    BadCondition,
    #[error("bagian yang diulang tidak ada, atau jumlah langkahnya lewat dari 20")]
    BadRepeat,
    #[error("laporan membutuhkan langkah membaca, agen, dan permintaan yang jelas")]
    BadReport,
    #[error(transparent)]
    Stuck(#[from] Stuck),
}

impl Definition {
    pub const fn new(steps: Vec<StepDraft>) -> Self {
        Self { schema: SCHEMA, steps, again: None, report: None }
    }

    #[must_use]
    pub fn reporting(self, report: Option<Report>) -> Self {
        Self { report, ..self }
    }

    /// Menolak field dan versi yang tidak dikenal, supaya tidak ada yang tersimpan tanpa terlihat.
    pub fn read(text: &str) -> Result<Self, FlowError> {
        let stored: Value = serde_json::from_str(text).map_err(|_| PlanError::Unreadable)?;
        let definition = Self::deserialize(&stored).map_err(|_| PlanError::Unreadable)?;
        if definition.schema != SCHEMA || definition.to_json() != canonical(&stored) {
            return Err(PlanError::Unreadable.into());
        }
        definition.check()?;
        Ok(definition)
    }

    pub fn to_json(&self) -> String {
        canonical(&serde_json::to_value(self).expect("definisi hanya berisi teks, angka, dan daftar"))
    }

    pub fn digest(&self) -> Digest {
        Digest::of_text(&self.to_json())
    }

    pub fn check(&self) -> Result<(), FlowError> {
        if !(1..=STEPS_PER_RUN).contains(&self.steps.len()) {
            return Err(PlanError::StepCount.into());
        }
        if self.again.is_some_and(|again| !self.can_repeat(again)) {
            return Err(FlowError::BadRepeat);
        }
        if self.report.as_ref().is_some_and(|report| !self.can_report(report)) {
            return Err(FlowError::BadReport);
        }
        for (index, step) in self.steps.iter().enumerate() {
            if step.target_id.is_empty() {
                return Err(FlowError::UnknownTarget);
            }
            let is_blank = step.action.value().is_some_and(String::is_empty);
            if step.ask.as_ref().is_some_and(|ask| !is_blank || !is_readable(ask, LABEL_CHARS)) {
                return Err(FlowError::BadQuestion);
            }
            if step.fill.is_some() && (!is_blank || step.ask.is_some()) {
                return Err(FlowError::UnknownValue);
            }
            if let Some(take) = &step.take {
                let is_new = !self.takes().any(|(at, other)| at < index && other.name == take.name);
                if !step.action.is_reading() || !is_new || !take.is_clear() {
                    return Err(FlowError::BadTake);
                }
            }
            blanked(step).check()?;
        }
        // Di dalam bagian yang diulang, nilainya harus sudah ada sejak putaran pertama.
        self.steps.iter().enumerate().try_for_each(|(index, step)| {
            let kind_of = |name: &str| {
                let mut before = self.takes().filter(|(at, _)| *at < index);
                before.find(|(_, take)| take.name == name).map(|(_, take)| take.kind)
            };
            if step.fill.as_deref().is_some_and(|name| kind_of(name).is_none()) {
                return Err(FlowError::UnknownValue);
            }
            let Some(when) = &step.when else { return Ok(()) };
            let kind = kind_of(&when.name).ok_or(FlowError::UnknownValue)?;
            if when.is_clear(kind) { Ok(()) } else { Err(FlowError::BadCondition) }
        })
    }

    fn can_report(&self, Report { instructions, agent_id, task_id }: &Report) -> bool {
        self.steps.iter().any(|step| step.action.is_reading())
            && !instructions.trim().is_empty()
            && is_note(instructions, NOTE_CHARS)
            && !agent_id.is_empty()
            && task_id.as_deref() != Some("")
    }

    fn can_repeat(&self, Again { first, last, times }: Again) -> bool {
        let is_there = first >= 1 && first <= last && last <= self.steps.len();
        is_there
            && (2..=STEPS_PER_RUN).contains(&times)
            && self.steps.len() + (last - first + 1) * (times - 1) <= STEPS_PER_RUN
    }

    /// Letak langkah yang mengambil nilai, dan nilainya.
    pub fn takes(&self) -> impl Iterator<Item = (usize, &Take)> {
        self.steps.iter().enumerate().filter_map(|(index, step)| Some((index, step.take.as_ref()?)))
    }

    /// Letak tiap langkah di `steps`, menurut urutan pengerjaannya. Nomor langkah sebuah run mengikuti urutan ini.
    pub fn order(&self) -> Vec<usize> {
        let all = 0..self.steps.len();
        let Some(Again { first, last, times }) = self.again.filter(|again| self.can_repeat(*again)) else {
            return all.collect();
        };
        let again = std::iter::repeat_n(first - 1..last, times - 1).flatten();
        (0..last).chain(again).chain(last..self.steps.len()).collect()
    }

    /// Ada langkah yang baru bisa disusun sesudah langkah sebelumnya selesai membaca.
    pub fn has_stages(&self) -> bool {
        self.steps.iter().any(|step| step.fill.is_some() || step.when.is_some())
    }

    /// Yang terberat dari semua langkahnya.
    pub fn risk(&self) -> Risk {
        self.steps.iter().fold(Risk::ReadOnly, |risk, step| risk.or(step.action.risk()))
    }

    /// Nomor langkah mulai dari 1, pertanyaannya, dan apakah jawabannya boleh lebih dari satu baris.
    pub fn asks(&self) -> impl Iterator<Item = (usize, &str, bool)> {
        self.steps.iter().enumerate().filter_map(|(index, step)| {
            let is_long = step.action.control().is_some_and(|control| control.kind.is_multiline());
            Some((index + 1, step.ask.as_deref()?, is_long))
        })
    }

    /// Semua langkah versi ini dan yang hilang dari `old`, menurut urutannya. Langkah yang diubah sedikit pun tampil
    /// sebagai hilang lalu baru, supaya keduanya terbaca utuh.
    pub fn changes<'a>(&'a self, old: Option<&'a Self>) -> Vec<(Change, &'a StepDraft)> {
        let (new, old) = (&self.steps[..], old.map_or(&[][..], |old| &old.steps));
        // `kept[i][j]`: langkah sama terbanyak antara `old[i..]` dan `new[j..]`.
        let mut kept = vec![vec![0; new.len() + 1]; old.len() + 1];
        for i in (0..old.len()).rev() {
            for j in (0..new.len()).rev() {
                kept[i][j] = if old[i] == new[j] {
                    kept[i + 1][j + 1] + 1
                } else {
                    kept[i + 1][j].max(kept[i][j + 1])
                };
            }
        }
        let (mut i, mut j, mut changes) = (0, 0, Vec::new());
        while i < old.len() || j < new.len() {
            if i < old.len() && j < new.len() && old[i] == new[j] {
                changes.push((Change::Same, &new[j]));
                (i, j) = (i + 1, j + 1);
            } else if i < old.len() && (j == new.len() || kept[i + 1][j] >= kept[i][j + 1]) {
                changes.push((Change::Removed, &old[i]));
                i += 1;
            } else {
                changes.push((Change::Added, &new[j]));
                j += 1;
            }
        }
        changes
    }

    /// Tahap pertama: sampai langkah yang nilainya belum diketahui. `answers` menjawab [`Definition::asks`] dengan
    /// urutan yang sama.
    pub fn plan(&self, version_id: &str, targets: &[Target], answers: &[String]) -> Result<Plan, FlowError> {
        self.stage(version_id, targets, answers, &[], 1)?.ok_or(FlowError::UnknownValue)
    }

    /// Tahap yang dimulai dari langkah nomor `from`, dengan nilai dari `seen`. `None` bila semua sisanya dilewati.
    /// Langkah yang nilai atau syaratnya baru terbaca di tahap ini tidak ikut.
    pub fn stage(
        &self,
        version_id: &str,
        targets: &[Target],
        answers: &[String],
        seen: &[SeenText],
        from: usize,
    ) -> Result<Option<Plan>, FlowError> {
        self.check()?;
        if answers.len() != self.asks().count() {
            return Err(FlowError::Values);
        }
        let order = self.order();
        let (mut steps, mut first, mut skipped) = (Vec::new(), 0, Vec::new());
        for number in from..=order.len() {
            let index = order[number - 1];
            let draft = &self.steps[index];
            let value_of = |name: &str| self.value_of(name, &order[..number - 1], (from, &skipped), seen);
            if let Some(when) = &draft.when {
                let Some((value, kind, _)) = value_of(&when.name)? else { break };
                if !when.holds(kind, &value) {
                    if when.or_stop {
                        return Err(Stuck::Refused.into());
                    }
                    skipped.push(number);
                    continue;
                }
            }
            let mut action = draft.action.clone();
            let mut taken = None;
            if let (Some(name), Some(value)) = (&draft.fill, action.value_mut()) {
                let Some((read, _, at)) = value_of(name)? else { break };
                *value = read;
                taken = Some(Taken { name: name.clone(), number: at });
            }
            if let (Some(_), Some(value)) = (&draft.ask, action.value_mut()) {
                let before = self.steps[..index].iter().filter(|step| step.ask.is_some()).count();
                value.clone_from(&answers[before]);
            }
            let target =
                targets.iter().find(|target| target.id == draft.target_id).ok_or(FlowError::UnknownTarget)?;
            if steps.is_empty() {
                first = number;
            }
            steps.push(Step { target: target.clone(), action, wait_s: draft.wait_s, taken });
        }
        if steps.is_empty() {
            return Ok(None);
        }
        // Yang dilewati sebelum langkah pertamanya sudah terlihat dari nomornya.
        skipped.retain(|number| *number > first);
        let is_whole = first == 1 && steps.len() == order.len();
        let part =
            (!is_whole).then(|| Part { from: first, skipped, total: order.len(), answers: answers.to_vec() });
        let plan = Plan {
            version_id: version_id.to_owned(),
            definition_digest: self.digest().to_string(),
            steps,
            part,
        };
        plan.check()?;
        Ok(Some(plan))
    }

    /// Nilai terbaru dengan nama itu, jenisnya, dan nomor langkah yang membacanya. `None` bila baru akan dibaca di tahap
    /// yang sedang disusun, yaitu sejak langkah `from` selain yang dilewati.
    fn value_of(
        &self,
        name: &str,
        before: &[usize],
        (from, skipped): (usize, &[usize]),
        seen: &[SeenText],
    ) -> Result<Option<(String, ValueKind, usize)>, FlowError> {
        for (at, index) in before.iter().enumerate().rev() {
            let number = at + 1;
            let Some(take) = self.steps[*index].take.as_ref().filter(|take| take.name == name) else {
                continue;
            };
            if number >= from {
                if skipped.contains(&number) {
                    continue;
                }
                return Ok(None);
            }
            if let Some(seen) = seen.iter().find(|seen| seen.number == number) {
                return Ok(Some((take.find(seen)?, take.kind, number)));
            }
        }
        Err(Stuck::Missing.into())
    }

    /// Jawaban yang dipakai sebuah rencana, untuk mengajukannya lagi. `None` bila rencananya dari definisi lain.
    pub fn values_in(&self, plan: &Plan) -> Option<Vec<String>> {
        if plan.definition_digest != self.digest().to_string() {
            return None;
        }
        // Tahap pertama belum tentu memuat semua pertanyaannya.
        if let Some(part) = &plan.part {
            return (part.answers.len() == self.asks().count()).then(|| part.answers.clone());
        }
        let order = self.order();
        let answer = |(ordinal, ..): (usize, _, _)| {
            let at = order.iter().position(|index| index + 1 == ordinal)?;
            plan.step(at + 1)?.action.value().cloned()
        };
        self.asks().map(answer).collect()
    }
}

/// Aksi yang diperiksa saat menyimpan. Ketikan lewat layar tidak boleh kosong, tetapi jawabannya baru diisi saat run
/// diajukan atau tahapnya disusun, dan di sana diperiksa lagi.
fn blanked(step: &StepDraft) -> Action {
    let mut action = step.action.clone();
    if let (true, Action::ScreenType { value, .. }) = (step.ask.is_some() || step.fill.is_some(), &mut action)
    {
        "?".clone_into(value);
    }
    action
}
