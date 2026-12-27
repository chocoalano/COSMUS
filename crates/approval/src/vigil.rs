//! Pantau layar: orangnya menyetujui satu tempat di satu aplikasi, satu syarat, dan satu batas waktu. Gerbang di sini
//! hanya pernah mengizinkan membaca tempat itu. Aturannya di `docs/06-security.md` bagian "Pantau layar".

use cosmus_domain::{
    automation::{LABEL_CHARS, Purpose, VIGIL_MINUTES, VIGIL_STILL_MINUTES, VIGIL_TEXTS},
    is_readable,
    work::Ability,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::{
    Action, App, ApprovedStep, Consent, Denied, Digest, Grant, Live, Standing, Step, StepScope, Target,
    canonical,
    gates::{element_found, ensure, target_allowed},
    plain, standing,
};

/// Kapan pantauannya terpenuhi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Until {
    /// Salah satu tulisan ini muncul di baris yang belum ada saat mulai.
    Appears { texts: Vec<String> },
    /// Tulisan ini pernah terlihat, lalu tidak ada lagi.
    Gone { text: String },
    /// Isinya tidak berubah selama sekian menit.
    Still { minutes: u16 },
}

impl Until {
    /// Tulisan yang dicari.
    pub fn texts(&self) -> &[String] {
        match self {
            Self::Appears { texts } => texts,
            Self::Gone { text } => std::slice::from_ref(text),
            Self::Still { .. } => &[],
        }
    }
}

/// Yang disetujui untuk satu pantauan. Digest-nya mengikat semua isinya.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vigil {
    pub target: Target,
    /// Tempat yang dibaca: satu jendela atau satu kontrol.
    pub action: Action,
    pub until: Until,
    pub minutes: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum VigilError {
    #[error("pantauan ini tidak dikenali")]
    Unreadable,
    #[error("tulis satu sampai tiga tulisan yang ditunggu, masing-masing paling sedikit dua huruf")]
    BadText,
    #[error("lamanya 1 menit sampai 8 jam, dan lebih lama dari waktu diam yang ditunggu")]
    BadTime,
    #[error("yang bisa dipantau hanya satu jendela atau satu kolom yang boleh dibaca")]
    BadPlace,
    #[error("aplikasi ini tidak dapat diotomasi")]
    Blocked,
}

impl Vigil {
    /// Menolak field yang tidak dikenal, seperti [`Plan::read`](crate::Plan::read).
    pub fn read(text: &str) -> Result<Self, VigilError> {
        let stored: Value = serde_json::from_str(text).map_err(|_| VigilError::Unreadable)?;
        let vigil = Self::deserialize(&stored).map_err(|_| VigilError::Unreadable)?;
        if canonical(&vigil.value()) == canonical(&stored) { Ok(vigil) } else { Err(VigilError::Unreadable) }
    }

    pub fn to_json(&self) -> String {
        canonical(&self.value())
    }

    pub fn digest(&self) -> Digest {
        Digest::of(&self.value())
    }

    pub fn check(&self) -> Result<(), VigilError> {
        // Tulisan yang hanya berisi tanda baca, atau satu huruf, cocok dengan apa saja.
        let is_sought = |text: &String| is_readable(text, LABEL_CHARS) && plain(text).chars().count() > 1;
        let is_until = match &self.until {
            Until::Appears { texts } => {
                (1..=VIGIL_TEXTS).contains(&texts.len()) && texts.iter().all(is_sought)
            }
            Until::Gone { text } => is_sought(text),
            Until::Still { .. } => true,
        };
        let is_time = VIGIL_MINUTES.contains(&self.minutes)
            && match self.until {
                Until::Still { minutes } => VIGIL_STILL_MINUTES.contains(&minutes) && minutes < self.minutes,
                _ => true,
            };
        if !is_until {
            Err(VigilError::BadText)
        } else if !is_time {
            Err(VigilError::BadTime)
        } else if !only_reads(&self.action) || self.action.check().is_err() {
            Err(VigilError::BadPlace)
        } else if !App::is_valid_id(&self.target.app.id) || !is_readable(&self.target.name, LABEL_CHARS) {
            Err(VigilError::Unreadable)
        } else if standing(&self.target.app, false) == Standing::Blocked {
            Err(VigilError::Blocked)
        } else {
            Ok(())
        }
    }

    fn value(&self) -> Value {
        serde_json::to_value(self).expect("pantauan hanya berisi teks dan angka")
    }
}

/// Membaca satu tempat tanpa menyentuhnya. Menggulir dan membuka percakapan memakai mouse, jadi tidak termasuk.
const fn only_reads(action: &Action) -> bool {
    matches!(action, Action::Read { .. } | Action::ScreenRead { .. })
}

/// Yang tercatat di database untuk satu pantauan. Isinya belum dipercaya sampai lolos gerbang.
#[derive(Debug, Clone)]
pub struct VigilCase {
    pub id: String,
    pub vigil: Vigil,
    pub digest: Digest,
    /// Penghentian terakhir oleh orangnya saat pantauannya dimulai.
    pub epoch: i64,
    pub given: Consent,
    pub ends_at_ms: i64,
    pub grant: Grant,
}

/// Izin untuk melihat satu kali. Urutannya sama dengan gerbang lain, dan berhenti pada penolakan pertama. Kunci aplikasi
/// tidak menahannya, karena yang dilakukan hanya membaca dan orangnya sudah membuktikan kehadirannya.
pub fn authorize_vigil(case: VigilCase, live: &dyn Live) -> Result<ApprovedStep, Denied> {
    let call = live.call();
    ensure(!call.is_engaged && call.epoch == case.epoch, Denied::Stopped)?;

    let session = live.session().ok_or(Denied::SessionNotFresh)?;
    ensure(case.given.session_id == session.id, Denied::SessionChanged)?;
    ensure(session.is_fresh, Denied::SessionNotFresh)?;
    ensure(live.lock().is_os_interactive, Denied::DeviceLocked)?;

    let role = live.role_of(&case.given.principal_id);
    ensure(role.is_some_and(|role| role.can(Ability::Automate)), Denied::ApproverNotAllowed)?;
    let is_same = case.vigil.digest() == case.digest && case.vigil.check().is_ok();
    ensure(is_same, Denied::PlanChanged)?;
    let is_given = case.given.proves(Purpose::AutomationRun, &case.id, case.given.at_ms);
    ensure(is_given, Denied::PresenceRequired)?;

    let now = live.now_ms();
    ensure(case.given.at_ms <= now && now < case.ends_at_ms, Denied::BudgetExceeded)?;
    let longest = case.given.at_ms + i64::from(case.vigil.minutes) * 60_000;
    ensure(case.ends_at_ms <= longest, Denied::PlanChanged)?;

    let Vigil { target, action, .. } = &case.vigil;
    let step = Step { target: target.clone(), action: action.clone(), wait_s: None, taken: None };
    target_allowed(&case.grant, &step, live)?;
    let spot = element_found(action, live)?;
    let digest = Digest::of(&json!({ "vigil": case.digest.to_string(), "id": case.id }));
    let scope = StepScope { run_id: case.id.clone(), step_run_id: case.id, digest, step };
    live.consume(&scope)?;
    Ok(ApprovedStep::new(scope, spot))
}
