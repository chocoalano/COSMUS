//! Definisi workflow: daftar langkah berurutan yang disimpan sebagai versi. Rencana sebuah run disusun dari sini, dan
//! hanya berisi nilai literal. Persetujuan dan pelaksanaannya bukan urusan crate ini.

mod suggest;

use cosmus_approval::{Action, Digest, Plan, PlanError, Step, Target, canonical};
use cosmus_domain::{
    automation::{LABEL_CHARS, Risk, STEPS_PER_RUN},
    is_readable,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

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
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Definition {
    schema: u32,
    pub steps: Vec<StepDraft>,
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
}

impl Definition {
    pub const fn new(steps: Vec<StepDraft>) -> Self {
        Self { schema: SCHEMA, steps }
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
        self.steps.iter().try_for_each(|step| {
            if step.target_id.is_empty() {
                return Err(FlowError::UnknownTarget);
            }
            if let Some(ask) = &step.ask {
                let is_blank = step.action.value().is_some_and(String::is_empty);
                if !is_blank || !is_readable(ask, LABEL_CHARS) {
                    return Err(FlowError::BadQuestion);
                }
            }
            Ok(blanked(step).check()?)
        })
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

    /// `values` menjawab [`Definition::asks`] dengan urutan yang sama.
    pub fn plan(&self, version_id: &str, targets: &[Target], values: &[String]) -> Result<Plan, FlowError> {
        self.check()?;
        let mut values = values.iter();
        let steps = self.steps.iter().map(|step| {
            let target =
                targets.iter().find(|target| target.id == step.target_id).ok_or(FlowError::UnknownTarget)?;
            let mut action = step.action.clone();
            if let (Some(_), Some(value)) = (&step.ask, action.value_mut()) {
                value.clone_from(values.next().ok_or(FlowError::Values)?);
            }
            Ok(Step { target: target.clone(), action, wait_s: step.wait_s })
        });
        let steps = steps.collect::<Result<_, FlowError>>()?;
        if values.next().is_some() {
            return Err(FlowError::Values);
        }
        let plan = Plan {
            version_id: version_id.to_owned(),
            definition_digest: self.digest().to_string(),
            steps,
            part: None,
        };
        plan.check()?;
        Ok(plan)
    }

    /// Jawaban yang dipakai sebuah rencana, untuk mengajukannya lagi. `None` bila rencananya dari definisi lain.
    pub fn values_in(&self, plan: &Plan) -> Option<Vec<String>> {
        let is_same = plan.definition_digest == self.digest().to_string();
        let answer = |(ordinal, ..): (usize, _, _)| plan.step(ordinal)?.action.value().cloned();
        if is_same { self.asks().map(answer).collect() } else { None }
    }
}

/// Aksi yang diperiksa saat menyimpan. Ketikan lewat layar tidak boleh kosong, tetapi jawabannya baru diisi saat run
/// diajukan, dan di sana diperiksa lagi.
fn blanked(step: &StepDraft) -> Action {
    let mut action = step.action.clone();
    if let (Some(_), Action::ScreenType { value, .. }) = (&step.ask, &mut action) {
        "?".clone_into(value);
    }
    action
}
