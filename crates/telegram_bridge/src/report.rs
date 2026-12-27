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

use crate::team::Team;

/// Batas `sendMessage`.
pub const TEXT_CHARS: usize = 4096;
/// Judul dalam satu pesan.
pub const TITLES_SHOWN: usize = 10;
const TITLE_CHARS: usize = 80;
const HIDDEN: &str = "[judul disembunyikan]";
const LINK: &str = "[tautan]";

/// Nilai enum disimpan sebagai katanya.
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

pub(crate) use words;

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
        /// Hanya untuk chat yang mengelola tim.
        NotInCharge = "not_in_charge",
        TaskUsage = "task_usage",
        CodeUsage = "code_usage",
        ReviseUsage = "revise_usage",
        NoAgent = "no_agent",
        AgentInactive = "agent_inactive",
        NoTask = "no_task",
        /// Tugasnya tidak sedang di tahap yang cocok untuk perintah itu.
        WrongStage = "wrong_stage",
        NoModel = "no_model",
        /// Biayanya tidak bisa diperkirakan.
        NoPrice = "no_price",
        CostLimit = "cost_limit",
        /// Isinya berubah sejak ditanyakan.
        Changed = "changed",
        /// Aplikasi yang disebut belum diizinkan di ruang kerja ini.
        AppNotReady = "app_not_ready",
        /// Sudah diizinkan, tetapi tidak terbuka atau jendelanya tidak ada.
        AppNotOpen = "app_not_open",
        /// Berkasnya diganti selagi terbuka, atau penanda tangannya bukan lagi yang diizinkan.
        AppChanged = "app_changed",
        /// Izin OS yang kurang.
        NeedsControls = "needs_controls",
        NeedsScreen = "needs_screen",
        NoTalks = "no_talks",
        /// Pengenal tulisan milik OS-nya sendiri tidak bekerja.
        NoReader = "no_reader",
        /// Komputernya sendiri terkunci atau tidur. COSMUS yang terkunci adalah [`Why::Locked`].
        Asleep = "asleep",
        NoResult = "no_result",
        /// Tombol kerja yang sudah dipakai, kedaluwarsa, atau diganti.
        OldButton = "old_button",
        /// Kalimat biasa, dan tidak ada tugas yang menunggunya.
        NobodyWaits = "nobody_waits",
        /// Tugas yang dijawab masih dikerjakan atau masih menunggu bahannya.
        NoResultYet = "no_result_yet",
        /// Tugas yang dijawab sudah disetujui.
        AlreadyDone = "already_done",
        /// Terlalu panjang, atau memuat karakter yang tidak terlihat.
        BadText = "bad_text",
        /// Kalimat yang hanya setuju atau menolak. Itu selalu lewat tombol.
        UseButton = "use_button",
        /// Perintah membalas tanpa nama percakapan yang dikenal.
        WhichChat = "which_chat",
        /// Sudah dicari di daftar percakapannya, dan tidak ada yang bernama itu.
        ChatMissing = "chat_missing",
        /// Lebih dari satu percakapan cocok dengan yang ditulis orangnya.
        ManyChats = "many_chats",
    }
}

/// Kolom yang ditambahkan belakangan tidak ditulis selama nol, sehingga pesan yang sudah antre tetap terbaca.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Counts {
    /// Belum dikerjakan, termasuk yang antre.
    pub waiting_tasks: usize,
    pub in_progress: usize,
    pub in_review: usize,
    /// Run aplikasi yang menunggu persetujuan.
    pub waiting_runs: usize,
    /// Run yang akibatnya harus dipastikan orang.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub unsure_runs: usize,
    pub running: usize,
    /// Run yang selesai dalam 24 jam terakhir.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub finished_runs: usize,
    /// Run yang gagal atau terhenti dalam 24 jam terakhir, kecuali karena orangnya atau karena kunci.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub failed_runs: usize,
    /// Token cloud dan lokal dalam 24 jam terakhir.
    pub tokens: i64,
}

fn is_zero(count: &usize) -> bool {
    *count == 0
}

fn is_false(value: &bool) -> bool {
    !value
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
        /// Yang akibatnya harus dipastikan orang. Hanya bisa dijawab di komputer.
        #[serde(default, skip_serializing_if = "is_zero")]
        unsure: usize,
        /// Chat ini mengelola tim, jadi semuanya ditanyakan di sini.
        #[serde(default, skip_serializing_if = "is_false")]
        asks_all: bool,
    },
    /// Jawaban selama aplikasinya terkunci: hanya jumlah.
    Waiting {
        approvals: usize,
        unsure: usize,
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
    /// Untuk chat yang mengelola tim. Teks lengkapnya disusun dari database saat dikirim.
    Team {
        about: Team,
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
        match self {
            Self::ApprovalRequest { approval_id, .. }
            | Self::Team { about: Team::Consent { approval_id, .. } } => Some(approval_id),
            _ => None,
        }
    }

    pub const fn team(&self) -> Option<&Team> {
        if let Self::Team { about } = self { Some(about) } else { None }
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
            Self::Waiting { approvals: 0, unsure: 0 } => {
                "Tidak ada run yang menunggu keputusan Anda. COSMUS sedang terkunci.".into()
            }
            Self::Waiting { approvals, unsure } => {
                let approvals = (*approvals > 0).then(|| format!("{approvals} run menunggu persetujuan."));
                let unsure = (*unsure > 0).then(|| unsure_runs(*unsure));
                let lines: Vec<_> = approvals.into_iter().chain(unsure).collect();
                format!(
                    "{}\n\nCOSMUS sedang terkunci, jadi hanya jumlahnya yang disebut. Jawab di komputer.",
                    lines.join("\n")
                )
            }
            Self::Approvals { runs, unsure: 0, .. } if runs.is_empty() => {
                "Tidak ada run yang menunggu persetujuan.".into()
            }
            Self::Approvals { runs, unsure, .. } if runs.is_empty() => {
                format!("{}\n\nTidak ada run yang menunggu persetujuan.", unsure_runs(*unsure))
            }
            Self::Approvals { runs, more, unsure, asks_all } => {
                let mut text = "Run yang menunggu persetujuan:".to_owned();
                for RunLine { reference, risk, title } in runs {
                    let title = title.as_ref().map(|title| format!(" {title}")).unwrap_or_default();
                    let _ = write!(text, "\n- {reference}{title} ({})", risk_name(*risk));
                }
                if *more > 0 {
                    let _ = write!(text, "\n- dan {more} lainnya");
                }
                text.push_str(if *asks_all {
                    "\n\nPertanyaannya menyusul di bawah, dengan semua langkah dan nilainya."
                } else {
                    "\n\nRun yang menulis atau mengirim hanya bisa disetujui di komputer."
                });
                if *unsure > 0 {
                    let _ = write!(text, "\n{}", unsure_runs(*unsure));
                }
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
            Self::Team { about } => about.summary(),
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
    let Counts { waiting_runs, unsure_runs, running, finished_runs, failed_runs, tokens, .. } = counts;
    format!(
        "{}\nRun aplikasi: {waiting_runs} menunggu persetujuan, {unsure_runs} perlu dipastikan, {running} berjalan\n\
         Run 24 jam terakhir: {finished_runs} selesai, {failed_runs} gagal atau terhenti\n\
         Token 24 jam terakhir: {}",
        tasks_line(counts),
        grouped(*tokens)
    )
}

fn unsure_runs(count: usize) -> String {
    format!("{count} run perlu dipastikan hasilnya di komputer.")
}

/// `1.250`.
pub(crate) fn grouped(number: i64) -> String {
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

pub(crate) const fn status_name(status: TaskStatus) -> &'static str {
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
        Category::FlowDone => "Ada run yang selesai",
        Category::VigilMet => "Ada pantauan yang syaratnya terpenuhi",
        Category::VigilEnded => "Ada pantauan yang berakhir tanpa syaratnya terpenuhi",
        Category::EventSoon => "Ada acara yang segera dimulai",
        Category::ReminderDue => "Ada pengingat yang jatuh tempo",
    }
}

pub(crate) const fn refusal(why: Why) -> &'static str {
    match why {
        Why::UnknownCommand => "Perintah ini tidak dikenal. Kirim /help untuk melihat perintahnya.",
        Why::RunUsage => {
            "Tulis /run lalu satu kode workflow, misalnya /run baca-laporan. Kodenya ada di halaman Workflow aplikasi."
        }
        Why::CancelUsage => {
            "Tulis /cancel lalu delapan karakter kode run, misalnya /cancel 1a2b3c4d. Lihat kodenya dengan /approvals."
        }
        Why::Locked => "COSMUS sedang terkunci. Buka kuncinya di komputer, lalu coba lagi.",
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
        Why::NotInCharge => {
            "Chat ini belum boleh mengelola tim. Nyalakan Kelola tim dari chat ini di Pengaturan, bagian Telegram, di \
             komputer."
        }
        Why::TaskUsage => {
            "Tulis /task lalu nama agen dan tugasnya, misalnya /task Mira rangkum laporan minggu ini. Lihat namanya \
             dengan /agents."
        }
        Why::CodeUsage => "Tulis perintahnya lalu delapan karakter kode tugas. Lihat kodenya dengan /tasks.",
        Why::ReviseUsage => {
            "Tulis catatannya sesudah /revise, misalnya /revise tambahkan angka tiap toko. Atau cukup balas pesan \
             tugasnya dengan kalimat biasa. Kode tugas, misalnya /revise 1a2b3c4d catatannya, hanya perlu untuk tugas \
             yang lebih lama."
        }
        Why::NoAgent => "Tidak ada agen dengan nama itu. Lihat namanya dengan /agents.",
        Why::AgentInactive => "Agen itu sedang nonaktif. Pilih agen lain, atau aktifkan di komputer.",
        Why::NoTask => "Tidak ada tugas dengan kode itu. Lihat kodenya dengan /tasks.",
        Why::WrongStage => {
            "Tugas itu sedang tidak di tahap yang cocok untuk perintah ini. Lihat keadaannya dengan /tasks."
        }
        Why::NoModel => {
            "Belum ada model AI yang bisa dipakai. Pasang model di Model AI, atau izinkan dan hubungkan model cloud di \
             Pengaturan."
        }
        Why::NoPrice => {
            "Harga modelnya belum diisi, jadi biayanya tidak bisa diperkirakan. Isi di komputer: Pengaturan, bagian Model \
             cloud."
        }
        Why::CostLimit => {
            "Batas biaya model cloud tidak cukup untuk permintaan ini, jadi tidak ada yang dikirim. Batasnya ada di \
             komputer: Pengaturan, bagian Model cloud."
        }
        Why::Changed => "Isinya berubah sejak ditanyakan, jadi tidak ada yang dikirim. Kirim /work lagi.",
        Why::AppNotReady => "Aplikasinya belum diizinkan di komputer.",
        Why::AppNotOpen => "Aplikasinya tidak terbuka atau jendelanya tidak terlihat.",
        Why::AppChanged => "Aplikasinya baru diperbarui atau diganti.",
        Why::NeedsControls => "COSMUS belum mendapat izin Aksesibilitas di komputer.",
        Why::NeedsScreen => "COSMUS belum mendapat izin Perekaman Layar di komputer.",
        Why::Asleep => "Komputernya terkunci atau sedang tidur. Buka dulu, lalu ulangi.",
        Why::NoResult => "Tugas itu belum punya hasil.",
        Why::OldButton => {
            "Tombol ini tidak berlaku lagi. Minta lagi persetujuannya dengan /approvals, hasilnya dengan /result, atau \
             pengirimannya ke cloud dengan /work."
        }
        Why::NobodyWaits => {
            "Belum ada tugas yang menunggu jawaban Anda, jadi kalimat ini tidak dikerjakan. Balas pesan sebuah tugas \
             untuk menjawabnya, atau awali dengan nama agen untuk memberi tugas baru, misalnya: Mira rangkum laporan \
             minggu ini. Lihat namanya dengan /agents."
        }
        Why::NoResultYet => {
            "Tugas itu belum sampai ke hasilnya. Tunggu jawaban agennya di sini, lalu balas pesan itu."
        }
        Why::AlreadyDone => {
            "Tugas itu sudah selesai dan disetujui. Untuk pekerjaan baru, awali pesan Anda dengan nama agennya."
        }
        Why::UseButton => {
            "Kalimat biasa tidak pernah menyetujui atau menolak. Tekan tombol di bawah pesannya, atau tulis apa yang \
             perlu diubah."
        }
        Why::BadText => {
            "Teksnya terlalu panjang atau memuat karakter yang tidak terlihat. Tulis ulang lebih singkat, tanpa emoji \
             gabungan."
        }
        Why::WhichChat => "Belum jelas percakapan mana yang harus dibalas.",
        Why::ChatMissing => "Percakapan dengan nama itu tidak ketemu.",
        Why::ManyChats => "Lebih dari satu percakapan cocok dengan nama itu.",
        Why::NoTalks => "Daftar percakapannya tidak terbaca.",
        Why::NoReader => "Pembaca layar di komputer sedang tidak bekerja.",
    }
}
