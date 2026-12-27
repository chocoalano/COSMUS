//! Kata dan batas untuk notifikasi. Aturannya ada di `docs/06-security.md` bagian "Notifikasi dan Telegram".

use std::ops::RangeInclusive;

pub const RETENTION_DAYS: RangeInclusive<u16> = 1..=90;
/// Jeda terpanjang antara dua akibat dari satu aturan.
pub const COOLDOWN_MAX_MS: i64 = 24 * 60 * 60 * 1000;
/// Draf dan usulan dari satu aturan dalam 24 jam.
pub const EFFECTS_PER_DAY: usize = 20;
/// Notifikasi baru dari satu sumber dalam 24 jam.
pub const RECEIVED_PER_DAY: usize = 200;
/// Notifikasi yang diambil dalam satu pembacaan.
pub const RECEIVED_PER_READ: usize = 50;
/// Aturan dalam satu ruang kerja.
pub const RULES_MAX: usize = 50;

keyed! {
    SourceKind {
        Os = "os",
        Connector = "connector",
        App = "app",
    }
    SourceKey {
        /// Kejadian di ruang kerja ini sendiri.
        Cosmus = "cosmus",
        Calendar = "calendar",
        Reminders = "reminders",
        /// Notifikasi aplikasi lain lewat OS. Belum ada adapternya di OS mana pun.
        OtherApps = "other_apps",
    }
    SourceState {
        Disabled = "disabled",
        Active = "active",
        PermissionRequired = "permission_required",
        Unsupported = "unsupported",
    }
    /// Daftar tertutup. Kategori menentukan kalimat yang tampil, jadi isi notifikasi tidak bisa menambahnya.
    Category {
        ReviewReady = "task.review_ready",
        TaskFailed = "task.failed",
        ApprovalWaiting = "flow.approval_waiting",
        ConfirmationNeeded = "flow.confirmation_needed",
        FlowStopped = "flow.stopped",
        /// Sesudah tahap terakhirnya.
        FlowDone = "flow.succeeded",
        /// Syarat sebuah pantauan terpenuhi.
        VigilMet = "vigil.met",
        /// Pantauannya berakhir tanpa syaratnya terpenuhi, bukan karena orangnya.
        VigilEnded = "vigil.ended",
        EventSoon = "calendar.event_soon",
        ReminderDue = "reminder.due",
    }
    NoticeState {
        Unread = "unread",
        Read = "read",
        Dismissed = "dismissed",
    }
    Priority {
        Quiet = "quiet",
        Normal = "normal",
        Important = "important",
    }
    Effect {
        Triage = "triage",
        DraftTask = "draft_task",
        ProposeWorkflow = "propose_workflow",
        /// Mengabarkan sumber dan kategorinya lewat Telegram.
        ReportMetadata = "report_metadata",
    }
    /// Yang terjadi ketika sebuah aturan cocok.
    MatchEnd {
        Marked = "marked",
        Drafted = "drafted",
        Proposed = "proposed",
        /// Kabarnya masuk antrean Telegram.
        Relayed = "relayed",
        /// Ditahan jeda aturannya.
        Cooling = "cooling",
        /// Ditahan kuota harian aturannya.
        OverQuota = "over_quota",
        /// Proyek, versi workflow, atau chat yang dituju sudah tidak berlaku.
        Stale = "stale",
    }
    /// Bagian hari menurut jam perangkat.
    Hours {
        Any = "any",
        /// Pukul 08.00 sampai 17.00.
        Day = "day",
        Outside = "outside",
    }
}

impl SourceKey {
    pub const fn kind(self) -> SourceKind {
        match self {
            Self::Cosmus => SourceKind::App,
            Self::Calendar | Self::Reminders => SourceKind::Connector,
            Self::OtherApps => SourceKind::Os,
        }
    }

    /// Yang bisa datang dari sumber ini. Kategori lain ditolak.
    pub const fn categories(self) -> &'static [Category] {
        match self {
            Self::Cosmus => &[
                Category::ReviewReady,
                Category::TaskFailed,
                Category::ApprovalWaiting,
                Category::ConfirmationNeeded,
                Category::FlowStopped,
                Category::FlowDone,
                Category::VigilMet,
                Category::VigilEnded,
            ],
            Self::Calendar => &[Category::EventSoon],
            Self::Reminders => &[Category::ReminderDue],
            Self::OtherApps => &[],
        }
    }
}

impl Hours {
    /// `hour` 0 sampai 23.
    pub const fn covers(self, hour: u8) -> bool {
        let is_day = hour >= 8 && hour < 17;
        match self {
            Self::Any => true,
            Self::Day => is_day,
            Self::Outside => !is_day,
        }
    }
}

impl Effect {
    /// Yang membuat sesuatu, sehingga dibatasi jeda dan kuota.
    pub const fn makes_something(self) -> bool {
        matches!(self, Self::DraftTask | Self::ProposeWorkflow | Self::ReportMetadata)
    }
}
