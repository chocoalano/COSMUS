//! ID, keadaan sesi, dan aturan waktunya. Tanpa database, jaringan, atau UI, sehingga bisa diuji langsung.

#[macro_use]
mod keyed;

pub mod address;
pub mod automation;
mod checklist;
pub mod connector;
pub mod cost;
pub mod crew;
pub mod errand;
pub mod film;
pub mod guest;
pub mod inbox;
mod letters;
pub mod model;
pub mod phrase;
pub mod schedule;
pub mod spoken;
pub mod telegram;
pub mod work;

use uuid::{Uuid, uuid};

pub use checklist::{Material, checklist, legible, plain, shown, spelled};
pub use letters::{in_latin, latin_look};

/// Verifikasi yang lebih lama dari ini tidak lagi disebut segar.
pub const FRESH_MS: i64 = 90_000;
/// Masa tenggang offline sejak verifikasi terakhir.
pub const GRACE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Koreksi jam yang masih dianggap wajar.
const CLOCK_TOLERANCE_MS: i64 = 5 * 60 * 1000;

/// Tidak boleh berubah. ID akun diturunkan dari sini di semua perangkat.
const PRINCIPAL_NAMESPACE: Uuid = uuid!("09108b69-8ef0-4e34-8c89-ab9f78646936");

/// ID akun SSO. Sama di setiap perangkat dan setelah pemulihan cadangan.
pub fn principal_id(issuer: &str, subject: &str) -> String {
    Uuid::new_v5(&PRINCIPAL_NAMESPACE, format!("{issuer}\n{subject}").as_bytes()).to_string()
}

/// UUIDv7 untuk objek baru.
pub fn new_id() -> String {
    Uuid::now_v7().to_string()
}

/// Nama pendek yang aman dipakai sebagai penanda workspace.
pub fn slug(title: &str) -> String {
    let words = title.split(|c: char| !c.is_ascii_alphanumeric()).filter(|word| !word.is_empty());
    let mut slug = words.collect::<Vec<_>>().join("-").to_ascii_lowercase();
    slug.truncate(48);
    let slug = slug.trim_end_matches('-');
    if slug.is_empty() { "ruang-kerja".into() } else { slug.into() }
}

/// Teks satu baris yang tampil apa adanya. Karakter kontrol, tak terlihat, dan pengubah arah ditolak, karena bisa
/// membuat teks tampak berbeda dari isinya.
pub fn is_readable(text: &str, max_chars: usize) -> bool {
    !text.trim().is_empty() && !text.contains(is_misleading) && text.chars().count() <= max_chars
}

/// Tanpa karakter tak terlihat di kedua ujungnya. WhatsApp di macOS menamai dirinya `U+200E` lalu "WhatsApp". Yang di
/// tengah tetap ada, sehingga [`is_readable`] tetap menolaknya.
pub fn trimmed(text: &str) -> &str {
    text.trim_matches(|c: char| c.is_whitespace() || is_misleading(c))
}

fn is_misleading(c: char) -> bool {
    c.is_control()
        || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

/// Organisasi yang memberi akun ini akses ke COSMUS, menurut jawaban ESAS terakhir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tenant {
    pub id: String,
    pub slug: String,
    pub name: String,
    /// Informasi saja. Role di dalam workspace diatur COSMUS.
    pub is_admin: bool,
    pub permissions: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    Online,
    OfflineGrace,
    Expired,
    Revoked,
    SignedOut,
}

impl SessionState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Online => "online",
            Self::OfflineGrace => "offline_grace",
            Self::Expired => "expired",
            Self::Revoked => "revoked",
            Self::SignedOut => "signed_out",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Online, Self::OfflineGrace, Self::Expired, Self::Revoked, Self::SignedOut]
            .into_iter()
            .find(|state| state.as_str() == text)
    }

    pub const fn is_live(self) -> bool {
        matches!(self, Self::Online | Self::OfflineGrace)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefreshState {
    Ready,
    /// Token sedang dikirim. Bila proses berhenti di sini, token itu tidak boleh dikirim lagi.
    InFlight,
    Lost,
    None,
}

impl RefreshState {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Ready => "ready",
            Self::InFlight => "in_flight",
            Self::Lost => "lost",
            Self::None => "none",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Ready, Self::InFlight, Self::Lost, Self::None].into_iter().find(|s| s.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    /// Mengikuti OS.
    #[default]
    System,
    Light,
    Dark,
}

impl Theme {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::System => "system",
            Self::Light => "light",
            Self::Dark => "dark",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::System, Self::Light, Self::Dark].into_iter().find(|theme| theme.as_str() == text)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum OfficeView {
    #[default]
    Map,
    List,
}

impl OfficeView {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::List => "list",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Map, Self::List].into_iter().find(|view| view.as_str() == text)
    }
}

/// Alasan sesi tidak boleh dilanjutkan tanpa ESAS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lapse {
    Grace,
    ClockRollback,
}

/// Kapan ESAS terakhir membenarkan sesi ini, dan jam tertinggi yang pernah terlihat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Verification {
    pub last_verified_at_ms: i64,
    pub grace_expires_at_ms: i64,
    pub clock_high_water_ms: i64,
}

impl Verification {
    pub const fn at(now_ms: i64) -> Self {
        Self {
            last_verified_at_ms: now_ms,
            grace_expires_at_ms: now_ms + GRACE_MS,
            clock_high_water_ms: now_ms,
        }
    }

    pub fn seen(self, now_ms: i64) -> Self {
        Self { clock_high_water_ms: self.clock_high_water_ms.max(now_ms), ..self }
    }

    /// `wall_ms` adalah jam dinding. `now_ms` tidak pernah mundur selama proses hidup.
    pub fn lapse(&self, wall_ms: i64, now_ms: i64) -> Option<Lapse> {
        if wall_ms < self.clock_high_water_ms - CLOCK_TOLERANCE_MS {
            Some(Lapse::ClockRollback)
        } else if now_ms.max(self.clock_high_water_ms) >= self.grace_expires_at_ms {
            Some(Lapse::Grace)
        } else {
            None
        }
    }
}
