//! Pesan yang boleh keluar. Hasil pembacaan aplikasi, isi tugas, dan isi notifikasi tidak punya jenis di sini.

use std::fmt::Write;

use cosmus_domain::{
    automation::Risk,
    inbox::{Category, SourceKey},
    plain,
    work::TaskStatus,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Batas `sendMessage`.
pub const TEXT_CHARS: usize = 4096;
/// Judul dalam satu pesan.
pub const TITLES_SHOWN: usize = 10;
const TITLE_CHARS: usize = 80;
const HIDDEN: &str = "[judul disembunyikan]";
const LINK: &str = "[tautan]";

/// Nilai enum domain disimpan sebagai katanya.
macro_rules! words {
    ($($module:ident: $kind:ty),+) => {$(
        mod $module {
            use serde::{Deserialize, Deserializer, Serializer, de::Error};

            pub fn serialize<S: Serializer>(value: &$kind, to: S) -> Result<S::Ok, S::Error> {
                to.serialize_str(value.as_str())
            }

            pub fn deserialize<'de, D: Deserializer<'de>>(from: D) -> Result<$kind, D::Error> {
                <$kind>::parse(&String::deserialize(from)?).ok_or_else(|| D::Error::custom("kata tidak dikenal"))
            }
        }
    )+};
}

words!(risk: super::Risk, source: super::SourceKey, category: super::Category, status: super::TaskStatus, why: super::Why);

cosmus_domain::keyed! {
    /// Mengapa sebuah perintah atau tombol ditolak.
    Why {
        UnknownCommand = "unknown_command",
        RunUsage = "run_usage",
        CancelUsage = "cancel_usage",
        Locked = "locked",
        Stopped = "stopped",
        Role = "role",
        NoWorkflow = "no_workflow",
        /// Workflow-nya bertanya, atau izin aplikasinya berubah.
        NeedsDesktop = "needs_desktop",
        NoRun = "no_run",
        /// Tombolnya sudah dipakai, kedaluwarsa, atau izinnya dicabut.
        Expired = "expired",
        /// Rencana lain sedang berjalan.
        RunActive = "run_active",
        TooMany = "too_many",
        Failed = "failed",
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Counts {
    /// Belum dikerjakan, termasuk yang antre.
    pub waiting_tasks: usize,
    pub in_progress: usize,
    pub in_review: usize,
    /// Run aplikasi yang menunggu persetujuan.
    pub waiting_runs: usize,
    pub running: usize,
    /// Token cloud dan lokal dalam 24 jam terakhir.
    pub tokens: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaskLine {
    #[serde(with = "status")]
    pub status: TaskStatus,
    pub title: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RunLine {
    pub reference: String,
    #[serde(with = "risk")]
    pub risk: Risk,
    pub title: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Report {
    Paired,
    Test,
    Help,
    Status {
        counts: Counts,
        is_locked: bool,
        is_stopped: bool,
    },
    Daily {
        counts: Counts,
    },
    /// Tanpa judul kecuali pemiliknya menyalakannya.
    Tasks {
        counts: Counts,
        tasks: Option<Vec<TaskLine>>,
    },
    Approvals {
        runs: Vec<RunLine>,
        /// Yang tidak muat di pesan ini.
        more: usize,
    },
    /// Selalu menyebut judul dan aplikasinya, karena orangnya memutuskan dari sini.
    ApprovalRequest {
        approval_id: String,
        reference: String,
        title: String,
        apps: Vec<String>,
        steps: usize,
    },
    Requested {
        reference: String,
        can_answer: bool,
    },
    Cancelled {
        reference: String,
    },
    Decided {
        reference: String,
        is_approved: bool,
    },
    Refused {
        #[serde(with = "why")]
        why: Why,
    },
    /// Perintah lama yang dibuang.
    Dropped {
        count: usize,
    },
    Notice {
        #[serde(with = "source")]
        source: SourceKey,
        #[serde(with = "category")]
        category: Category,
    },
}

impl Report {
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("laporan hanya berisi teks dan angka")
    }

    /// `None` untuk jenis yang tidak dikenal atau yang membawa isi tambahan.
    pub fn read(text: &str) -> Option<Self> {
        let stored: Value = serde_json::from_str(text).ok()?;
        let report = Self::deserialize(&stored).ok()?;
        (serde_json::to_value(&report).ok()? == stored).then_some(report)
    }

    /// Dikirim tanpa diminta saat itu juga, jadi ikut dijeda bersama laporan otomatis.
    pub const fn is_automatic(&self) -> bool {
        matches!(self, Self::Notice { .. } | Self::Daily { .. })
    }

    /// Permintaan persetujuan yang dijawab dengan tombol di pesan ini.
    pub fn approval(&self) -> Option<&str> {
        if let Self::ApprovalRequest { approval_id, .. } = self { Some(approval_id) } else { None }
    }

    /// Teks biasa. Dikirim tanpa `parse_mode`, sehingga tidak ada isi yang menjadi format.
    pub fn text(&self) -> String {
        let text = match self {
            Self::Paired => "Chat ini terpasang dengan COSMUS. Kirim /help untuk melihat perintahnya.".into(),
            Self::Test => "Pesan uji dari COSMUS. Sambungannya berfungsi.".into(),
            Self::Help => "Perintah COSMUS:\n\
                 /status - keadaan aplikasi dan jumlah pekerjaan\n\
                 /tasks - tugas yang belum selesai\n\
                 /approvals - run yang menunggu persetujuan\n\
                 /run <kode workflow> - mengajukan run, belum menjalankannya\n\
                 /cancel <kode run> - membatalkan run\n\n\
                 Kode workflow ada di halaman Workflow aplikasi di komputer."
                .into(),
            Self::Status { counts, is_locked, is_stopped } => {
                let lock = if *is_locked { "terkunci" } else { "terbuka" };
                let stop = if *is_stopped { "dihentikan" } else { "diizinkan" };
                format!("COSMUS menyala dan {lock}. Otomasi {stop}.\n\n{}", lines(counts))
            }
            Self::Daily { counts } => format!("Ringkasan harian COSMUS\n\n{}", lines(counts)),
            Self::Tasks { counts, tasks } => match tasks {
                None => format!(
                    "{}\n\nJudul hanya muncul bila diizinkan di Pengaturan dan COSMUS tidak terkunci.",
                    tasks_line(counts)
                ),
                Some(tasks) if tasks.is_empty() => "Tidak ada tugas yang belum selesai.".into(),
                Some(tasks) => {
                    let mut text = tasks_line(counts);
                    for TaskLine { status, title } in tasks {
                        let _ = write!(text, "\n- {title} ({})", status_name(*status));
                    }
                    text
                }
            },
            Self::Approvals { runs, .. } if runs.is_empty() => {
                "Tidak ada run yang menunggu persetujuan.".into()
            }
            Self::Approvals { runs, more } => {
                let mut text = "Run yang menunggu persetujuan:".to_owned();
                for RunLine { reference, risk, title } in runs {
                    let title = title.as_ref().map(|title| format!(" {title}")).unwrap_or_default();
                    let _ = write!(text, "\n- {reference}{title} ({})", risk_name(*risk));
                }
                if *more > 0 {
                    let _ = write!(text, "\n- dan {more} lainnya");
                }
                text.push_str("\n\nRun yang menulis atau mengirim hanya bisa disetujui di komputer.");
                text
            }
            Self::ApprovalRequest { reference, title, apps, steps, .. } => format!(
                "Setujui run {reference}?\n\nWorkflow: {title}\nAplikasi: {}\nLangkah: {steps}, semuanya hanya membaca\n\n\
                 Hasilnya tetap di komputer. Tombol ini berlaku paling lama 5 menit.",
                apps.join(", ")
            ),
            Self::Requested { reference, can_answer } => {
                let next =
                    if *can_answer { "Kirim /approvals untuk menjawabnya." } else { "Setujui di komputer." };
                format!("Run {reference} menunggu persetujuan dan belum berjalan. {next}")
            }
            Self::Cancelled { reference } => format!("Run {reference} dibatalkan."),
            Self::Decided { reference, is_approved: true } => format!("Run {reference} disetujui."),
            Self::Decided { reference, is_approved: false } => {
                format!("Run {reference} ditolak dan dibatalkan.")
            }
            Self::Refused { why } => refusal(*why).into(),
            Self::Dropped { count } => format!(
                "{count} pesan lama tidak dijalankan, karena komputernya tidak tersambung saat pesan itu dikirim. \
                 Kirim lagi bila masih perlu."
            ),
            Self::Notice { source, category } => format!("{} ({}).", notice(*category), source_name(*source)),
        };
        text.chars().take(TEXT_CHARS).collect()
    }
}

/// Judul yang boleh keluar: tanpa rahasia, tautan, sebutan akun, atau perintah yang bisa ditekan.
pub fn safe_title(title: &str) -> String {
    let Some(title) = cosmus_notifications::redacted(title) else { return HIDDEN.into() };
    let words = title.split(' ').map(|word| if is_domain(word) { LINK.into() } else { quiet(word) });
    let title = plain(&words.collect::<Vec<String>>().join(" "));
    if title.is_empty() {
        HIDDEN.into()
    } else if title.chars().count() > TITLE_CHARS {
        title.chars().take(TITLE_CHARS - 1).chain(['…']).collect()
    } else {
        title
    }
}

/// Telegram menjadikan nama domain sebagai tautan, juga tanpa `https://`.
fn is_domain(word: &str) -> bool {
    let word = word.trim_matches(|c: char| !c.is_alphanumeric());
    word.rsplit_once('.').is_some_and(|(name, end)| {
        !name.is_empty() && end.chars().count() >= 2 && end.chars().all(char::is_alphabetic)
    })
}

/// Tanda di depan kata yang membuatnya bisa ditekan dibuang.
fn quiet(word: &str) -> String {
    let mut quiet = String::with_capacity(word.len());
    let mut is_inside = false;
    for c in word.chars() {
        if is_inside || !matches!(c, '/' | '@' | '#' | '$') {
            quiet.push(c);
        }
        is_inside = c.is_alphanumeric();
    }
    quiet
}

fn tasks_line(counts: &Counts) -> String {
    let Counts { waiting_tasks, in_progress, in_review, .. } = counts;
    format!("Tugas: {waiting_tasks} menunggu, {in_progress} dikerjakan, {in_review} perlu ditinjau")
}

fn lines(counts: &Counts) -> String {
    let Counts { waiting_runs, running, tokens, .. } = counts;
    format!(
        "{}\nRun aplikasi: {waiting_runs} menunggu persetujuan, {running} berjalan\nToken 24 jam terakhir: {}",
        tasks_line(counts),
        grouped(*tokens)
    )
}

/// `1.250`.
fn grouped(number: i64) -> String {
    let digits = number.unsigned_abs().to_string();
    let mut grouped = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            grouped.push('.');
        }
        grouped.push(digit);
    }
    grouped
}

const fn status_name(status: TaskStatus) -> &'static str {
    match status {
        TaskStatus::Draft => "draf",
        TaskStatus::Ready => "siap",
        TaskStatus::Queued => "antre",
        TaskStatus::Running => "dikerjakan",
        TaskStatus::Review => "perlu ditinjau",
        TaskStatus::RevisionRequested => "perlu revisi",
        TaskStatus::Approved => "selesai",
        TaskStatus::Archived => "diarsipkan",
    }
}

const fn risk_name(risk: Risk) -> &'static str {
    match risk {
        Risk::ReadOnly => "hanya membaca",
        Risk::UiWrite => "menulis",
        Risk::ExternalSend => "mengirim keluar",
    }
}

const fn source_name(source: SourceKey) -> &'static str {
    match source {
        SourceKey::Cosmus => "COSMUS",
        SourceKey::Calendar => "Kalender",
        SourceKey::Reminders => "Pengingat",
        SourceKey::OtherApps => "Aplikasi lain",
    }
}

const fn notice(category: Category) -> &'static str {
    match category {
        Category::ReviewReady => "Ada hasil tugas yang perlu ditinjau",
        Category::TaskFailed => "Ada tugas yang gagal dikerjakan",
        Category::ApprovalWaiting => "Ada run yang menunggu persetujuan",
        Category::ConfirmationNeeded => "Ada run yang perlu dipastikan hasilnya",
        Category::FlowStopped => "Ada run yang berhenti",
        Category::EventSoon => "Ada acara yang segera dimulai",
        Category::ReminderDue => "Ada pengingat yang jatuh tempo",
    }
}

const fn refusal(why: Why) -> &'static str {
    match why {
        Why::UnknownCommand => "Perintah ini tidak dikenal. Kirim /help untuk melihat perintahnya.",
        Why::RunUsage => {
            "Tulis /run lalu satu kode workflow, misalnya /run baca-laporan. Kodenya ada di halaman Workflow aplikasi."
        }
        Why::CancelUsage => {
            "Tulis /cancel lalu delapan karakter kode run, misalnya /cancel 1a2b3c4d. Lihat kodenya dengan /approvals."
        }
        Why::Locked => "COSMUS sedang terkunci. Buka kuncinya di komputer, lalu kirim lagi.",
        Why::Stopped => "Otomasi sedang dihentikan. Pemilik atau admin bisa melepasnya di komputer.",
        Why::Role => "Role Anda di ruang kerja ini tidak mengizinkannya.",
        Why::NoWorkflow => "Tidak ada workflow aktif dengan kode itu.",
        Why::NeedsDesktop => {
            "Workflow ini perlu dijalankan dari komputer, karena meminta isian atau izinnya sudah berubah."
        }
        Why::NoRun => "Tidak ada run yang belum selesai dengan kode itu.",
        Why::Expired => "Tombol ini tidak berlaku lagi. Kirim /approvals untuk memintanya lagi.",
        Why::RunActive => "Run lain masih berjalan. Coba lagi setelah selesai.",
        Why::TooMany => "Terlalu banyak permintaan. Tunggu sebentar, atau jawab dulu run yang menunggu.",
        Why::Failed => "Perintahnya gagal dijalankan. Periksa COSMUS di komputer.",
    }
}
