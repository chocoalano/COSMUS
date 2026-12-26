//! Bukti kehadiran lewat verifikasi OS.
//!
//! Saat ini baru macOS. Platform tanpa adapter melaporkan [`PresenceError::Unavailable`], dan pemanggil memakai
//! login ulang SSO sebagai gantinya. Aturan masa berlaku dan keterikatan pada tujuan ada di `docs/06-security.md`.

#[cfg(target_os = "macos")]
mod macos;

use std::time::{Duration, Instant};

pub use cosmus_domain::automation::{Act, Purpose};

/// Masa berlaku satu bukti.
pub const PROOF_LIFE: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PresenceError {
    #[error("verifikasi OS tidak tersedia di perangkat ini")]
    Unavailable,
    /// Dibatalkan, gagal, kedaluwarsa, atau tidak ada orang yang menjawab.
    #[error("pengguna tidak terverifikasi")]
    NotConfirmed,
    #[error("alasan verifikasi kosong")]
    EmptyReason,
    #[error("alasan verifikasi memuat karakter yang bisa menyesatkan atau terlalu panjang")]
    UnsafeReason,
}

/// Kalimat pada dialog OS, yang menyebut tindakan sebenarnya. macOS menampilkannya sesudah nama aplikasi,
/// misalnya "COSMUS mencoba menyetujui pengiriman laporan ke Klien A".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason(String);

impl Reason {
    /// Cukup untuk nama host dan ID model terpanjang, yang tidak boleh dipotong.
    const MAX_CHARS: usize = 400;

    pub fn new(text: &str) -> Result<Self, PresenceError> {
        if text.trim().is_empty() {
            return Err(PresenceError::EmptyReason);
        }
        if !cosmus_domain::is_readable(text, Self::MAX_CHARS) {
            return Err(PresenceError::UnsafeReason);
        }
        Ok(Self(text.to_owned()))
    }

    #[cfg(target_os = "macos")]
    fn as_str(&self) -> &str {
        &self.0
    }
}

/// Seseorang baru saja membuktikan diri di dialog OS. Tanpa `Clone`, dan penerimanya mengambil kepemilikan,
/// sehingga satu bukti hanya dipakai satu kali.
#[derive(Debug)]
pub struct Proof {
    act: Act,
    since: Instant,
}

impl Proof {
    fn new(act: Act) -> Self {
        Self { act, since: Instant::now() }
    }

    pub fn is_for(&self, act: impl Into<Act>) -> bool {
        self.act.covers(&act.into()) && self.since.elapsed() <= PROOF_LIFE
    }

    pub fn age(&self) -> Duration {
        self.since.elapsed()
    }

    /// Hanya untuk tes crate lain. `scripts/check.sh` menolak fitur ini di aplikasi.
    #[cfg(feature = "test-support")]
    pub fn for_test(act: impl Into<Act>, age: Duration) -> Self {
        let since = Instant::now().checked_sub(age).expect("OS sudah menyala selama itu");
        Self { act: act.into(), since }
    }
}

pub fn is_available() -> bool {
    #[cfg(target_os = "macos")]
    return macos::is_available();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Menampilkan dialog OS dan menunggu jawabannya. Memblokir thread pemanggil, jadi jangan dipanggil dari UI.
pub fn confirm(act: Act, reason: &Reason) -> Result<Proof, PresenceError> {
    #[cfg(target_os = "macos")]
    return macos::confirm(reason, true).map(|()| Proof::new(act));
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (reason, Proof::new(act));
        Err(PresenceError::Unavailable)
    }
}

/// Seperti [`confirm`], tetapi OS dilarang menampilkan dialog. Selalu gagal, dan itulah yang diuji.
#[cfg(target_os = "macos")]
pub fn confirm_without_interaction(act: Act, reason: &Reason) -> Result<Proof, PresenceError> {
    macos::confirm(reason, false).map(|()| Proof::new(act))
}
