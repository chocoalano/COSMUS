//! Notifikasi sebelum disimpan: apa yang dibuang, apa yang disamarkan, dan aturan mana yang cocok. Aturannya di
//! `docs/06-security.md` bagian "Notifikasi dan Telegram".
//!
//! Teks notifikasi berhenti di [`admit`]. Aturan hanya melihat sumber, kategori, dan waktu, jadi isi yang
//! berpura-pura menjadi perintah tidak punya jalan untuk memengaruhinya.

mod redact;
mod rule;

use std::fmt;

use cosmus_domain::inbox::{Category, SourceKey};
use sha2::{Digest, Sha256};

pub use redact::SUMMARY_CHARS;
pub use rule::{Filter, Policy, RuleError, pace};

/// Satu kejadian dari sumbernya, belum diperiksa. Tidak pernah disimpan dalam bentuk ini.
#[derive(Clone)]
pub struct Captured {
    pub source: SourceKey,
    pub category: Category,
    /// Nama atau ID aplikasi asalnya.
    pub app: String,
    /// ID tetap menurut sumbernya.
    pub item: String,
    /// Waktu kejadiannya, bukan waktu dibaca.
    pub at_ms: i64,
    /// Tugas atau run di ruang kerja ini yang dimaksud, bila ada.
    pub subject: Option<String>,
    pub text: String,
}

impl Captured {
    pub fn new(source: SourceKey, category: Category, item: &str, at_ms: i64, text: &str) -> Self {
        let (app, item, text) = (source.as_str().into(), item.into(), text.into());
        Self { source, category, app, item, at_ms, subject: None, text }
    }
}

impl fmt::Debug for Captured {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Captured")
            .field("source", &self.source)
            .field("category", &self.category)
            .finish_non_exhaustive()
    }
}

/// Notifikasi yang boleh disimpan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub source: SourceKey,
    pub category: Category,
    pub app: String,
    pub subject: Option<String>,
    /// Sama untuk kejadian yang sama, walau teksnya berubah.
    pub dedupe_key: String,
    pub summary: Option<String>,
}

/// Mengapa sebuah notifikasi dibuang sebelum disimpan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dropped {
    /// Kategorinya tidak dipilih, atau bukan milik sumber ini.
    NotChosen,
    Authenticator,
    Link,
    Code,
    Password,
}

impl Dropped {
    pub const fn is_sensitive(self) -> bool {
        !matches!(self, Self::NotChosen)
    }
}

/// Memeriksa dan meredaksi satu notifikasi menurut pilihan pengguna untuk sumbernya.
pub fn admit(captured: &Captured, policy: &Policy) -> Result<Notice, Dropped> {
    let Captured { source, category, .. } = *captured;
    if !source.categories().contains(&category) || !policy.categories.contains(&category) {
        return Err(Dropped::NotChosen);
    }
    // Yang sensitif dibuang juga ketika teksnya tidak akan disimpan.
    let summary = redact::summary(&captured.app, &captured.text)?;
    Ok(Notice {
        source,
        category,
        app: cosmus_domain::plain(&captured.app),
        subject: captured.subject.clone(),
        dedupe_key: dedupe_key(captured),
        summary: Some(summary).filter(|summary| policy.keeps_summary && !summary.is_empty()),
    })
}

/// Teks lain yang akan keluar dari perangkat, dengan saringan yang sama. `None` bila memuat rahasia.
pub fn redacted(text: &str) -> Option<String> {
    redact::summary("", text).ok()
}

fn dedupe_key(captured: &Captured) -> String {
    let at = captured.at_ms.to_string();
    let mut digest = Sha256::new();
    for part in [captured.source.as_str(), captured.category.as_str(), &captured.app, &captured.item, &at] {
        digest.update((part.len() as u64).to_be_bytes());
        digest.update(part);
    }
    digest.finalize().iter().map(|byte| format!("{byte:02x}")).collect()
}
