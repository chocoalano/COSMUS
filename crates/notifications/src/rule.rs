//! Pilihan pengguna untuk sebuah sumber, dan saringan sebuah aturan.

use std::collections::HashSet;

use cosmus_domain::inbox::{
    COOLDOWN_MAX_MS, Category, EFFECTS_PER_DAY, Hours, MatchEnd, RETENTION_DAYS, SourceKey,
};
use serde::{Deserialize, Serialize};

const SUMMARY: &str = "summary";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RuleError {
    #[error("pilih paling sedikit satu kategori")]
    NoCategory,
    #[error("kategori ini bukan milik sumbernya")]
    WrongCategory,
    #[error("masa simpannya harus 1 sampai 90 hari")]
    Retention,
    #[error("aturan atau pilihan sumbernya tidak bisa dibaca")]
    Unreadable,
}

/// Yang boleh diambil dan disimpan dari sebuah sumber.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Policy {
    pub categories: Vec<Category>,
    pub retention_days: u16,
    /// Bawaannya hanya kategori dan waktu yang disimpan.
    pub keeps_summary: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredPolicy {
    categories: Vec<String>,
    retention_days: u16,
    allowed_fields: Vec<String>,
}

impl Policy {
    /// Pilihan awal.
    pub fn of(source: SourceKey) -> Self {
        Self { categories: source.categories().to_vec(), retention_days: 30, keeps_summary: false }
    }

    pub fn check(&self, source: SourceKey) -> Result<(), RuleError> {
        if !RETENTION_DAYS.contains(&self.retention_days) {
            return Err(RuleError::Retention);
        }
        check_categories(&self.categories, source)
    }

    pub fn to_json(&self) -> String {
        let stored = StoredPolicy {
            categories: words(&self.categories),
            retention_days: self.retention_days,
            allowed_fields: if self.keeps_summary { vec![SUMMARY.into()] } else { Vec::new() },
        };
        serde_json::to_string(&stored).expect("kebijakan hanya berisi teks dan angka")
    }

    pub fn read(text: &str) -> Result<Self, RuleError> {
        let stored: StoredPolicy = serde_json::from_str(text).map_err(|_| RuleError::Unreadable)?;
        let keeps_summary = match stored.allowed_fields.as_slice() {
            [] => false,
            [field] if field == SUMMARY => true,
            _ => return Err(RuleError::Unreadable),
        };
        let categories = categories(&stored.categories)?;
        Ok(Self { categories, retention_days: stored.retention_days, keeps_summary })
    }
}

/// Kapan sebuah aturan cocok. Tidak ada syarat tentang isi, sehingga pembuat notifikasi tidak bisa mengarahkannya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filter {
    pub categories: Vec<Category>,
    pub hours: Hours,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredFilter {
    categories: Vec<String>,
    hours: String,
}

impl Filter {
    pub fn check(&self, source: SourceKey) -> Result<(), RuleError> {
        check_categories(&self.categories, source)
    }

    /// `hour` menurut jam perangkat, 0 sampai 23.
    pub fn admits(&self, category: Category, hour: u8) -> bool {
        self.categories.contains(&category) && self.hours.covers(hour)
    }

    pub fn to_json(&self) -> String {
        let stored = StoredFilter { categories: words(&self.categories), hours: self.hours.as_str().into() };
        serde_json::to_string(&stored).expect("saringan hanya berisi teks")
    }

    pub fn read(text: &str) -> Result<Self, RuleError> {
        let stored: StoredFilter = serde_json::from_str(text).map_err(|_| RuleError::Unreadable)?;
        let hours = Hours::parse(&stored.hours).ok_or(RuleError::Unreadable)?;
        Ok(Self { categories: categories(&stored.categories)?, hours })
    }
}

/// Apakah sebuah aturan harus menahan akibatnya. `last_ms` dan `today` menghitung draf dan usulan aturan itu.
pub fn pace(now_ms: i64, last_ms: Option<i64>, today: usize, cooldown_ms: i64) -> Option<MatchEnd> {
    let cooldown = cooldown_ms.clamp(0, COOLDOWN_MAX_MS).unsigned_abs();
    if last_ms.is_some_and(|last| now_ms.abs_diff(last) < cooldown) {
        Some(MatchEnd::Cooling)
    } else if today >= EFFECTS_PER_DAY {
        Some(MatchEnd::OverQuota)
    } else {
        None
    }
}

fn check_categories(chosen: &[Category], source: SourceKey) -> Result<(), RuleError> {
    if chosen.is_empty() {
        return Err(RuleError::NoCategory);
    }
    let mut seen = HashSet::new();
    let is_fine = |category: &Category| source.categories().contains(category) && seen.insert(*category);
    if chosen.iter().all(is_fine) { Ok(()) } else { Err(RuleError::WrongCategory) }
}

fn words(categories: &[Category]) -> Vec<String> {
    categories.iter().map(|category| category.as_str().into()).collect()
}

fn categories(words: &[String]) -> Result<Vec<Category>, RuleError> {
    words.iter().map(|word| Category::parse(word).ok_or(RuleError::Unreadable)).collect()
}
