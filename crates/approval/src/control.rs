//! Kendali AI: orangnya menyetujui satu tujuan di satu aplikasi, lalu model memilih langkahnya satu per satu. Yang
//! menentukan apakah sebuah langkah berjalan, ditanyakan, atau ditolak adalah kode di sini, bukan modelnya. Aturannya di
//! `docs/06-security.md` bagian "Kendali AI".

use cosmus_domain::{
    automation::{CONTROL_MINUTES, CONTROL_STEPS, GOAL_CHARS, LABEL_CHARS, Purpose},
    is_readable,
    work::Ability,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::{
    Action, App, ApprovedStep, Denied, Digest, Grant, Live, Proof, SeenElement, Standing, Step, StepScope,
    Target, canonical,
    gates::{element_found, ensure, is_within, target_allowed},
    judge_press,
    risk::{asks_first, holds_a_secret},
    standing,
};

const MINUTE_MS: i64 = 60_000;

/// Siapa yang melakukan langkah pilihan modelnya.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Manner {
    /// COSMUS menjalankannya.
    #[default]
    Acts,
    /// COSMUS hanya menandai tempatnya di layar, dan orangnya yang melakukannya. Sesi seperti ini tidak pernah
    /// memperoleh [`ApprovedStep`].
    Points,
}

impl Manner {
    const fn acts(&self) -> bool {
        matches!(self, Self::Acts)
    }
}

/// Yang disetujui untuk satu sesi. Digest-nya mengikat semua isinya, dan untuk model cloud juga menjadi digest
/// pengirimannya.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mandate {
    pub goal: String,
    pub target: Target,
    /// Nama modelnya seperti yang dilihat orangnya.
    pub model: String,
    /// Alamat yang menerima tulisan di jendelanya. Kosong bila modelnya bekerja di perangkat ini.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Sambungan agen coding yang memilih langkahnya, dan yang menerima tulisan di jendelanya. Kosong bila yang memilih
    /// model milik COSMUS.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guest: Option<String>,
    #[serde(default, skip_serializing_if = "Manner::acts")]
    pub manner: Manner,
    /// Jendela aplikasinya direkam di perangkat ini selama sesinya.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub is_recorded: bool,
    pub steps: u8,
    pub minutes: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum MandateError {
    #[error("sesi kendali ini tidak dikenali")]
    Unreadable,
    #[error("tulis tujuannya, paling panjang 2.000 karakter")]
    BadGoal,
    #[error("batasnya 1 sampai 60 langkah dan 1 sampai 30 menit")]
    BadLimits,
    #[error("aplikasi ini tidak dapat diotomasi")]
    Blocked,
}

impl Mandate {
    /// Menolak field yang tidak dikenal, seperti [`Plan::read`](crate::Plan::read).
    pub fn read(text: &str) -> Result<Self, MandateError> {
        let stored: Value = serde_json::from_str(text).map_err(|_| MandateError::Unreadable)?;
        let mandate = Self::deserialize(&stored).map_err(|_| MandateError::Unreadable)?;
        if canonical(&mandate.value()) == canonical(&stored) {
            Ok(mandate)
        } else {
            Err(MandateError::Unreadable)
        }
    }

    pub fn to_json(&self) -> String {
        canonical(&self.value())
    }

    pub fn digest(&self) -> Digest {
        Digest::of(&self.value())
    }

    pub fn check(&self) -> Result<(), MandateError> {
        let goal = self.goal.trim();
        let is_layout = |c: char| matches!(c, '\n' | '\t');
        let is_goal = !goal.is_empty()
            && goal.chars().count() <= GOAL_CHARS
            && goal.chars().all(|c| !c.is_control() || is_layout(c));
        let is_named = |text: &str| is_readable(text, LABEL_CHARS);
        if !is_goal {
            Err(MandateError::BadGoal)
        } else if !CONTROL_STEPS.contains(&self.steps) || !CONTROL_MINUTES.contains(&self.minutes) {
            Err(MandateError::BadLimits)
        } else if !App::is_valid_id(&self.target.app.id)
            || !is_named(&self.model)
            || !self.host.as_deref().is_none_or(is_named)
            || !self
                .guest
                .as_deref()
                .is_none_or(|id| is_named(id) && self.host.is_none() && self.manner.acts())
        {
            Err(MandateError::Unreadable)
        } else if standing(&self.target.app, false) == Standing::Blocked {
            Err(MandateError::Blocked)
        } else {
            Ok(())
        }
    }

    fn value(&self) -> Value {
        serde_json::to_value(self).expect("persetujuan ini hanya berisi teks dan angka")
    }
}

/// Jawaban orangnya, bersama bukti kehadirannya.
#[derive(Debug, Clone)]
pub struct Consent {
    pub principal_id: String,
    pub session_id: String,
    pub at_ms: i64,
    pub proof: Proof,
}

/// Yang tercatat di database untuk satu langkah kendali. Isinya belum dipercaya sampai lolos gerbang.
#[derive(Debug, Clone)]
pub struct ControlCase {
    pub run_id: String,
    pub step_id: String,
    pub mandate: Mandate,
    /// Digest yang disimpan saat orangnya menyetujui sesinya.
    pub mandate_digest: Digest,
    /// Epoch penghentian saat itu.
    pub epoch: i64,
    pub given: Consent,
    pub step: Step,
    /// Digest yang disimpan saat langkahnya diusulkan.
    pub step_digest: Digest,
    /// Langkah yang sudah dijalankan di sesi ini.
    pub done: usize,
    /// Lamanya menunggu jawaban orangnya, yang tidak dihitung sebagai waktu kerja.
    pub waited_ms: i64,
    /// Hanya untuk langkah yang ditanyakan.
    pub consent: Option<Consent>,
    /// Sambungan agen codingnya belum dicabut. Tidak berarti apa pun untuk sesi dengan model milik COSMUS.
    pub is_guest_known: bool,
    pub grant: Grant,
}

/// Yang disetujui bila langkah ini ditanyakan. Terikat pada sesinya, sehingga tidak berlaku di sesi lain.
pub fn control_digest(mandate: &Digest, step_id: &str, step: &Step) -> Digest {
    let step = serde_json::to_value(step).expect("langkah hanya berisi teks");
    Digest::of(&json!({ "mandate": mandate.to_string(), "step_id": step_id, "step": step }))
}

/// Yang harus dilakukan dengan sebuah langkah yang tidak terlarang.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Runs,
    Asks,
}

/// Menilai langkahnya dari yang terlihat sekarang. Yang terlarang ditolak di sini dan di gerbang 10.
pub fn weigh(action: &Action, seen: &SeenElement) -> Result<Weight, Denied> {
    let label = seen.label.as_deref();
    let names = || [label, action.label()].into_iter().flatten();
    if action.value().is_some() && names().any(holds_a_secret) {
        return Err(Denied::SecretField);
    }
    if action.is_press() {
        judge_press(label, seen.around.as_ref())?;
    }
    let is_asked = match action {
        Action::ScreenReply { .. } => true,
        Action::Invoke { .. } | Action::ScreenPress { .. } => asks_first(label, seen.around.as_ref()),
        _ => false,
    };
    Ok(if is_asked { Weight::Asks } else { Weight::Runs })
}

/// Satu-satunya jalan untuk memperoleh [`ApprovedStep`] tanpa persetujuan per langkah. Urutannya sama dengan dua belas
/// gerbang untuk workflow, dan berhenti pada penolakan pertama.
pub fn authorize_control(case: ControlCase, live: &dyn Live) -> Result<ApprovedStep, Denied> {
    let stop = live.stop();
    ensure(!stop.is_engaged && stop.epoch == case.epoch, Denied::Stopped)?;

    let session = live.session().filter(|session| session.is_fresh).ok_or(Denied::SessionNotFresh)?;
    let mut consents = [Some(&case.given), case.consent.as_ref()].into_iter().flatten();
    ensure(consents.all(|consent| consent.session_id == session.id), Denied::SessionChanged)?;

    let lock = live.lock();
    ensure(lock.is_os_interactive && lock.is_app_unlocked, Denied::DeviceLocked)?;

    let mut consents = [Some(&case.given), case.consent.as_ref()].into_iter().flatten();
    let may = |consent: &Consent| {
        live.role_of(&consent.principal_id).is_some_and(|role| role.can(Ability::Approve))
    };
    ensure(consents.all(may), Denied::ApproverNotAllowed)?;

    let is_same = case.mandate.digest() == case.mandate_digest && case.mandate.check().is_ok();
    ensure(is_same, Denied::PlanChanged)?;
    ensure(case.mandate.manner.acts(), Denied::ApprovalRequired)?;
    ensure(case.mandate.guest.is_none() || case.is_guest_known, Denied::GuestRemoved)?;

    let scope = step_in_mandate(&case)?;
    let now = live.now_ms();
    let is_given = case.given.proves(Purpose::AutomationRun, &case.run_id, case.given.at_ms);
    ensure(is_given, Denied::PresenceRequired)?;

    target_allowed(&case.grant, &scope.step, live)?;
    let action = &scope.step.action;
    let spot = element_found(action, live)?;
    if !matches!(action, Action::Launch) {
        let seen = live.element(action).ok_or(Denied::ElementMissing)?;
        if weigh(action, &seen)? == Weight::Asks {
            let consent = case.consent.as_ref().ok_or(Denied::ApprovalRequired)?;
            ensure(consent.at_ms <= now, Denied::ApprovalExpired)?;
            ensure(consent.proves(Purpose::ExternalSend, &case.step_id, now), Denied::PresenceRequired)?;
        }
    }
    within_mandate(&case, now)?;
    ensure(live.other_runs() == 0, Denied::RunActive)?;
    live.consume(&scope)?;
    Ok(ApprovedStep::new(scope, spot))
}

/// Langkahnya untuk aplikasi yang disetujui, dan sama dengan yang diusulkan.
fn step_in_mandate(case: &ControlCase) -> Result<StepScope, Denied> {
    let Step { target, action, wait_s, taken } = &case.step;
    let digest = control_digest(&case.mandate_digest, &case.step_id, &case.step);
    let is_same = digest == case.step_digest
        && *target == case.mandate.target
        && wait_s.is_none()
        && taken.is_none()
        && action.may_be_steered();
    ensure(is_same, Denied::StepChanged)?;
    ensure(action.check().is_ok(), Denied::StepChanged)?;
    Ok(StepScope {
        run_id: case.run_id.clone(),
        step_run_id: case.step_id.clone(),
        digest,
        step: case.step.clone(),
    })
}

/// Menunggu jawaban orangnya tidak menambah umur sesinya melewati batas terpanjangnya.
fn within_mandate(case: &ControlCase, now: i64) -> Result<(), Denied> {
    let since = now - case.given.at_ms;
    let working = since.saturating_sub(case.waited_ms);
    let is_in_time = case.waited_ms >= 0
        && working >= 0
        && working <= i64::from(case.mandate.minutes) * MINUTE_MS
        && since <= i64::from(*CONTROL_MINUTES.end()) * MINUTE_MS;
    ensure(case.done < usize::from(case.mandate.steps) && is_in_time, Denied::BudgetExceeded)
}

impl Consent {
    /// Orangnya terbukti hadir untuk hal ini, dan buktinya masih berlaku pada `at`.
    pub(crate) fn proves(&self, purpose: Purpose, subject: &str, at: i64) -> bool {
        self.proof.purpose == purpose
            && self.proof.subject == subject
            && self.proof.principal_id == self.principal_id
            && self.proof.session_id == self.session_id
            && is_within(self.proof.verified_at_ms, self.proof.expires_at_ms, at)
    }
}
