//! Desktop di luar COSMUS. Satu-satunya crate yang menyentuh aplikasi lain, dan efeknya hanya lewat
//! [`ApprovedStep`].

mod bundle;
mod files;
mod load;
mod machine;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod macos_agenda;
#[cfg(target_os = "macos")]
mod macos_apps;
#[cfg(target_os = "macos")]
mod macos_ax;
#[cfg(target_os = "macos")]
mod macos_film;
#[cfg(target_os = "macos")]
mod macos_hand;
#[cfg(target_os = "macos")]
mod macos_load;
#[cfg(target_os = "macos")]
mod macos_marker;
#[cfg(target_os = "macos")]
mod macos_pdf;
#[cfg(target_os = "macos")]
mod macos_screen;
#[cfg(target_os = "macos")]
mod macos_stop;
#[cfg(target_os = "macos")]
mod native;
#[cfg(not(target_os = "macos"))]
#[path = "no_native.rs"]
mod native;
mod nothing;
#[cfg(any(target_os = "macos", test))]
mod pages;
mod process;
#[cfg(any(target_os = "macos", test))]
mod sight;
#[cfg(any(target_os = "macos", test))]
mod takeover;
mod unread;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod windows_cage;

use std::{fmt, ops::Range};

use cosmus_approval::{Action, App, ApprovedStep, Control, Mark, SeenApp, SeenElement};

pub use bundle::{Bundle, os_version};
pub use files::{is_same as is_same_file, picked as picked_file};
pub use load::{CpuTime, OwnLoad, cpu_time, own_load};
pub use machine::{device, memory_of};
#[cfg(target_os = "macos")]
pub use macos_agenda::NativeAgenda;
#[cfg(target_os = "macos")]
pub use macos_stop::StopSwitch;
pub use native::NativeDesktop;
#[cfg(not(target_os = "macos"))]
pub use native::{NativeAgenda, StopSwitch};
pub use nothing::Nothing;
pub use process::{forbid_core_dumps, is_elevated};
pub use unread::unread_reason;
#[cfg(windows)]
pub use windows_cage::{Cage, CageEnd, Caged};

/// Judul panel melayang COSMUS. Dipakai untuk mengenali jendelanya sendiri.
pub const PANEL: &str = "COSMUS sedang bekerja";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Permission {
    Granted,
    Missing,
}

/// Keadaan sesi OS untuk gerbang 3. Keadaan yang tidak bisa dipastikan dianggap tidak interaktif.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OsSession {
    Interactive,
    Locked,
    NotInteractive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BridgeError {
    #[error("platform ini belum didukung")]
    Unsupported,
    #[error("izin aksesibilitas belum diberikan")]
    PermissionMissing,
    #[error("izin perekaman layar belum diberikan")]
    ScreenPermissionMissing,
    #[error("aplikasi ini tidak pernah boleh dikendalikan")]
    Forbidden,
    #[error("aplikasi tidak berjalan, atau penanda tangannya berubah")]
    AppChanged,
    #[error("kontrol tidak ditemukan atau berubah")]
    NotFound,
    #[error("lebih dari satu kontrol cocok")]
    Ambiguous,
    #[error("field rahasia tidak pernah dibaca atau diisi")]
    SecretField,
    #[error("kontrol tidak bisa diisi atau ditekan")]
    NotWritable,
    #[error("sekitarnya menyebut tindakan yang hanya boleh dilakukan orangnya")]
    Refused,
    #[error("tempat itu tertutup jendela lain")]
    Covered,
    #[error("targetnya bergeser atau berubah setelah diizinkan")]
    Moved,
    #[error("kolom tujuannya tidak bisa dipastikan")]
    Unproven,
    #[error("kolom pesannya sudah berisi tulisan lain")]
    Occupied,
    #[error("aplikasinya mengubah tulisan yang diketik, jadi tidak dikirim")]
    Altered,
    #[error("pesannya sudah diketik tetapi belum dikirim")]
    Unsent,
    #[error("OS tidak bisa membaca tulisan di layar")]
    Unreadable,
    #[error("aplikasi target tidak menjawab")]
    TargetUnavailable,
    #[error("berkasnya hilang atau berubah sejak dipilih")]
    FileChanged,
    #[error("orangnya sedang memakai mouse atau papan ketik")]
    PersonActive,
    #[error("izinnya sudah lewat atau otomasi dihentikan")]
    Withdrawn,
}

/// Yang bisa dilakukan dengan pengenal tulisan yang sekarang bekerja.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Clarity {
    Full,
    /// Hanya pengenal cadangannya yang bekerja. Cukup untuk membaca, tidak cukup teliti untuk menentukan yang ditekan.
    ReadingOnly,
}

/// Aplikasi yang sedang berjalan dan identitasnya bisa diverifikasi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundApp {
    /// Ditulis pembuat aplikasinya, jadi bisa meniru aplikasi lain. Tampilkan bersama identitasnya.
    pub name: String,
    pub app: App,
    pub is_developer_tool: bool,
}

/// Akhir sebuah langkah. Yang tidak pasti tidak pernah disamakan dengan gagal, karena efeknya mungkin sudah terjadi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Teks dari aplikasi lain. Data, bukan perintah.
    Read(String),
    /// Keadaan sesudahnya dibaca ulang dan sesuai dengan yang disetujui.
    Verified,
    /// Berhenti sebelum efeknya. Pasti tidak ada yang terjadi.
    NotDone(BridgeError),
    /// Efeknya mungkin terjadi. Tidak pernah diulang otomatis.
    Uncertain,
    /// Kolomnya sudah diklik dan ketikannya mungkin baru sebagian. Sisanya sengaja tidak dikirim.
    Partial,
}

/// Yang bisa ditanyakan dan dilakukan pada desktop. Hanya [`Desktop::perform`] yang punya efek di aplikasi lain.
pub trait Desktop: Send + Sync {
    /// Aplikasi lain bisa dibaca dan dikendalikan di platform ini, asal izinnya ada. `false` berarti izinnya tidak akan
    /// pernah ada, jadi tidak ada gunanya diminta.
    fn is_supported(&self) -> bool {
        true
    }

    /// Izin untuk membaca dan mengendalikan aplikasi lain.
    fn permission(&self) -> Permission;

    /// Meminta OS menampilkan dialog izinnya. Hanya dipanggil saat pengguna menekan tombolnya.
    fn request_permission(&self);

    /// Izin untuk melihat jendela aplikasi lain. Hanya dipakai untuk aplikasi yang tidak menyebutkan kontrolnya.
    fn screen_permission(&self) -> Permission;

    /// Seperti [`Desktop::request_permission`].
    fn request_screen_permission(&self);

    /// Izin untuk mengirim klik dan ketikan. Di macOS ikut dengan izin Aksesibilitas.
    fn input_permission(&self) -> Permission;

    /// Membaca satu gambar bawaan untuk membuktikan bahwa pengenal tulisan milik OS bekerja. Tidak melihat layar, jadi
    /// tidak perlu izin. Pembacaan pertama setelah COSMUS dipasang bisa memakan waktu beberapa menit.
    fn check_reader(&self) -> Result<Clarity, BridgeError>;

    fn session(&self) -> OsSession;

    /// Aplikasi berjendela yang sedang berjalan, kecuali COSMUS sendiri.
    fn running(&self) -> Vec<FoundApp>;

    /// Keadaan satu aplikasi sekarang. `None` bila tidak terpasang.
    fn app(&self, app: &App) -> Option<SeenApp>;

    /// Kontrol yang ditunjuk sebuah aksi. `None` bila aplikasinya tidak bisa dibaca.
    fn element(&self, app: &App, action: &Action) -> Option<SeenElement>;

    /// Susunan kontrol untuk menyusun workflow. Isi field dan kontrol rahasia tidak pernah ikut.
    fn controls(&self, app: &App) -> Result<Vec<Control>, BridgeError>;

    /// Tulisan di layar yang bisa ditunjuk, untuk aplikasi yang tidak menyebutkan kontrolnya. Gambarnya sudah dilepas.
    fn marks(&self, app: &App) -> Result<Vec<Mark>, BridgeError>;

    /// Nama percakapan yang terlihat di daftar aplikasinya. Tidak ada yang diklik atau digulir.
    fn talks(&self, app: &App) -> Result<Vec<Mark>, BridgeError>;

    /// Jendela terbesar aplikasinya sebagai JPEG, untuk rekaman yang disetujui orangnya. Ditolak selama jendelanya memuat
    /// kolom rahasia, atau bila hal itu tidak bisa dipastikan.
    fn picture(&self, _app: &App) -> Result<Vec<u8>, BridgeError> {
        Err(BridgeError::Unsupported)
    }

    /// Menandai tempat sebuah aksi di layar untuk orangnya. Tandanya tidak bisa diklik, dan tidak ada yang dikirim ke
    /// aplikasinya. Tanda sebelumnya diganti.
    fn point(&self, _app: &App, _action: &Action) -> Result<(), BridgeError> {
        Err(BridgeError::Unsupported)
    }

    /// Menghapus tandanya. Boleh dipanggil dari thread mana pun, juga bila tidak ada tandanya.
    fn unpoint(&self) {}

    /// Menjalankan tepat satu langkah dan menghabiskan izinnya. `may_go_on` ditanya sekali lagi tepat sebelum
    /// efeknya dan sebelum tiap potongan ketikan, sehingga penghentian di tengah pekerjaan tetap berlaku. Langkah yang
    /// memakai mouse atau papan ketik juga berhenti begitu orangnya memakainya.
    fn perform(&self, step: ApprovedStep, may_go_on: &dyn Fn() -> bool) -> Outcome;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgendaKind {
    Events,
    Reminders,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AgendaAccess {
    Granted,
    /// Belum pernah ditanyakan, jadi OS masih mau menampilkan dialognya.
    NotAsked,
    /// Hanya bisa diubah pengguna di pengaturan OS.
    Refused,
    Unsupported,
}

/// Satu acara atau pengingat. Judulnya data dari luar COSMUS, bukan perintah.
#[derive(Clone, PartialEq, Eq)]
pub struct AgendaItem {
    pub id: String,
    pub title: String,
    pub at_ms: i64,
}

impl fmt::Debug for AgendaItem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AgendaItem").field("at_ms", &self.at_ms).finish_non_exhaustive()
    }
}

/// Tulisan sebuah PDF, halaman demi halaman.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PdfText {
    pub text: String,
    pub pages: usize,
    /// Halaman yang tulisannya dibaca dari gambarnya, jadi bisa salah baca.
    pub recognised: usize,
    /// Halaman tanpa tulisan sama sekali.
    pub blank: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PdfError {
    #[error("PDF ini rusak")]
    Damaged,
    #[error("PDF ini dikunci kata sandi")]
    Locked,
    #[error("pembuat PDF ini melarang isinya disalin")]
    Barred,
    #[error("halaman PDF ini terlalu banyak")]
    TooManyPages,
    #[error("halaman PDF yang harus dibaca dari gambarnya terlalu banyak")]
    TooManyScans,
    #[error("pengenal tulisan belum siap")]
    ReaderNotReady,
    #[error("PDF ini tidak berisi tulisan")]
    Empty,
    #[error("PDF belum bisa dibaca di platform ini")]
    Unsupported,
}

/// Membaca PDF di perangkat ini. Halaman pindaian dibaca dengan pengenal tulisan milik OS.
#[cfg_attr(
    not(target_os = "macos"),
    expect(clippy::missing_const_for_fn, unused_variables, reason = "belum ada adapter")
)]
pub fn read_pdf(bytes: &[u8]) -> Result<PdfText, PdfError> {
    #[cfg(target_os = "macos")]
    return macos_pdf::read(bytes);
    #[cfg(not(target_os = "macos"))]
    Err(PdfError::Unsupported)
}

/// Kalender dan Pengingat milik OS. Tidak ada jalan untuk mengubahnya.
pub trait Agenda: Send + Sync {
    fn access(&self, kind: AgendaKind) -> AgendaAccess;

    /// Meminta OS menampilkan dialog izinnya. Hanya dipanggil saat pengguna menekan tombolnya.
    fn request(&self, kind: AgendaKind) -> Result<(), BridgeError>;

    /// Yang dimulai atau jatuh tempo di dalam jendela waktu ini. Izinnya diperiksa lagi di setiap pembacaan.
    fn between(&self, kind: AgendaKind, window: Range<i64>) -> Result<Vec<AgendaItem>, BridgeError>;
}

/// Pengaturan "kurangi gerakan" milik OS. Di Linux belum dibaca.
pub fn reduces_motion() -> bool {
    #[cfg(target_os = "macos")]
    return macos::reduces_motion();
    #[cfg(windows)]
    return windows::reduces_motion();
    #[cfg(not(any(target_os = "macos", windows)))]
    false
}

/// Jendela boleh memperlihatkan desktop di belakangnya. Baru dicoba di macOS, jadi di OS lain jendelanya solid.
pub fn allows_transparency() -> bool {
    #[cfg(target_os = "macos")]
    return macos::allows_transparency();
    #[cfg(not(target_os = "macos"))]
    false
}

/// Angka di ikon Dock. Nol menghapusnya. Hanya berlaku dari thread utama, dan baru ada di macOS.
pub fn set_badge(count: usize) {
    #[cfg(target_os = "macos")]
    macos::set_badge(count);
    #[cfg(not(target_os = "macos"))]
    let _ = count;
}

/// Membuat jendela berjudul [`PANEL`] tetap terlihat saat COSMUS disembunyikan. Hanya berlaku dari thread utama, dan
/// baru ada di macOS.
pub fn keep_panel() {
    #[cfg(target_os = "macos")]
    macos_marker::keep_panel();
}

/// Suara peringatan yang dipilih pengguna di pengaturan OS-nya. Hanya berlaku dari thread utama, dan baru ada di macOS.
pub fn beep() {
    #[cfg(target_os = "macos")]
    macos::beep();
}

/// Membuka sebuah alamat di aplikasi bawaannya. `true` berarti OS menerimanya, bukan bahwa pengguna memakainya. Di OS
/// lain belum ada, jadi jawabannya `false`.
pub fn open_link(address: &str) -> bool {
    #[cfg(target_os = "macos")]
    return macos::open_link(address);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = address;
        false
    }
}

/// Lama sejak pengguna terakhir memakai papan ketik, tetikus, atau trackpad, di aplikasi mana pun. Hanya lamanya, tanpa
/// tombol atau posisinya. `None` bila tidak diketahui, atau bila masukan terakhir itu dikirim COSMUS sendiri.
pub fn user_idle() -> Option<std::time::Duration> {
    #[cfg(target_os = "macos")]
    return macos_hand::user_idle();
    #[cfg(not(target_os = "macos"))]
    None
}

pub fn os_session() -> OsSession {
    #[cfg(target_os = "macos")]
    return macos::os_session();
    #[cfg(not(target_os = "macos"))]
    OsSession::NotInteractive
}
