//! Tugas, run, hak, dan cuplikan. Aturannya dari `docs/01-prd.md` dan `docs/06-security.md`.

use std::ops::Range;

use crate::address::BaseUrl;

keyed! {
    TaskStatus {
        /// Belum lengkap, jadi belum bisa dijalankan.
        Draft = "draft",
        Ready = "ready",
        Queued = "queued",
        Running = "running",
        Review = "review",
        RevisionRequested = "revision_requested",
        Approved = "approved",
        Archived = "archived",
    }
    RunStatus {
        Queued = "queued",
        Running = "running",
        Succeeded = "succeeded",
        Failed = "failed",
        Cancelled = "cancelled",
        /// Aplikasi berhenti saat run berjalan.
        Interrupted = "interrupted",
    }
    /// Tempat pekerjaan dijalankan. Tetap sama sejak run dibuat.
    Route {
        Rules = "rules",
        Gguf = "gguf",
        Cloud = "cloud",
    }
    ExecutionKind {
        Rules = "rules",
        Model = "model",
    }
    /// Jenis pekerjaan. Menentukan cara mengerjakan dan XP-nya.
    Template {
        General = "general",
        Brief = "brief",
        Script = "script",
        Checklist = "checklist",
    }
    Priority {
        High = "high",
        Normal = "normal",
        Low = "low",
    }
    UsageState {
        Pending = "pending",
        Reported = "reported",
        Unknown = "unknown",
    }
    Decision {
        Approved = "approved",
        RevisionRequested = "revision_requested",
    }
    Role {
        Owner = "owner",
        Admin = "admin",
        Operator = "operator",
        Reviewer = "reviewer",
        Viewer = "viewer",
    }
    Ability {
        Read = "read",
        /// Proyek, tugas, sumber, serta memulai dan membatalkan run.
        ChangeWork = "change_work",
        Review = "review",
        Backup = "backup",
        /// Laporan riwayat aktivitas ke file di luar COSMUS.
        ExportHistory = "export_history",
        /// Koneksi ke provider cloud dan izin memakainya.
        Connect = "connect",
        /// Agen kantor dan perannya.
        ManageCrew = "manage_crew",
        /// Aplikasi target, workflow, dan tinjauan versinya.
        Automate = "automate",
        /// Membuat permintaan workflow perangkat.
        RequestRun = "request_run",
        /// Menyetujui atau menolak aksi perangkat.
        Approve = "approve",
        /// Melepas penghentian otomasi. Menghentikannya boleh dilakukan siapa pun.
        ReleaseStop = "release_stop",
    }
    Provider {
        OpenAi = "openai",
        Anthropic = "anthropic",
        Gemini = "gemini",
        DeepSeek = "deepseek",
        QwenCloud = "qwen_cloud",
        /// Layanan lain dengan bentuk Chat Completions, di alamat dasar yang diisi pengguna.
        Compatible = "openai_compatible",
    }
    /// Region Qwen Cloud. Kunci dan data permintaannya terikat pada region.
    Region {
        Singapore = "ap-southeast-1",
        Beijing = "cn-beijing",
        Frankfurt = "eu-central-1",
        HongKong = "cn-hongkong",
        Tokyo = "ap-northeast-1",
        Virginia = "us-east-1",
    }
}

const QWEN_HOST: &str = ".maas.qwencloudapi.com";

impl Provider {
    /// Region wajib dipilih di Qwen Cloud, dan alamat dasar wajib diisi di layanan yang kompatibel. Provider lain
    /// tidak memiliki keduanya.
    pub fn accepts(self, region: Option<Region>, base: Option<&BaseUrl>) -> bool {
        (self == Self::QwenCloud) == region.is_some() && (self == Self::Compatible) == base.is_some()
    }

    /// Host yang tertanam. `None` untuk layanan yang kompatibel, karena alamatnya diisi pengguna.
    pub fn host(self, region: Option<Region>) -> Option<String> {
        Some(match self {
            Self::OpenAi => "api.openai.com".into(),
            Self::Anthropic => "api.anthropic.com".into(),
            Self::Gemini => "generativelanguage.googleapis.com".into(),
            Self::DeepSeek => "api.deepseek.com".into(),
            Self::QwenCloud => format!("{}{QWEN_HOST}", region?.as_str()),
            Self::Compatible => return None,
        })
    }

    /// Pemilik sebuah nama host tanpa port.
    pub fn of_host(name: &str) -> Option<Self> {
        if name.ends_with(QWEN_HOST) {
            return Some(Self::QwenCloud);
        }
        Self::ALL.iter().copied().find(|provider| provider.host(None).as_deref() == Some(name))
    }

    /// Apakah `text` bisa menjadi ID model di provider ini. Layanan yang kompatibel juga menerima bentuk
    /// `pemilik/model`, karena di sana ID model tidak pernah masuk ke alamat permintaan.
    pub fn names(self, text: &str) -> bool {
        if self != Self::Compatible {
            return is_model_id(text);
        }
        text.len() <= MODEL_ID_BYTES && text.strip_prefix('@').unwrap_or(text).split('/').all(is_model_id)
    }
}

impl TaskStatus {
    pub const fn can_become(self, next: Self) -> bool {
        use TaskStatus::{Approved, Archived, Draft, Queued, Ready, Review, RevisionRequested, Running};
        match self {
            Draft => matches!(next, Ready | Archived),
            // `Review` hanya untuk hasil yang sudah ada dan tidak sempat diperiksa. Database memeriksanya juga.
            Ready => matches!(next, Draft | Queued | Review | Archived),
            Queued => matches!(next, Running | Ready | Review | RevisionRequested),
            Running => matches!(next, Review | Ready | RevisionRequested),
            Review => matches!(next, Approved | RevisionRequested | Archived),
            RevisionRequested => matches!(next, Queued | Archived),
            Approved => matches!(next, Archived),
            Archived => false,
        }
    }

    /// Isi tugas hanya bisa diubah selama tidak ada run yang memakainya.
    pub const fn is_editable(self) -> bool {
        matches!(self, Self::Draft | Self::Ready | Self::RevisionRequested)
    }
}

impl RunStatus {
    pub const fn is_final(self) -> bool {
        !matches!(self, Self::Queued | Self::Running)
    }
}

impl Template {
    pub const fn kind(self) -> ExecutionKind {
        match self {
            Self::Checklist => ExecutionKind::Rules,
            Self::General | Self::Brief | Self::Script => ExecutionKind::Model,
        }
    }

    pub const fn reward_xp(self) -> i64 {
        match self {
            Self::General => 10,
            Self::Brief => 15,
            Self::Script => 25,
            Self::Checklist => 20,
        }
    }
}

impl Role {
    pub const fn can(self, ability: Ability) -> bool {
        match ability {
            Ability::Read => true,
            Ability::ChangeWork | Ability::RequestRun => {
                matches!(self, Self::Owner | Self::Admin | Self::Operator)
            }
            Ability::Review | Ability::Approve => {
                matches!(self, Self::Owner | Self::Admin | Self::Reviewer)
            }
            Ability::Connect
            | Ability::ManageCrew
            | Ability::ExportHistory
            | Ability::Automate
            | Ability::ReleaseStop => {
                matches!(self, Self::Owner | Self::Admin)
            }
            Ability::Backup => matches!(self, Self::Owner),
        }
    }
}

pub const fn level(xp: i64) -> i64 {
    1 + xp / 20
}

const MODEL_ID_BYTES: usize = 128;

/// ID model ikut masuk ke alamat permintaan, jadi hanya huruf, angka, dan `._:-` yang diterima.
pub fn is_model_id(text: &str) -> bool {
    text.len() <= MODEL_ID_BYTES
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
}

pub const TITLE_CHARS: usize = 160;
pub const INSTRUCTION_CHARS: usize = 16_000;
pub const NOTE_CHARS: usize = 4_000;
pub const EXCERPT_CHARS: usize = 8_000;
pub const EXCERPTS_PER_RUN: usize = 8;
pub const IMPORT_BYTES: usize = 5 * 1024 * 1024;
/// Berkas PDF, Word, atau Excel. Gambar di dalamnya ikut terhitung, dan tulisannya tetap paling banyak `IMPORT_BYTES`.
pub const DOCUMENT_BYTES: usize = 25 * 1024 * 1024;

/// Potongan teks menurut nomor karakter, awal inklusif dan akhir eksklusif. `None` bila kosong, terbalik, di luar
/// teks, atau lebih panjang dari [`EXCERPT_CHARS`].
pub fn excerpt(text: &str, start: usize, end: usize) -> Option<&str> {
    if end <= start || end - start > EXCERPT_CHARS {
        return None;
    }
    let mut edges = text.char_indices().map(|(index, _)| index).chain([text.len()]);
    let first = edges.nth(start)?;
    let last = edges.nth(end - start - 1)?;
    Some(&text[first..last])
}

/// Rentang byte pada layar menjadi nomor karakter.
pub fn scalar_range(text: &str, bytes: Range<usize>) -> Range<usize> {
    let start = text[..bytes.start].chars().count();
    start..start + text[bytes].chars().count()
}

/// Apakah `task` akan menunggu dirinya sendiri bila prasyaratnya menjadi `wanted`. Tiap `edges` berisi tugas dan
/// prasyaratnya.
pub fn closes_a_loop(edges: &[(&str, &str)], task: &str, wanted: &[&str]) -> bool {
    let mut open: Vec<&str> = wanted.to_vec();
    let mut seen: Vec<&str> = Vec::new();
    while let Some(next) = open.pop() {
        if next == task {
            return true;
        }
        if !seen.contains(&next) {
            seen.push(next);
            open.extend(edges.iter().filter(|(waits, _)| *waits == next).map(|(_, needed)| *needed));
        }
    }
    false
}

/// Teks bebas yang tampil apa adanya, boleh kosong dan boleh lebih dari satu baris.
pub fn is_note(text: &str, max_chars: usize) -> bool {
    !text.contains(|c: char| crate::is_misleading(c) && !matches!(c, '\n' | '\t'))
        && text.chars().count() <= max_chars
}
