//! Kata dan batas otomasi perangkat. Aturannya ada di `docs/06-security.md`, dan skemanya di `docs/03-database.md`.

use std::ops::RangeInclusive;

pub const STEPS_PER_RUN: usize = 20;
/// Waktu kerja satu run. Menunggu keputusan orang tidak ikut dihitung.
pub const RUN_MS: i64 = 10 * 60 * 1000;
/// Selama ini run boleh menunggu keputusan. Sesudahnya keadaan yang mendasarinya dianggap sudah lama.
pub const WAIT_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Teks yang dibaca dari aplikasi lain dihapus sesudah ini.
pub const SEEN_TEXT_MS: i64 = 7 * 24 * 60 * 60 * 1000;
/// Berapa lama sebuah langkah menunggu kontrolnya muncul, dalam detik.
pub const APPEAR_SECONDS: u16 = 5;
pub const LONGEST_APPEAR_SECONDS: u16 = 120;
/// Umur satu persetujuan dan satu bukti kehadiran.
pub const APPROVAL_MS: i64 = 5 * 60 * 1000;
pub const VALUE_CHARS: usize = 16_000;
pub const LABEL_CHARS: usize = 200;
/// Alamat web terpanjang yang bisa dibuka.
pub const ADDRESS_CHARS: usize = 2_000;
/// Teks yang disimpan dari satu langkah membaca.
pub const READ_CHARS: usize = 8_000;
/// Ketikan lewat layar harus bisa dibaca ulang dari layar, jadi jauh lebih pendek dari [`VALUE_CHARS`].
pub const TYPED_CHARS: usize = 1_000;
/// Layar yang dibaca satu langkah yang menggulir, termasuk yang pertama.
pub const SCROLL_PAGES: RangeInclusive<u8> = 2..=10;
/// Percakapan yang dibuka satu langkah, dan layar yang dibaca dari tiap percakapan.
pub const TOUR_NAMES: usize = 10;
pub const TOUR_PAGES: RangeInclusive<u8> = 1..=5;
/// Nama di jalur sebuah butir menu, mulai dari bilah menunya.
pub const MENU_NAMES: RangeInclusive<usize> = 2..=4;
/// Berkas terbesar yang dibuka. Isinya dibaca seluruhnya untuk memastikan berkasnya masih sama.
pub const FILE_BYTES: u64 = 50_000_000;
/// Batas satu sesi Kendali AI. Menunggu jawaban orangnya tidak dihitung sebagai waktu kerja, tetapi sesinya tidak pernah
/// lebih lama dari batas terpanjangnya.
pub const CONTROL_STEPS: RangeInclusive<u8> = 1..=60;
pub const CONTROL_MINUTES: RangeInclusive<u8> = 1..=30;
pub const USUAL_STEPS: u8 = 25;
pub const USUAL_MINUTES: u8 = 10;
/// Berapa kali modelnya ditanya dalam satu sesi, dan langkah terbanyak di satu jawabannya.
pub const CONTROL_ROUNDS: i64 = 20;
pub const STEPS_PER_ROUND: usize = 3;
pub const GOAL_CHARS: usize = 2_000;
/// Batas satu pantauan: lamanya, tulisan yang ditunggu, dan berapa lama isinya tidak berubah.
pub const VIGIL_MINUTES: RangeInclusive<u16> = 1..=480;
pub const VIGIL_STILL_MINUTES: RangeInclusive<u16> = 1..=60;
pub const VIGIL_TEXTS: usize = 3;
pub const VIGILS_AT_ONCE: usize = 3;

keyed! {
    /// Daftar aksi tertutup. Tidak bisa ditambah lewat konfigurasi, workflow, atau impor.
    ActionKey {
        Launch = "app.launch",
        Focus = "window.focus",
        Read = "ui.read",
        SetText = "ui.set_text",
        Invoke = "ui.invoke",
        /// Aksi untuk aplikasi yang tidak menyebutkan kontrolnya.
        ScreenRead = "screen.read",
        ScreenType = "screen.type",
        ScreenPress = "screen.press",
        /// Menarik dari satu tulisan ke tulisan lain di jendela yang sama.
        ScreenDrag = "screen.drag",
        /// Seperti `ScreenRead`, lalu menggulir dan membaca lagi.
        ScreenScroll = "screen.scroll",
        /// Membuka percakapan yang namanya disebut satu per satu, lalu membacanya seperti `ScreenScroll`.
        ScreenTour = "screen.tour",
        /// Membuka satu percakapan, menulis di kolom pesannya, lalu mengirimnya. Hanya ditawarkan COSMUS sebagai jawaban
        /// atas perintah membalas, jadi tidak bisa ditulis di workflow buatan orang atau usulan model.
        ScreenReply = "screen.reply",
        /// Memilih satu butir di menu pilihan sebuah kontrol.
        Select = "ui.select",
        /// Menekan satu butir di bilah menu aplikasinya.
        Menu = "ui.menu",
        /// Menekan satu tombol papan ketik di sebuah kolom.
        Key = "ui.key",
        /// Satu pintasan dari daftar tertutup, dijalankan sebagai butir menunya.
        Shortcut = "ui.shortcut",
        /// Membuka satu berkas yang dipilih orangnya.
        OpenFile = "app.open_file",
        /// Membuka satu alamat web yang ditulis orangnya. Hanya untuk browser.
        OpenUrl = "app.open_url",
        /// Ada di skema, tetapi belum bisa direncanakan.
        RunModel = "task.run_model",
    }
    Risk {
        ReadOnly = "read_only",
        UiWrite = "ui_write",
        ExternalSend = "external_send",
    }
    Platform {
        Windows = "windows",
        Linux = "linux",
        MacOs = "macos",
    }
    WorkflowState {
        Draft = "draft",
        Active = "active",
        Archived = "archived",
    }
    /// Siapa yang menulis sebuah versi workflow.
    Author {
        User = "user",
        ModelSuggestion = "model_suggestion",
        Import = "import",
    }
    Origin {
        Desktop = "desktop",
        Telegram = "telegram",
        Notification = "notification",
    }
    FlowStatus {
        Draft = "draft",
        PendingApproval = "pending_approval",
        Queued = "queued",
        Running = "running",
        Succeeded = "succeeded",
        Blocked = "blocked",
        Failed = "failed",
        Cancelled = "cancelled",
        /// Sebuah efek mungkin terjadi, dan hanya orang yang bisa memastikannya.
        NeedsConfirmation = "needs_confirmation",
    }
    StepStatus {
        Pending = "pending",
        AwaitingApproval = "awaiting_approval",
        Ready = "ready",
        Dispatching = "dispatching",
        Verified = "verified",
        Blocked = "blocked",
        Failed = "failed",
        Cancelled = "cancelled",
        NeedsConfirmation = "needs_confirmation",
    }
    /// Satu langkah yang dipilih model di sesi Kendali AI.
    ControlStatus {
        Ready = "ready",
        /// Menunggu jawaban orangnya.
        Waiting = "waiting",
        Allowed = "allowed",
        Declined = "declined",
        Dispatching = "dispatching",
        /// Tempatnya ditandai di layar. Yang melakukannya orangnya.
        Shown = "shown",
        Done = "done",
        /// Sudah dilakukan, dan akibatnya hanya terlihat di layar.
        Unproven = "unproven",
        Failed = "failed",
        Refused = "refused",
    }
    /// Satu jendela yang dilihat berkala sampai syaratnya terpenuhi.
    VigilStatus {
        Watching = "watching",
        Met = "met",
        /// Waktunya habis sebelum syaratnya terpenuhi.
        Expired = "expired",
        /// Dihentikan orangnya, atau tidak bisa dilanjutkan. Kodenya alasannya.
        Stopped = "stopped",
    }
    ApprovalState {
        Pending = "pending",
        Approved = "approved",
        Rejected = "rejected",
        Expired = "expired",
        Consumed = "consumed",
        Revoked = "revoked",
    }
    Channel {
        Desktop = "desktop",
        Telegram = "telegram",
    }
    /// Tindakan yang dibuktikan dengan kehadiran orangnya.
    Purpose {
        UnlockApp = "unlock_app",
        SetLockPin = "set_lock_pin",
        ExportBackup = "export_backup",
        RestoreBackup = "restore_backup",
        /// Menghapus satu ruang kerja beserta kuncinya.
        DeleteWorkspace = "delete_workspace",
        /// Mengizinkan workspace mengirim isi ke provider cloud, atau menghubungkan satu provider. Objeknya
        /// membedakan keduanya.
        EnableCloud = "enable_cloud",
        /// Mengizinkan otomasi pada satu aplikasi.
        GrantTarget = "grant_target",
        /// Menyetujui rencana dan langkah tulis dari satu run.
        AutomationRun = "automation_run",
        /// Menyetujui satu langkah atau satu run cloud yang mengirim ke luar.
        ExternalSend = "external_send",
        ReleaseStop = "release_stop",
        /// Memasangkan chat Telegram, atau mengizinkannya menyetujui run baca-saja.
        PairTelegram = "pair_telegram",
        /// Menghapus semua data kerja uji coba di perangkat ini.
        EraseData = "erase_data",
    }
}

impl ActionKey {
    /// Yang bisa diizinkan pada aplikasi selain browser. Semuanya kecuali [`Self::ScreenReply`] juga bisa ditulis di workflow.
    pub const PLANNABLE: &'static [Self] = &[
        Self::Launch,
        Self::Focus,
        Self::Read,
        Self::SetText,
        Self::Invoke,
        Self::ScreenRead,
        Self::ScreenType,
        Self::ScreenPress,
        Self::ScreenDrag,
        Self::ScreenScroll,
        Self::ScreenTour,
        Self::ScreenReply,
        Self::Select,
        Self::Menu,
        Self::Key,
        Self::Shortcut,
        Self::OpenFile,
    ];
    /// Yang bisa diizinkan pada browser. Selain membaca dan membuka alamat, semuanya hanya berlaku di dalam satu situs
    /// yang disebut.
    pub const IN_BROWSER: &'static [Self] =
        &[Self::Read, Self::ScreenRead, Self::SetText, Self::Invoke, Self::Select, Self::Key, Self::OpenUrl];
    /// Yang tidak mengubah apa pun di aplikasinya.
    pub const READING: &'static [Self] = &[Self::Read, Self::ScreenRead];
    /// Yang boleh berjalan atas perintah orangnya sendiri dari chat, tanpa pertanyaan lagi. Menggulir dan membuka
    /// percakapan ikut, karena tanpa itu isinya tidak terbaca.
    pub const ON_REQUEST: &'static [Self] =
        &[Self::Read, Self::ScreenRead, Self::ScreenScroll, Self::ScreenTour];

    /// Yang bisa ditunjuk di mode penunjuk, untuk aplikasi yang kontrolnya atau layarnya boleh dibaca. Tidak ada yang
    /// dijalankan COSMUS di mode itu, jadi izin membaca sudah cukup.
    pub fn pointed(allowed: &[Self]) -> Vec<Self> {
        let of = |sight: Self, shown: &[Self]| if allowed.contains(&sight) { shown.to_vec() } else { vec![] };
        let mut keys = of(Self::Read, &[Self::SetText, Self::Invoke]);
        keys.extend(of(Self::ScreenRead, &[Self::ScreenType, Self::ScreenPress, Self::ScreenScroll]));
        keys
    }

    /// Yang bisa dipilih model di sesi Kendali AI. Menjalankan model tidak ikut, begitu juga menu, pilihan, tombol papan
    /// ketik, pintasan, dan berkas. Semuanya butuh jawaban orangnya untuk tiap langkah.
    pub const CONTROL: &'static [Self] = &[
        Self::Launch,
        Self::Focus,
        Self::Read,
        Self::SetText,
        Self::Invoke,
        Self::ScreenRead,
        Self::ScreenType,
        Self::ScreenPress,
        Self::ScreenScroll,
        Self::ScreenTour,
        Self::ScreenReply,
    ];
}

impl Risk {
    const fn weight(self) -> u8 {
        match self {
            Self::ReadOnly => 0,
            Self::UiWrite => 1,
            Self::ExternalSend => 2,
        }
    }

    /// Yang lebih berat dari dua kelas.
    #[must_use]
    pub const fn or(self, other: Self) -> Self {
        if other.weight() > self.weight() { other } else { self }
    }

    pub const fn is_read_only(self) -> bool {
        matches!(self, Self::ReadOnly)
    }
}

impl FlowStatus {
    pub const fn is_final(self) -> bool {
        matches!(
            self,
            Self::Succeeded | Self::Blocked | Self::Failed | Self::Cancelled | Self::NeedsConfirmation
        )
    }
}

impl StepStatus {
    /// Belum pernah mencoba efeknya.
    pub const fn is_untried(self) -> bool {
        matches!(self, Self::Pending | Self::AwaitingApproval | Self::Ready)
    }
}

impl Purpose {
    /// Bukti untuk tujuan ini hanya sah bila menyebut objeknya.
    pub const fn has_subject(self) -> bool {
        matches!(
            self,
            Self::DeleteWorkspace
                | Self::EnableCloud
                | Self::GrantTarget
                | Self::AutomationRun
                | Self::ExternalSend
                | Self::PairTelegram
        )
    }
}

/// Satu tindakan yang dibuktikan: tujuannya, dan ID yang dikenainya bila ada.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Act {
    purpose: Purpose,
    subject: Option<String>,
}

impl Act {
    pub fn on(purpose: Purpose, subject: impl Into<String>) -> Self {
        Self { purpose, subject: Some(subject.into()) }
    }

    /// Bukti untuk `self` berlaku bagi `other`. Tujuan yang membutuhkan objek tidak pernah berlaku tanpanya.
    pub fn covers(&self, other: &Self) -> bool {
        self == other && self.purpose.has_subject() == self.subject.is_some()
    }
}

impl From<Purpose> for Act {
    fn from(purpose: Purpose) -> Self {
        Self { purpose, subject: None }
    }
}
