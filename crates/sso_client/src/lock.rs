//! Kunci aplikasi dan PIN. Aturannya ada di `docs/06-security.md` bagian "Identitas dan batas kepercayaan".

use base64::{Engine, prelude::BASE64_STANDARD};
use cosmus_secure_store::{Vault, Zeroizing, stretch};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;

use crate::{clock::Moment, session::Refusal};

/// Aplikasi memeriksa jamnya tiap beberapa detik. Jeda yang lebih lama berarti perangkat tidur.
const SLEEP_GAP_MS: i64 = 30_000;
const PIN_ATTEMPTS: u8 = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LockReason {
    Started,
    /// Browser masih masuk ke SSO-AUTH dari sebelumnya, jadi belum terbukti siapa yang ada di depan perangkat.
    SilentSignIn,
    Idle,
    OsLocked,
    Slept,
    Manual,
}

pub(crate) struct AppLock {
    reason: Option<LockReason>,
    idle_limit_ms: i64,
    last_input_ms: i64,
    last_seen: Moment,
}

impl AppLock {
    pub fn new(at: Moment, lock_after_minutes: u8) -> Self {
        let mut lock = Self {
            reason: Some(LockReason::Started),
            idle_limit_ms: 0,
            last_input_ms: at.monotonic_ms,
            last_seen: at,
        };
        lock.lock_after(lock_after_minutes);
        lock
    }

    pub fn lock_after(&mut self, minutes: u8) {
        self.idle_limit_ms = i64::from(minutes) * 60_000;
    }

    pub fn reason(&self) -> Option<LockReason> {
        self.reason
    }

    /// Dipanggil setiap kali jam dibaca. `true` bila aplikasi baru saja terkunci.
    pub fn observe(&mut self, at: Moment) -> bool {
        let gap = (at.wall_ms - self.last_seen.wall_ms).max(at.monotonic_ms - self.last_seen.monotonic_ms);
        self.last_seen = at;
        if gap > SLEEP_GAP_MS {
            self.lock(LockReason::Slept)
        } else if at.monotonic_ms - self.last_input_ms >= self.idle_limit_ms {
            self.lock(LockReason::Idle)
        } else {
            false
        }
    }

    pub fn lock(&mut self, reason: LockReason) -> bool {
        let was_open = self.reason.is_none();
        self.reason.get_or_insert(reason);
        was_open
    }

    pub fn input(&mut self) {
        self.last_input_ms = self.last_seen.monotonic_ms;
    }

    /// Input terakhir di aplikasi mana pun, `idle_ms` sebelum `at`. Tidak pernah memundurkan yang sudah diketahui.
    pub fn used(&mut self, at: Moment, idle_ms: i64) {
        self.last_input_ms = self.last_input_ms.max(at.monotonic_ms.saturating_sub(idle_ms));
    }

    pub fn open(&mut self) {
        self.reason = None;
        self.input();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PinError {
    #[error("PIN minimal enam angka")]
    Invalid,
    #[error("PIN belum dibuat")]
    NotSet,
    #[error("PIN salah, sisa {left} percobaan")]
    Wrong { left: u8 },
    #[error("PIN dimatikan sampai login SSO berikutnya")]
    Disabled,
    #[error("bukti kehadiran tidak berlaku untuk tindakan ini")]
    ProofRefused,
    #[error("vault OS tidak tersedia atau terkunci")]
    VaultUnavailable,
    #[error(transparent)]
    Session(#[from] Refusal),
}

/// Isi vault untuk PIN satu akun.
#[derive(Serialize, Deserialize)]
struct Record {
    salt: String,
    hash: String,
    failures: u8,
}

pub fn is_valid_pin(pin: &SecretString) -> bool {
    let pin = pin.expose_secret();
    (6..=64).contains(&pin.len()) && pin.bytes().all(|byte| byte.is_ascii_digit())
}

/// PIN satu akun di vault perangkat ini.
pub(crate) struct Pin<'a> {
    vault: &'a dyn Vault,
    name: String,
}

impl<'a> Pin<'a> {
    pub fn of(vault: &'a dyn Vault, principal_id: &str) -> Self {
        Self { vault, name: format!("pin/{principal_id}") }
    }

    pub fn set(&self, pin: &SecretString) -> Result<(), PinError> {
        let mut salt = [0; 16];
        getrandom::fill(&mut salt).map_err(|_| PinError::VaultUnavailable)?;
        let hash = BASE64_STANDARD.encode(stretch(pin.expose_secret(), &salt).expose());
        self.write(&Record { salt: BASE64_STANDARD.encode(salt), hash, failures: 0 })
    }

    pub fn attempts_left(&self) -> Result<Option<u8>, PinError> {
        Ok(self.read()?.map(|record| PIN_ATTEMPTS.saturating_sub(record.failures)))
    }

    /// Percobaan dicatat sebelum diperiksa, sehingga mematikan proses tidak memberi percobaan gratis.
    pub fn check(&self, pin: &SecretString) -> Result<(), PinError> {
        let mut record = self.read()?.ok_or(PinError::NotSet)?;
        if record.failures >= PIN_ATTEMPTS {
            return Err(PinError::Disabled);
        }
        record.failures += 1;
        self.write(&record)?;
        let decode = |text: &str| BASE64_STANDARD.decode(text).map_err(|_| PinError::NotSet);
        let hash = stretch(pin.expose_secret(), &decode(&record.salt)?);
        if bool::from(hash.expose().as_slice().ct_eq(&decode(&record.hash)?)) {
            record.failures = 0;
            self.write(&record)
        } else {
            Err(PinError::Wrong { left: PIN_ATTEMPTS - record.failures })
        }
    }

    /// Login SSO yang berhasil menghidupkan lagi PIN yang dimatikan.
    pub fn reset_attempts(&self) -> Result<(), PinError> {
        match self.read()? {
            Some(record) if record.failures > 0 => self.write(&Record { failures: 0, ..record }),
            _ => Ok(()),
        }
    }

    fn read(&self) -> Result<Option<Record>, PinError> {
        let secret = self.vault.read(&self.name).map_err(|_| PinError::VaultUnavailable)?;
        Ok(secret.and_then(|bytes| serde_json::from_slice(&bytes).ok()))
    }

    fn write(&self, record: &Record) -> Result<(), PinError> {
        let bytes = Zeroizing::new(serde_json::to_vec(record).map_err(|_| PinError::VaultUnavailable)?);
        self.vault.write(&self.name, &bytes).map_err(|_| PinError::VaultUnavailable)
    }
}
