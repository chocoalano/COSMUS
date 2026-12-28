//! Kalimat yang dibaca pengguna. Semuanya fungsi murni, sehingga setiap keadaan bisa diuji tanpa jendela.

use std::time::Duration;

use chrono::{DateTime, Datelike, Local, Timelike};
use cosmus_app_core::{
    Action, Activity as Entry, ActivityKind, AddressError, AgendaAccess, Agent, AgentDoor, AppError,
    Assignment, Barred, BaseUrl, BlockReason, BotError, BotLink, Call, Check, Checked, ConnectionState,
    Connector, Control, ControlKind, ControlRun, CrewError, Delivery, Discarded, EgressRefusal, Event, Fire,
    FireOutcome, Fit, Fitness, Flow, Guest, Halt, Hearing, ImportError, ImportNotes, Installed, LeftOut,
    Level, LocalModel, LockReason, LoginError, Made, MissionRun, ModelProfile, Moving, Outcome, Pane,
    PickedFile, PinError, Planned, RUNTIME_BUILD, Reach, Reader, Readiness, Reason, Refusal, RejectedGoal,
    RejectedMission, RejectedPlan, RejectedVigil, Repeat, Report, RuleError, RuleFilter, RuleMatch, Run,
    SIMULATION, Scene, Schedule, ScheduleState, ServiceError, SessionError, SessionState, SettingsError,
    Shortcut, Side, Signer, Skill, SourceKey, SourceState, Status, StepDenied, StoreError, Stroke, Stuck,
    SuggestError, Task, Team, Timing, TransferSource, TransferState, Until, UpdateError, ValueKind, VigilRun,
    Waiting, Way, WorkflowError,
    automation::{ActionKey, Author, ControlStatus, FlowStatus, Origin, Risk, StepStatus, VigilStatus},
    connector::{CallStatus, SignIn, ToolUse},
    notices::{Category, EFFECTS_PER_DAY, Hours, MatchEnd, NoticeState, Priority, RECEIVED_PER_DAY},
    os_version,
    rules::{self, Provider, Region, Route, RunStatus, TaskStatus, Template, UsageState},
    spelled,
};
use cosmus_office_sim::{Activity, Room};
use cosmus_presence::PresenceError;
use gpui::Rgba;

use crate::theme;

const HOUR_MS: i64 = 3_600_000;
const DAY_MS: i64 = 24 * HOUR_MS;

/// Warna hanya pelengkap. Artinya selalu ada di teks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Good,
    Info,
    Attention,
    Danger,
}

impl Tone {
    pub fn color(self) -> Rgba {
        let palette = theme::now();
        match self {
            Self::Good => palette.success,
            Self::Info => palette.muted_foreground,
            Self::Attention => palette.warning,
            Self::Danger => palette.destructive,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notice {
    pub tone: Tone,
    pub text: String,
}

impl Notice {
    pub fn new(tone: Tone, text: impl Into<String>) -> Self {
        Self { tone, text: text.into() }
    }
}

pub fn crashed() -> Notice {
    Notice::new(Tone::Danger, "Terjadi kesalahan di dalam aplikasi. Tutup dan buka lagi COSMUS.")
}

/// Keadaan mikrofon dan pengenalnya, di Pengaturan.
pub fn hearing(hearing: Hearing) -> Notice {
    match hearing {
        Hearing::Ready => {
            Notice::new(Tone::Good, "Siap. Tombol Bicara ada di bawah kolom instruksi, catatan, dan tujuan.")
        }
        Hearing::Unprepared => Notice::new(
            Tone::Info,
            "Belum disiapkan. COSMUS meminta izin Mikrofon, lalu macOS mengambil paket bahasa Indonesia dari Apple \
             satu kali. Butuh internet dan beberapa menit.",
        ),
        Hearing::Denied => Notice::new(
            Tone::Attention,
            "Mikrofon ditolak untuk COSMUS. Nyalakan di Pengaturan Sistem, bagian Privasi & Keamanan, Mikrofon, lalu \
             tekan Periksa lagi.",
        ),
        Hearing::Unsupported => Notice::new(
            Tone::Info,
            "Mengisi kolom dengan bicara memerlukan macOS 26 atau lebih baru. Hasil tugas tetap bisa dibacakan.",
        ),
    }
}

pub fn fitness(fitness: Fitness) -> &'static str {
    match fitness {
        Fitness::Ready => "Siap",
        Fitness::NeedsWork => "Perlu tindakan",
        Fitness::Unused => "Tidak dipakai",
    }
}

/// Satu baris pemeriksaan kesiapan: nama bagiannya, dan satu atau dua kalimat. Tanpa nama, alamat, atau ID.
pub fn checked(checked: Checked) -> (&'static str, String) {
    let access = |is_granted: bool, is_used: bool, name: &str| {
        if is_granted {
            "Sudah diberikan.".to_owned()
        } else if is_used {
            format!("Berikan di Pengaturan Sistem, bagian Privasi & Keamanan, lalu {name}.")
        } else {
            "Belum diberikan, dan belum ada aplikasi yang memerlukannya.".to_owned()
        }
    };
    let (name, sentence): (_, &str) = match checked {
        Checked::Data { is_intact: true } => ("Data ruang kerja", "Terbaca, dan riwayat keamanannya utuh."),
        Checked::Data { is_intact: false } => (
            "Data ruang kerja",
            "Riwayat keamanannya tidak utuh. Seseorang mungkin mengubah file datanya di luar COSMUS.",
        ),
        Checked::Disk { free } => {
            let sentence = match (free, checked.fitness()) {
                (None, _) => "Ruang kosongnya tidak bisa dibaca.".to_owned(),
                (Some(free), Fitness::Ready) => format!("Tersisa {}.", storage(free)),
                (Some(free), _) => format!(
                    "Tinggal {}. Kosongkan sampai lebih dari 2 GB, supaya cadangan dan unduhan tidak gagal.",
                    storage(free)
                ),
            };
            return ("Ruang disk", sentence);
        }
        Checked::Controls { is_granted, is_used } => {
            return ("Izin Aksesibilitas", access(is_granted, is_used, "Aksesibilitas"));
        }
        Checked::Input { is_granted, is_used } => {
            return ("Izin mengklik dan mengetik", access(is_granted, is_used, "Aksesibilitas"));
        }
        Checked::Screen { is_granted, is_used } => {
            return ("Izin Perekaman Layar", access(is_granted, is_used, "Perekaman Layar"));
        }
        Checked::Reader(reader) => (
            "Pembaca layar",
            match reader {
                Reader::Works => "Lolos pemeriksaan.",
                Reader::ReadsOnly => {
                    "Hanya pembaca cadangan yang bekerja. Kosongkan ruang disk, lalu buka ulang COSMUS."
                }
                Reader::Broken => "Tidak lolos pemeriksaan. Kosongkan ruang disk, lalu buka ulang COSMUS.",
                Reader::Checking => "Sedang diperiksa. Yang pertama bisa memakan waktu beberapa menit.",
                Reader::Unchecked => "Belum diperiksa. Pemeriksaannya menunggu izin Perekaman Layar.",
            },
        ),
        Checked::Model(model) => (
            "AI di perangkat ini",
            match model {
                LocalModel::Ready => "Model dan runtime-nya terpasang.",
                LocalModel::Broken => {
                    "Modelnya tercatat, tetapi belum bisa dipakai. Buka halaman Model, lalu periksa atau pasang lagi."
                }
                LocalModel::NotInstalled => "Belum ada model yang dipasang.",
                LocalModel::Unsupported => "Belum didukung di perangkat ini.",
            },
        ),
        Checked::Hearing(hearing) => (
            "Perintah suara",
            match hearing {
                Hearing::Ready => "Mikrofon dan paket bahasanya siap.",
                Hearing::Unprepared => {
                    "Belum disiapkan. Tekan Siapkan di bagian Suara bila ingin memakainya."
                }
                Hearing::Denied => {
                    "Mikrofon ditolak. Nyalakan di Pengaturan Sistem, bagian Privasi & Keamanan, lalu Mikrofon."
                }
                Hearing::Unsupported => "Memerlukan macOS 26 atau lebih baru.",
            },
        ),
        Checked::ReadingAloud(true) => ("Membacakan hasil", "Suara bahasa Indonesia tersedia."),
        Checked::ReadingAloud(false) => {
            ("Membacakan hasil", "Belum ada suara bahasa Indonesia di perangkat ini.")
        }
        Checked::Agents(door) => (
            "Agen coding",
            match door {
                AgentDoor::Ready => "Program penghubungnya ada.",
                AgentDoor::Unused => "Belum ada yang dihubungkan.",
                AgentDoor::NoProgram => {
                    "Program penghubungnya tidak ditemukan. Pindahkan COSMUS ke folder Aplikasi, lalu buka dari sana."
                }
                AgentDoor::Stuck => "Pintunya tidak bisa dibuka. Tutup COSMUS yang lain, lalu buka lagi.",
            },
        ),
    };
    (name, sentence.to_owned())
}

/// Laporan kesiapan untuk disalin.
pub fn check_report(version: &str, checks: &[Checked]) -> String {
    let system = if cfg!(target_os = "macos") { "macOS" } else { std::env::consts::OS };
    let mut report = format!("Kesiapan COSMUS {version} di {system} {}\n", os_version());
    for one in checks {
        let (name, sentence) = checked(*one);
        report.push_str(&format!("\n{name}: {}. {sentence}", fitness(one.fitness())));
    }
    report
}

/// Mengapa diktenya berakhir sendiri. Kosong bila orangnya yang mengakhiri.
pub const fn halt(halt: Halt) -> Option<&'static str> {
    match halt {
        Halt::Stopped | Halt::Locked => None,
        Halt::Silent => Some("Berhenti mendengarkan karena tidak ada kata baru."),
        Halt::TooLong => Some("Berhenti sesudah dua menit. Tekan Bicara untuk melanjutkan."),
        Halt::Broken => Some("Mikrofonnya terputus. Yang sudah tertulis tetap ada."),
    }
}

pub fn session(status: &Status) -> Notice {
    let left = status.grace_left_ms.map(grace_left).unwrap_or_default();
    match status.state {
        _ if status.needs_sign_in => Notice::new(Tone::Attention, "Perlu masuk ulang"),
        SessionState::Online => Notice::new(Tone::Good, "Terverifikasi"),
        SessionState::OfflineGrace => Notice::new(Tone::Info, format!("Offline · sisa {left}")),
        SessionState::Expired => Notice::new(Tone::Attention, "Perlu masuk ulang"),
        SessionState::Revoked => Notice::new(Tone::Danger, "Akses dicabut"),
        SessionState::SignedOut => Notice::new(Tone::Info, "Belum masuk"),
    }
}

/// Penjelasan di rincian akun.
pub fn session_detail(status: &Status) -> String {
    let left = status.grace_left_ms.map(grace_left).unwrap_or_default();
    if status.needs_sign_in {
        format!(
            "Sambungan ke SSO-AUTH terputus di tengah jalan. Masuk ulang sebelum masa offline habis, sisa {left}."
        )
    } else if status.state == SessionState::Online {
        "SSO-AUTH membenarkan akun ini kurang dari 90 detik lalu.".into()
    } else {
        format!("SSO-AUTH belum bisa dihubungi. Pekerjaan lokal tetap terbuka, sisa {left}.")
    }
}

pub fn grace_left(ms: i64) -> String {
    match ms {
        DAY_MS.. => format!("{} hari", ms / DAY_MS),
        HOUR_MS.. => format!("{} jam", ms / HOUR_MS),
        _ => "kurang dari 1 jam".into(),
    }
}

/// Mengapa layar masuk muncul. `None` bila perangkat ini belum pernah dipakai masuk.
pub fn closed(status: &Status) -> Option<Notice> {
    let (tone, text) = match (status.state, status.reason.as_deref()) {
        (_, Some("user")) => {
            (Tone::Info, "Anda sudah keluar. Ruang kerja tetap tersimpan terenkripsi di perangkat ini.")
        }
        (_, Some("grace_ended")) => (
            Tone::Attention,
            "Sudah 7 hari tanpa verifikasi ke SSO-AUTH. Masuk ulang untuk melanjutkan. Data Anda tetap tersimpan.",
        ),
        (_, Some("clock_rollback")) => (
            Tone::Attention,
            "Jam perangkat mundur. Perbaiki jamnya, lalu masuk ulang. Data Anda tetap tersimpan.",
        ),
        (_, Some("grant_refused")) => (
            Tone::Danger,
            "SSO-AUTH mengakhiri sesi ini. Penyebabnya bisa keluar dari aplikasi lain, password yang diganti, atau \
             akun yang ditangguhkan. Data Anda tetap tersimpan.",
        ),
        (_, Some("client_disabled")) => (
            Tone::Danger,
            "Pengelola SSO-AUTH menonaktifkan COSMUS. Hubungi admin. Data Anda tetap tersimpan.",
        ),
        (_, Some("no_access")) => (
            Tone::Danger,
            "Tidak ada lagi organisasi yang memberi akun ini akses ke COSMUS. Hubungi admin organisasi Anda. Data \
             Anda tetap tersimpan.",
        ),
        (_, Some("account_mismatch")) => {
            (Tone::Danger, "SSO-AUTH menjawab untuk akun lain, jadi sesi ini ditutup. Masuk ulang.")
        }
        (SessionState::Expired, _) => (Tone::Attention, "Sesi berakhir. Masuk ulang untuk melanjutkan."),
        (SessionState::Revoked, _) => {
            (Tone::Danger, "Akses dicabut SSO-AUTH. Hubungi admin organisasi Anda.")
        }
        _ => return None,
    };
    Some(Notice::new(tone, text))
}

pub const NOTICE_PERMISSION: &str = if cfg!(target_os = "macos") {
    "macOS menanyakan izinnya saat pemberitahuan pertama. Hanya COSMUS.app yang bisa menampilkannya. Bila tidak muncul, \
     periksa Pengaturan Sistem, bagian Pemberitahuan."
} else {
    "Bila tidak muncul, periksa pengaturan pemberitahuan di perangkat ini."
};

/// Jumlah yang menunggu, untuk layar terkunci. `None` bila tidak ada.
pub fn waiting(waiting: Waiting) -> Option<String> {
    let Waiting { decisions, results } = waiting;
    let decisions = (decisions > 0).then(|| format!("{decisions} menunggu keputusan"));
    let results = (results > 0).then(|| format!("{results} hasil siap ditinjau"));
    let parts: Vec<_> = decisions.into_iter().chain(results).collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

pub fn lock(reason: LockReason, after_minutes: u8) -> String {
    match reason {
        LockReason::Started => "COSMUS selalu terkunci saat baru dibuka.".into(),
        LockReason::SilentSignIn => {
            "Browser masih masuk ke SSO-AUTH dari sebelumnya. Buktikan bahwa ini Anda untuk \
                                     membuka data di perangkat ini."
                .into()
        }
        LockReason::Idle => format!("Perangkat ini tidak dipakai selama {after_minutes} menit."),
        LockReason::OsLocked => "Terkunci bersama layar perangkat.".into(),
        LockReason::Slept => "Terkunci karena perangkat sempat tidur.".into(),
        LockReason::Manual => "Anda mengunci COSMUS.".into(),
    }
}

pub const ELEVATED: &str = "COSMUS tidak berjalan sebagai root atau Administrator, karena kesalahan kecil pun akan \
                            berdampak ke seluruh perangkat. Tutup, lalu buka lagi dengan akun biasa.";

pub fn sync_warning(service: &str) -> Notice {
    let text = format!(
        "Folder data COSMUS ikut disalin ke {service}. Isinya terenkripsi, tetapi salinannya keluar dari perangkat ini \
         dan database bisa rusak. Pindahkan folder itu ke lokasi yang tidak disinkronkan."
    );
    Notice::new(Tone::Attention, text)
}

// Kantor

/// Nama agen, perannya, dan apakah ia sedang nonaktif.
pub fn agent(agent: &Agent) -> String {
    let paused = if agent.is_active { "" } else { " · nonaktif" };
    format!("{} · {}{paused}", agent.name, agent.role_name)
}

/// Kegiatan di denah. Hanya gerak menurut aturan, bukan pekerjaan.
pub fn activity(activity: Activity, room: &Room) -> String {
    if let Activity::To(_) = activity {
        return format!("Ke {}", room.name);
    }
    match room.id.as_str() {
        "planner" => "Menata papan".into(),
        "coder" => "Siaga di meja".into(),
        "qa" => "Menata checklist".into(),
        "meeting" => "Rapat tim".into(),
        "coffee" => "Istirahat kopi".into(),
        "hall" => "Keliling kantor".into(),
        _ => format!("Di {}", room.name),
    }
}

/// Sisa waktu login, misalnya `4:05`.
pub fn clock(left: Duration) -> String {
    let seconds = left.as_secs();
    format!("{}:{:02}", seconds / 60, seconds % 60)
}

pub fn app_error(error: &AppError) -> Notice {
    let text = match error {
        AppError::Session(SessionError::Login(error)) => return login_error(*error),
        AppError::Session(SessionError::Refused(refusal)) => refusal_text(*refusal),
        AppError::Session(SessionError::VaultUnavailable) => VAULT,
        AppError::Session(SessionError::ProofRefused) => {
            "Verifikasi tidak berlaku untuk tindakan ini. Ulangi."
        }
        // Gerbang yang menolak bukan kerusakan. Pengguna bisa menindaklanjutinya.
        AppError::Store(StoreError::Denied(denied)) => {
            return Notice::new(Tone::Attention, self::denied(*denied));
        }
        AppError::Store(StoreError::Barred(why)) => {
            return Notice::new(Tone::Attention, self::barred(*why));
        }
        AppError::Connector(error) => return Notice::new(Tone::Attention, service_error(*error)),
        AppError::Mission(error) => return Notice::new(Tone::Attention, mission_error(*error)),
        AppError::NoVoice => {
            let text = "Suara belum bisa dipakai di perangkat ini. Lihat bagian Suara di Pengaturan.";
            return Notice::new(Tone::Attention, text);
        }
        AppError::Update(error) => return Notice::new(Tone::Attention, update_error(*error)),
        AppError::Import(error) => return Notice::new(Tone::Attention, import_error(*error)),
        AppError::Flow(error) => return Notice::new(Tone::Attention, workflow_error(*error)),
        AppError::Suggestion(error) => return Notice::new(Tone::Attention, suggestion_error(*error)),
        AppError::Goal(error) => return Notice::new(Tone::Attention, goal_error(*error)),
        AppError::Vigil(error) => return Notice::new(Tone::Attention, vigil_error(*error)),
        AppError::NothingToPoint => {
            let text = "Tidak ada kontrol atau tulisan yang bisa ditunjuk dengan pasti. Buka jendela yang ingin \
                        dipakai, lalu coba lagi.";
            return Notice::new(Tone::Attention, text);
        }
        AppError::NoTalks => {
            let text = "Daftar percakapannya tidak terbaca. Tampilkan daftar percakapan di jendela aplikasinya, lalu \
                        coba lagi.";
            return Notice::new(Tone::Attention, text);
        }
        AppError::WhichChat => {
            let text = "Belum jelas percakapan mana yang harus dibalas. Tulis namanya di tugas, seperti di daftar \
                        percakapan aplikasinya.";
            return Notice::new(Tone::Attention, text);
        }
        AppError::ManyChats => {
            let text = "Lebih dari satu percakapan cocok dengan nama itu. Tulis nama lengkapnya di tugas.";
            return Notice::new(Tone::Attention, text);
        }
        AppError::SourcePermission => {
            let text = "Izin untuk sumber ini belum diberikan di perangkat ini. Minta izinnya di Kotak masuk, bagian Sumber.";
            return Notice::new(Tone::Attention, text);
        }
        AppError::Session(SessionError::Store(error)) | AppError::Store(error) => store_error(error),
        AppError::Forbidden => "Peran Anda di ruang kerja ini tidak mengizinkan tindakan itu.",
        AppError::Held => {
            "Bagian ini ditahan selama uji coba, karena belum terbukti aman terhadap layanan atau aplikasi yang asli."
        }
        AppError::NoModel if cfg!(feature = "pilot") => {
            "Belum ada model AI di perangkat ini. Pasang salah satunya di Model AI. Checklist tetap bisa dijalankan."
        }
        AppError::NoModel => {
            "Belum ada model AI di perangkat ini. Pemilik atau admin bisa memasangnya di Model AI, atau menghubungkan \
             model cloud di Pengaturan. Checklist tetap bisa dijalankan."
        }
        AppError::InvalidKey => {
            "Kunci API harus 8 sampai 512 karakter tanpa spasi. Salin lagi dari provider."
        }
        AppError::InvalidAddress(error) => return Notice::new(Tone::Danger, address_error(*error)),
        AppError::KeyMissing => run_error("CREDENTIAL_MISSING", Route::Cloud),
        AppError::InputTooLong => run_error("INPUT_TOO_LONG", Route::Cloud),
        AppError::Cloud(error) => run_error(error.code(), Route::Cloud),
        AppError::Local(error) => run_error(error.code(), Route::Gguf),
        AppError::Model(error) => transfer_error(error.code()),
        AppError::Bot(error) => bot_error(*error),
    };
    Notice::new(Tone::Danger, text)
}

#[cfg(target_os = "macos")]
const VAULT: &str =
    "Keychain tidak bisa dibuka. Izinkan COSMUS memakai Keychain, lalu buka lagi aplikasinya.";
#[cfg(not(target_os = "macos"))]
const VAULT: &str =
    "Penyimpanan kunci perangkat terkunci atau tidak tersedia. Buka kuncinya, lalu buka lagi COSMUS.";

fn login_error(error: LoginError) -> Notice {
    let (tone, text) = match error {
        LoginError::CallbackPortBusy => (
            Tone::Attention,
            "Port 17811, 23811, dan 29811 sedang dipakai program lain. Tutup salah satunya, lalu coba lagi.",
        ),
        LoginError::TimedOut => (Tone::Attention, "Waktu login 5 menit habis. Coba lagi."),
        LoginError::TooManyCallbacks => {
            (Tone::Danger, "Terlalu banyak permintaan masuk ke alamat login. Percobaan ini dibatalkan.")
        }
        LoginError::NoAccess => (
            Tone::Attention,
            "Akun ini belum diberi akses ke COSMUS. Minta admin organisasi mengaktifkan COSMUS dan memberi Anda \
             izin, lalu masuk lagi.",
        ),
        LoginError::Refused | LoginError::CodeRefused => {
            (Tone::Attention, "SSO-AUTH menolak login ini. Mulai lagi dari awal.")
        }
        LoginError::ClientDisabled => {
            (Tone::Danger, "Pengelola SSO-AUTH menonaktifkan COSMUS. Hubungi admin.")
        }
        LoginError::ClientMisconfigured => {
            (Tone::Danger, "COSMUS belum dihubungkan ke katalog aplikasi SSO-AUTH. Hubungi admin.")
        }
        LoginError::AccountMismatch => (
            Tone::Danger,
            "Akun yang masuk di browser berbeda dengan akun di COSMUS. Ulangi dengan akun yang sama.",
        ),
        LoginError::NotReauthenticated => {
            (Tone::Danger, "SSO-AUTH tidak meminta Anda membuktikan diri lagi. Ulangi dari awal.")
        }
        LoginError::TokenRejected | LoginError::UnexpectedAnswer => {
            (Tone::Danger, "Jawaban server tidak lolos pemeriksaan keamanan. Login dibatalkan.")
        }
        LoginError::Offline => {
            (Tone::Info, "COSMUS sedang dipaksa offline, jadi login tidak bisa dilakukan.")
        }
        LoginError::Unreachable => {
            (Tone::Attention, "SSO-AUTH tidak bisa dihubungi. Periksa koneksi, lalu coba lagi.")
        }
        LoginError::Uncertain => {
            (Tone::Attention, "Koneksi putus sebelum login selesai. Mulai lagi dari awal.")
        }
        LoginError::NoRandomness => {
            (Tone::Danger, "Sumber acak perangkat gagal. Login tidak aman dilanjutkan.")
        }
    };
    Notice::new(tone, text)
}

/// Kalimat untuk build SSO, atau untuk profil uji coba yang tidak punya akun.
pub(crate) const fn either(sso: &'static str, pilot: &'static str) -> &'static str {
    if cfg!(feature = "pilot") { pilot } else { sso }
}

fn refusal_text(refusal: Refusal) -> &'static str {
    match refusal {
        Refusal::SignedOut => either("Anda belum masuk.", "Uji coba belum aktif."),
        Refusal::Expired => either("Masa offline habis. Masuk ulang.", "Masa uji coba sudah berakhir."),
        Refusal::Revoked => either("SSO-AUTH mencabut sesi ini.", "Akses uji coba sudah ditutup."),
        Refusal::ClockRollback => either(
            "Jam perangkat mundur. Perbaiki jamnya, lalu masuk ulang.",
            "Jam perangkat mundur. Betulkan tanggal dan jamnya, lalu coba lagi.",
        ),
        Refusal::Locked => "COSMUS terkunci. Buka kuncinya dulu.",
        Refusal::NotFresh => either(
            "Tindakan ini memerlukan koneksi ke SSO-AUTH.",
            "Lisensi uji coba belum bisa diperiksa. Coba lagi sebentar.",
        ),
        Refusal::Unreadable => "Keadaan sesi tidak bisa dibaca dari penyimpanan.",
    }
}

pub const NAME_MISMATCH: &str = "Nama yang diketik tidak sama, jadi tidak ada yang dihapus.";

pub fn store_error(error: &StoreError) -> &'static str {
    match error {
        StoreError::VaultUnavailable => VAULT,
        StoreError::KeyLost => {
            "Data ditemukan, tetapi kuncinya tidak ada di perangkat ini. Data tidak bisa dibuka tanpa kunci itu."
        }
        StoreError::WrongKey => "Kunci di perangkat ini tidak cocok dengan datanya.",
        StoreError::NotEncrypted => "Berkas data tidak terenkripsi, jadi COSMUS menolak membukanya.",
        StoreError::EngineUnsafe => {
            "Mesin penyimpanan berjalan tanpa enkripsi, jadi COSMUS menolak membukanya."
        }
        StoreError::SchemaTooNew => "Data ini dibuat oleh COSMUS yang lebih baru. Perbarui aplikasinya.",
        StoreError::BindingMismatch => "Isi ruang kerja ini milik organisasi lain, jadi tidak dibuka.",
        StoreError::TenantAccessLost => {
            "Organisasi ini tidak lagi memberi Anda akses. Datanya tetap tersimpan."
        }
        StoreError::RequestConflict => "Permintaan ini sudah dipakai untuk isi yang berbeda. Ulangi.",
        StoreError::InvalidTitle => {
            "Nama atau judul harus diisi, paling panjang 160 karakter, tanpa karakter tersembunyi."
        }
        StoreError::NameMismatch => NAME_MISMATCH,
        StoreError::NeverDue => "Waktu yang dipilih sudah lewat. Pilih waktu yang akan datang.",
        StoreError::StillNeeded => {
            "Tugas lain mulai menunggu tugas ini. Baca lagi akibatnya sebelum melanjutkan."
        }
        StoreError::InvalidWorkspaceId => "Ruang kerja tidak ditemukan.",
        StoreError::Missing => "Yang Anda pilih sudah tidak ada di ruang kerja ini.",
        StoreError::InvalidSetting => "Waktunya harus 1 sampai 60 menit.",
        StoreError::VersionConflict => "Data ini baru saja berubah. Ulangi.",
        StoreError::ArtifactDamaged => {
            "Berkas ini rusak atau bukan milik ruang kerja ini, jadi tidak dibuka."
        }
        StoreError::TextGone => {
            "Teks dari aplikasi lain untuk tugas ini sudah dihapus karena masa simpannya tujuh hari. Buat tugas baru."
        }
        StoreError::SessionClosed => {
            either("Sesi sudah berakhir. Masuk ulang.", "Sesi uji coba sudah berakhir.")
        }
        StoreError::InvalidState => "Keadaannya sudah berubah, jadi tindakan ini tidak berlaku lagi.",
        StoreError::PrerequisitesOpen => "Tugas ini menunggu tugas lain disetujui.",
        StoreError::DependencyLoop => "Prasyarat itu akan membuat tugas ini menunggu dirinya sendiri.",
        StoreError::InvalidText => {
            "Teks ini tidak bisa dipakai. Isinya tidak boleh kosong, terlalu panjang, atau memuat karakter tersembunyi."
        }
        StoreError::InvalidExcerpt => {
            "Cuplikan tidak bisa dipakai. Pilih sampai 8 cuplikan, masing-masing paling panjang 8.000 karakter."
        }
        StoreError::WeakPassphrase => WEAK_PASSPHRASE,
        StoreError::AuditBroken => "Riwayat keamanan ruang kerja ini tidak utuh, jadi tindakan ini ditolak.",
        StoreError::BackupRefused => "Frasa sandinya salah, atau file ini rusak.",
        StoreError::BackupNotYours => either(
            "Cadangan ini milik akun lain. Masuk dengan akun yang membuatnya, lalu ulangi.",
            "Cadangan ini dibuat peserta lain, jadi tidak bisa dibuka di sini.",
        ),
        StoreError::BackupTooLarge => "File cadangan ini terlalu besar untuk dibaca dengan aman.",
        StoreError::AlreadyExists => "Ruang kerja dari cadangan ini masih ada dan bisa dibuka.",
        StoreError::InvalidConnection => {
            "ID model itu tidak bisa dipakai. Salin persis dari dokumentasi provider, tanpa spasi."
        }
        StoreError::AlreadyConnected => {
            "Model atau bot itu sudah terhubung. Untuk menggantinya, putuskan dulu koneksinya."
        }
        StoreError::BotTaken => {
            "Bot ini sudah terhubung dengan ruang kerja lain di perangkat ini. Putuskan di sana, atau pakai bot lain."
        }
        StoreError::QueueFull => {
            "Masih banyak yang menunggu di Telegram. Selesaikan dulu sebagian, lalu ulangi."
        }
        StoreError::Egress(refusal) => egress_refusal(*refusal),
        StoreError::Denied(denied) => self::denied(*denied),
        StoreError::Barred(why) => barred(*why),
        StoreError::Plan(error) => plan_error(*error),
        StoreError::Rule(error) => rule_error(*error),
        StoreError::Crew(error) => crew_error(*error),
        StoreError::RolledBack => {
            "Data di perangkat ini lebih lama dari yang terakhir dipakai di sini, jadi tidak langsung dibuka. Ini \
             terjadi bila foldernya diganti dengan salinan lama."
        }
        StoreError::Busy => "Penyimpanan sedang dipakai bagian lain. Tunggu sebentar, lalu coba lagi.",
        StoreError::DamagedRow => {
            "Berkas datanya rusak dan tidak bisa dibaca. Pulihkan dari salinan atau cadangan."
        }
        error if error.is_out_of_room() => FROZEN,
        StoreError::Io(_) | StoreError::Database(_) => {
            "Penyimpanan tidak bisa dibaca atau ditulis. Periksa disk dan izin foldernya, lalu coba lagi."
        }
    }
}

pub const FROZEN: &str = "Disknya penuh atau tidak bisa ditulis, jadi isinya hanya bisa dibaca dan tidak ada pekerjaan \
                          yang berjalan. Kosongkan sebagian disk. COSMUS melanjutkan sendiri sesudahnya.";

const fn crew_error(error: CrewError) -> &'static str {
    match error {
        CrewError::Inactive => {
            "Agen ini sedang nonaktif. Aktifkan lagi di halaman Agen, atau pilih agen lain."
        }
        CrewError::Busy => {
            "Agen ini masih punya run yang antre atau berjalan. Tunggu sampai selesai, atau batalkan dulu run-nya."
        }
        CrewError::RoleInUse => "Peran ini masih dipakai agen lain. Ganti dulu peran agen itu.",
        CrewError::RoleNameTaken => "Nama peran itu sudah ada. Pakai nama lain.",
        CrewError::OfficeFull => "Semua 30 kursi kantor sudah terisi. Keluarkan dulu salah satu agen.",
    }
}

const NO_PRICE: &str = "Harga model ini belum diisi, jadi biayanya tidak bisa diperkirakan dan tidak ada yang dikirim. Isi harganya di \
     Pengaturan, bagian Model cloud.";
const DAILY_LIMIT: &str = "Batas biaya hari ini tidak cukup untuk permintaan ini, jadi tidak ada yang dikirim. Batasnya bisa diubah di \
     Pengaturan, bagian Model cloud.";
const MONTHLY_LIMIT: &str = "Batas biaya bulan ini tidak cukup untuk permintaan ini, jadi tidak ada yang dikirim. Batasnya bisa diubah di \
     Pengaturan, bagian Model cloud.";

const fn egress_refusal(refusal: EgressRefusal) -> &'static str {
    match refusal {
        EgressRefusal::CloudOff => {
            "Ruang kerja ini belum mengizinkan model cloud. Pemilik atau admin bisa mengizinkannya di Pengaturan."
        }
        EgressRefusal::NotApproved => "Pengiriman ini tidak lagi disetujui, jadi tidak ada yang dikirim.",
        EgressRefusal::Expired => "Persetujuannya sudah lewat 30 menit. Tinjau lagi sebelum mengirim.",
        EgressRefusal::Changed => {
            "Isinya berubah sejak Anda melihatnya, jadi tidak ada yang dikirim. Tinjau lagi sebelum mengirim."
        }
        EgressRefusal::Forbidden => "Peran Anda di ruang kerja ini tidak lagi mengizinkan pengiriman.",
        EgressRefusal::ConnectionChanged => "Koneksi modelnya baru saja diputus atau diganti. Tinjau lagi.",
        EgressRefusal::NoCallsLeft => "Batas panggilan untuk pengerjaan ini sudah tercapai.",
        EgressRefusal::NoPrice => NO_PRICE,
        EgressRefusal::DailyLimit => DAILY_LIMIT,
        EgressRefusal::MonthlyLimit => MONTHLY_LIMIT,
    }
}

pub const WEAK_PASSPHRASE: &str =
    "Frasa sandi harus paling sedikit 12 karakter dan tidak berulang. Beberapa kata acak lebih aman.";

// Otomasi

/// Nama kontrol dari aplikasi lain. Karakter tersembunyinya dieja.
pub fn control_name(control: &Control) -> String {
    let name = control.label.as_ref().or(control.identifier.as_ref());
    name.map(|name| spelled(name).into_owned()).unwrap_or_default()
}

pub const fn control_kind(kind: ControlKind) -> &'static str {
    match kind {
        ControlKind::TextField => "Kolom satu baris",
        ControlKind::TextArea => "Kolom beberapa baris",
        ControlKind::Text => "Teks",
        ControlKind::Button => "Tombol",
        ControlKind::CheckBox => "Kotak centang",
        ControlKind::PopUp => "Daftar pilihan",
    }
}

pub const fn stroke(stroke: Stroke) -> &'static str {
    match stroke {
        Stroke::Tab => "Tab",
        Stroke::BackTab => "Shift+Tab",
        Stroke::Enter => "Enter",
        Stroke::Escape => "Escape",
    }
}

pub const fn shortcut(shortcut: Shortcut) -> &'static str {
    match shortcut {
        Shortcut::New => "Baru (⌘N)",
        Shortcut::Open => "Buka (⌘O)",
        Shortcut::Save => "Simpan (⌘S)",
        Shortcut::Find => "Cari (⌘F)",
        Shortcut::SelectAll => "Pilih semua (⌘A)",
        Shortcut::Undo => "Urungkan (⌘Z)",
        Shortcut::Redo => "Ulangi (⇧⌘Z)",
    }
}

/// Nama, folder, dan ukuran sebuah berkas yang dipilih.
pub fn file(file: &PickedFile) -> String {
    let folder = file.path.strip_suffix(file.name()).unwrap_or_default();
    format!("{} · {} · {}", spelled(file.name()), spelled(folder), kilobytes(file.bytes))
}

/// Satu kalimat dari data langkahnya. Tidak pernah berasal dari model atau dari aplikasi tujuannya. Situsnya selalu ikut
/// disebut, karena di sana isinya akan sampai.
pub fn deed(app: &str, action: &Action) -> String {
    let origin = action.control().and_then(|control| control.origin.as_deref());
    let site = origin.map(|origin| format!(", situs {}", spelled(origin))).unwrap_or_default();
    let app = &*format!("{}{site}", spelled(app));
    match action {
        Action::Launch => format!("Membuka {app}"),
        Action::Focus { window: None } => format!("Menampilkan {app} di depan"),
        Action::Focus { window: Some(window) } => {
            format!("Menampilkan jendela {} milik {app} di depan", spelled(window))
        }
        Action::Read { control } => format!("Membaca {} di {app}", control_name(control)),
        Action::SetText { control, .. } => format!("Mengisi kolom {} di {app}", control_name(control)),
        Action::Invoke { control, .. } => {
            let kind = if control.kind == ControlKind::CheckBox { "kotak centang" } else { "tombol" };
            format!("Menekan {kind} {} di {app}", control_name(control))
        }
        Action::ScreenRead { window: None } => format!("Membaca layar {app}"),
        Action::ScreenRead { window: Some(window) } => {
            format!("Membaca layar {app}, jendela {}", spelled(window))
        }
        Action::ScreenType { mark, place, .. } => {
            format!("Mengetik {} tulisan {} di {app}", side(*place), spelled(&mark.text))
        }
        Action::ScreenPress { mark, .. } => format!("Menekan tulisan {} di {app}", spelled(&mark.text)),
        Action::ScreenDrag { from, to, .. } => {
            format!("Menarik tulisan {} ke {} di {app}", spelled(&from.text), spelled(&to.text))
        }
        Action::ScreenScroll { window, pages, .. } => {
            let window = window.as_ref().map(|window| format!(", jendela {}", spelled(window)));
            format!("Menggulir dan membaca sampai {pages} layar {app}{}", window.unwrap_or_default())
        }
        Action::ScreenTour { names, .. } if names.len() == 1 => {
            format!("Membuka dan membaca percakapan {} di {app}", spelled(&names[0]))
        }
        Action::ScreenTour { names, .. } => {
            format!("Membuka dan membaca {} percakapan di {app}", names.len())
        }
        Action::ScreenReply { name, .. } => format!("Mengirim balasan ke {} di {app}", spelled(name)),
        Action::Select { control, choice } => {
            format!("Memilih {} di {} di {app}", spelled(choice), control_name(control))
        }
        Action::Menu { path, .. } => format!("Memilih menu {} di {app}", menu(path)),
        Action::Key { control, stroke: key, .. } => {
            format!("Menekan {} di kolom {} di {app}", stroke(*key), control_name(control))
        }
        Action::Shortcut { shortcut: key, .. } => {
            format!("Menjalankan pintasan {} di {app}", shortcut(*key))
        }
        Action::OpenFile { file } => format!("Membuka berkas {} di {app}", spelled(file.name())),
        Action::OpenUrl { address } => format!("Membuka alamat {} di {app}", spelled(address)),
    }
}

pub fn menu(path: &[String]) -> String {
    path.iter().map(|name| spelled(name)).collect::<Vec<_>>().join(" > ")
}

/// Letak kolom terhadap tulisannya.
pub const fn side(side: Side) -> &'static str {
    match side {
        Side::On => "tepat di",
        Side::Right => "di kanan",
        Side::Below => "di bawah",
    }
}

/// Bagian jendela yang digulir.
pub const fn pane(pane: Pane) -> &'static str {
    match pane {
        Pane::Left => "Kiri, misalnya daftar",
        Pane::Middle => "Tengah",
        Pane::Right => "Kanan, misalnya isi percakapan",
    }
}

pub const fn way(way: Way) -> &'static str {
    match way {
        Way::Up => "Ke atas, misalnya ke pesan yang lebih lama",
        Way::Down => "Ke bawah",
    }
}

pub const fn action_key(key: ActionKey) -> &'static str {
    match key {
        ActionKey::Launch => "Membuka aplikasi",
        ActionKey::Focus => "Menampilkan jendela",
        ActionKey::Read => "Membaca kontrol",
        ActionKey::SetText => "Mengisi kolom",
        ActionKey::Invoke => "Menekan tombol",
        ActionKey::ScreenRead => "Membaca dari layar",
        ActionKey::ScreenType => "Mengetik lewat layar",
        ActionKey::ScreenPress => "Menekan lewat layar",
        ActionKey::ScreenDrag => "Menarik lewat layar",
        ActionKey::ScreenScroll => "Membaca sambil menggulir",
        ActionKey::ScreenTour => "Membuka dan membaca percakapan",
        ActionKey::ScreenReply => "Mengirim balasan",
        ActionKey::Select => "Memilih dari daftar",
        ActionKey::Menu => "Memilih menu",
        ActionKey::Key => "Menekan Tab, Enter, atau Escape",
        ActionKey::Shortcut => "Menjalankan pintasan",
        ActionKey::OpenFile => "Membuka berkas",
        ActionKey::OpenUrl => "Membuka alamat web",
        ActionKey::RunModel => "Menjalankan model",
    }
}

pub fn signer(signer: &Signer) -> String {
    match signer {
        Signer::Apple => "Apple".into(),
        Signer::Team(team) => format!("Tim pengembang {team}"),
    }
}

pub fn risk(risk: Risk) -> Notice {
    let (tone, text) = match risk {
        Risk::ReadOnly => (Tone::Info, "Hanya membaca"),
        Risk::UiWrite => (Tone::Attention, "Mengubah keadaan aplikasi"),
        Risk::ExternalSend => (Tone::Danger, "Bisa mengirim ke luar perangkat"),
    };
    Notice::new(tone, text)
}

/// Siapa yang meminta sebuah run, dan lewat mana.
pub fn requester(flow: &Flow) -> String {
    let by = flow.requested_by.as_deref().map_or("akun yang tidak dikenal".into(), spelled);
    let from = match flow.origin {
        _ if flow.is_scheduled => "jadwal",
        Origin::Desktop => "COSMUS",
        Origin::Telegram => "Telegram",
        Origin::Notification => "notifikasi",
    };
    format!("{by}, dari {from}")
}

/// Siapa yang menyusun langkahnya. Usulan model selalu disebut, juga sesudah ditinjau orang.
pub fn made(made: &Made) -> String {
    let name = |name: &Option<String>| {
        name.as_deref().map_or_else(|| "akun yang tidak dikenal".into(), |name| spelled(name).into_owned())
    };
    let review = match &made.reviewed_by {
        Some(_) => format!("ditinjau {}", name(&made.reviewed_by)),
        None => "belum ditinjau".into(),
    };
    match made.author {
        Some(Author::User) => format!("Disusun {}", name(&made.by)),
        Some(Author::ModelSuggestion) => format!("Diusulkan model AI, {review}"),
        Some(Author::Import) => format!("Diimpor {}, {review}", name(&made.by)),
        None => "Tidak diketahui".into(),
    }
}

/// Tempat langkahnya akan bekerja sekarang.
pub fn scene(scene: &Scene) -> Notice {
    let (window, question, refused) = match scene {
        Scene::Looking => return Notice::new(Tone::Info, "Mencari targetnya di aplikasi…"),
        Scene::Unseen => {
            return Notice::new(
                Tone::Attention,
                "Targetnya belum terlihat, atau lebih dari satu yang cocok. Buka jendelanya di aplikasi itu dulu, \
                 karena langkah ini gagal bila tetap begitu.",
            );
        }
        Scene::Seen { window, question, refused } => (window, question, refused),
    };
    if let Some(refused) = refused {
        return Notice::new(Tone::Danger, denied(*refused));
    }
    let place = if window.trim().is_empty() {
        "Targetnya terlihat di jendela tanpa judul.".into()
    } else {
        format!("Targetnya terlihat di jendela “{}”.", spelled(window))
    };
    if question.is_empty() {
        return Notice::new(Tone::Info, place);
    }
    /// Dialog bertanya dalam beberapa kalimat, bukan beberapa halaman.
    const SHOWN: usize = 400;
    let question = question.join(" · ");
    let cut = if question.chars().count() > SHOWN { "…" } else { "" };
    let question: String = question.chars().take(SHOWN).collect();
    Notice::new(Tone::Attention, format!("{place} Dialognya berisi: “{}{cut}”", spelled(&question)))
}

pub fn flow_status(status: FlowStatus) -> Notice {
    let (tone, text) = match status {
        FlowStatus::Draft => (Tone::Info, "Draf"),
        FlowStatus::PendingApproval => (Tone::Attention, "Menunggu persetujuan"),
        FlowStatus::Queued => (Tone::Info, "Antre"),
        FlowStatus::Running => (Tone::Good, "Sedang berjalan"),
        FlowStatus::Succeeded => (Tone::Good, "Selesai"),
        FlowStatus::Blocked => (Tone::Attention, "Dihentikan"),
        FlowStatus::Failed => (Tone::Danger, "Gagal"),
        FlowStatus::Cancelled => (Tone::Info, "Dibatalkan"),
        FlowStatus::NeedsConfirmation => (Tone::Danger, "Perlu verifikasi"),
    };
    Notice::new(tone, text)
}

pub fn step_status(status: StepStatus) -> Notice {
    let (tone, text) = match status {
        StepStatus::Pending => (Tone::Info, "Belum dilakukan"),
        StepStatus::AwaitingApproval => (Tone::Attention, "Menunggu persetujuan"),
        StepStatus::Ready => (Tone::Info, "Segera dilakukan"),
        StepStatus::Dispatching => (Tone::Good, "Sedang dilakukan"),
        StepStatus::Verified => (Tone::Good, "Selesai"),
        StepStatus::Blocked | StepStatus::Cancelled => (Tone::Info, "Tidak dilakukan"),
        StepStatus::Failed => (Tone::Danger, "Gagal, tanpa efek"),
        StepStatus::NeedsConfirmation => (Tone::Danger, "Perlu verifikasi"),
    };
    Notice::new(tone, text)
}

/// Keadaan satu langkah yang dipilih AI.
pub fn control_status(status: ControlStatus) -> Notice {
    let (tone, text) = match status {
        ControlStatus::Ready | ControlStatus::Allowed => (Tone::Info, "Segera dilakukan"),
        ControlStatus::Waiting => (Tone::Attention, "Menunggu jawaban Anda"),
        ControlStatus::Declined => (Tone::Info, "Tidak Anda izinkan"),
        ControlStatus::Dispatching => (Tone::Good, "Sedang dilakukan"),
        ControlStatus::Shown => (Tone::Attention, "Giliran Anda"),
        ControlStatus::Done => (Tone::Good, "Selesai"),
        ControlStatus::Unproven => (Tone::Attention, "Sudah dilakukan, hasilnya belum terbukti"),
        ControlStatus::Failed => (Tone::Danger, "Tidak terjadi"),
        ControlStatus::Refused => (Tone::Info, "Ditolak aturan COSMUS"),
    };
    Notice::new(tone, text)
}

/// Keadaan satu sesi Kendali AI.
pub fn control_run(run: &ControlRun) -> Notice {
    let has = |status| run.is_running && run.steps.iter().any(|step| step.status == status);
    let (is_waiting, is_shown) = (has(ControlStatus::Waiting), has(ControlStatus::Shown));
    match run.status {
        RunStatus::Running if is_waiting => control_status(ControlStatus::Waiting),
        RunStatus::Running if is_shown => control_status(ControlStatus::Shown),
        RunStatus::Running => Notice::new(Tone::Good, "Sedang bekerja"),
        RunStatus::Failed => Notice::new(Tone::Attention, "Berhenti"),
        status => run_status(status),
    }
}

/// Apakah agen coding ini sedang tersambung.
pub fn guest_state(guest: &Guest, is_here: bool) -> Notice {
    match guest.seen_at_ms {
        _ if is_here => Notice::new(Tone::Good, "Tersambung"),
        Some(at_ms) => Notice::new(Tone::Info, format!("Terakhir meminta {}", when(at_ms))),
        None => Notice::new(Tone::Info, "Belum pernah tersambung"),
    }
}

// Connectors

pub fn tool_use(choice: ToolUse) -> &'static str {
    match choice {
        ToolUse::Off => "Mati",
        ToolUse::Ask => "Tanya",
        ToolUse::Runs => "Jalan sendiri",
    }
}

/// Apakah connector ini bisa dipakai sekarang.
pub fn connector_state(connector: &Connector) -> Notice {
    let (tone, text) = match connector.trouble.as_deref() {
        Some("CONNECTOR_SIGN_IN") => (Tone::Attention, "Perlu masuk lagi"),
        Some(_) => (Tone::Attention, "Tidak bisa dipakai"),
        None if connector.tools_at_ms.is_none() && connector.sign_in == SignIn::Browser => {
            (Tone::Attention, "Belum masuk")
        }
        None if connector.tools_at_ms.is_none() => (Tone::Attention, "Alatnya belum dibaca"),
        None if connector.tools.is_empty() => (Tone::Attention, "Tidak punya alat"),
        None if !connector.is_ready() => (Tone::Attention, "Semua alatnya mati"),
        None => (Tone::Good, "Siap dipakai"),
    };
    Notice::new(tone, text)
}

pub const fn service_error(error: ServiceError) -> &'static str {
    match error {
        ServiceError::SignIn => {
            "Server connector itu tidak menerima tokennya. Masuk lagi di Pengaturan, bagian Connectors, atau lepaskan \
             lalu hubungkan dengan token yang berlaku."
        }
        ServiceError::ClientNeeded => {
            "Server connector itu tidak mendaftarkan COSMUS sendiri. Buat ID klien di layanan itu, lalu hubungkan lagi \
             dengan ID klien tersebut."
        }
        ServiceError::Unavailable => {
            "Server connector itu tidak bisa dihubungi. Periksa koneksi dan alamatnya, lalu coba lagi."
        }
        ServiceError::Unsupported => {
            "Server connector itu memakai cara yang belum didukung COSMUS. Periksa alamatnya, yang biasanya berakhiran \
             /mcp."
        }
        ServiceError::Refused => {
            "Server connector itu menolak permintaannya. Periksa apakah akun atau tokennya berhak, lalu coba lagi."
        }
        ServiceError::AddressRefused => {
            "Alamat connector itu, atau alamat masuk yang ditunjuknya, tidak berada di internet publik, jadi ditolak."
        }
    }
}

/// Kegagalan mengelola connector. Isian dan percobaan masuknya punya kalimat sendiri, karena aturannya lain dari model
/// cloud dan bukan SSO-AUTH yang menjawab.
pub fn service_failure(error: &AppError) -> Notice {
    let text = match error {
        AppError::InvalidKey => {
            "Token, ID klien, dan rahasianya tidak boleh berisi spasi. Token harus 8 sampai 8.192 karakter, dan rahasia \
             klien hanya berlaku bersama ID-nya."
        }
        AppError::InvalidAddress(AddressError::NotHttps) => "Alamat connector harus diawali https://.",
        AppError::InvalidAddress(AddressError::NotPublic) => {
            "Alamat connector harus memakai nama domain publik. Server di perangkat ini atau di jaringan lokal tidak \
             bisa dipakai."
        }
        AppError::InvalidAddress(_) => {
            "Bentuk alamat itu tidak bisa dipakai. Salin alamat MCP dari layanannya, tanpa tanda tanya, spasi, atau kunci."
        }
        AppError::Store(StoreError::AlreadyConnected) => "Alamat itu sudah terhubung sebagai connector.",
        AppError::Session(SessionError::Login(error)) => match error {
            LoginError::CallbackPortBusy => {
                "Port untuk menerima jawaban browser sedang dipakai program lain. Tutup program itu, lalu coba lagi."
            }
            LoginError::TimedOut => "Waktu masuk 5 menit habis. Coba lagi.",
            LoginError::TooManyCallbacks => {
                "Terlalu banyak permintaan ke alamat masuknya, jadi percobaan ini dibatalkan. Coba lagi."
            }
            LoginError::TokenRejected | LoginError::UnexpectedAnswer => {
                "Jawaban halaman masuknya tidak lolos pemeriksaan keamanan, jadi percobaan ini dibatalkan."
            }
            _ => return app_error(&AppError::Session(SessionError::Login(*error))),
        },
        error => return app_error(error),
    };
    Notice::new(Tone::Attention, text)
}

const fn mission_error(error: RejectedMission) -> &'static str {
    match error {
        RejectedMission::BadGoal => {
            "Tujuannya harus diisi, paling panjang 2.000 karakter, tanpa karakter tersembunyi."
        }
        RejectedMission::BadDoors => "Pilih satu sampai tiga connector.",
        RejectedMission::BadLimits => "Batas panggilan atau waktunya di luar yang diizinkan.",
        RejectedMission::Unreadable => "Pekerjaan ini tidak bisa dibaca. Susun lagi dari awal.",
    }
}

/// Mengapa sebuah panggilan connector tidak dikirim.
/// Versi seperti yang ditulis orang: `0.2.0 (20270101.900)`.
pub fn version(version: &str) -> String {
    match version.split_once('+') {
        Some((number, build)) => format!("{number} ({build})"),
        None => version.to_owned(),
    }
}

pub const fn update_error(error: UpdateError) -> &'static str {
    match error {
        UpdateError::NotAPackage => {
            "Berkas ini bukan pembaruan COSMUS. Pilih berkas berakhiran .cosmusupdate dari penerbitnya."
        }
        UpdateError::Forged => {
            "Tanda tangan berkas ini bukan milik penerbit COSMUS, jadi tidak dipasang. Jangan memakai berkas ini, dan \
             minta lagi dari penerbitnya."
        }
        UpdateError::Damaged => "Isi berkas ini rusak atau terpotong. Unduh atau salin lagi, lalu coba lagi.",
        UpdateError::OtherApp => {
            "Berkas ini untuk aplikasi COSMUS yang lain, jadi tidak bisa menggantikan yang ini."
        }
        UpdateError::OtherMachine => {
            "Berkas ini untuk jenis komputer yang lain. Pilih berkas untuk perangkat ini."
        }
        UpdateError::OldSystem => {
            "Versi ini membutuhkan sistem operasi yang lebih baru. Perbarui dulu sistem perangkat ini."
        }
        UpdateError::NotNewer => {
            "Berkas ini tidak lebih baru dari COSMUS yang terpasang. Tidak ada yang perlu dipasang."
        }
        UpdateError::OlderData => {
            "Versi di berkas ini tidak bisa membuka data yang sekarang dipakai, jadi tidak dipasang. Minta berkas yang \
             lebih baru."
        }
        UpdateError::NotReplaceable => {
            "COSMUS tidak bisa mengganti dirinya di tempat ini. Pindahkan COSMUS ke folder Aplikasi lalu coba lagi, atau \
             pasang versi baru dari paketnya."
        }
        UpdateError::OtherDisk => {
            "COSMUS berada di disk yang berbeda dari datanya. Pindahkan COSMUS ke folder Aplikasi di disk utama, lalu \
             coba lagi."
        }
        UpdateError::DiskFull => {
            "Disk penuh. COSMUS yang terpasang tidak berubah. Kosongkan sebagian, lalu coba lagi."
        }
        UpdateError::OtherMaker => {
            "Aplikasi di dalam berkas ini tidak ditandatangani pembuat yang sama dengan COSMUS ini, jadi tidak dipasang."
        }
        UpdateError::Busy => {
            "Masih ada pekerjaan yang berjalan. Tunggu selesai atau batalkan, lalu pasang lagi."
        }
        UpdateError::Io => {
            "Berkasnya tidak bisa dibaca atau disalin. COSMUS yang terpasang tidak berubah. Coba lagi."
        }
    }
}

pub const fn import_error(error: ImportError) -> &'static str {
    match error {
        ImportError::Kind => {
            "Jenis berkas ini belum bisa diimpor. Pilih PDF, .docx, .xlsx, .md, atau .txt. Berkas .doc, .xls, dan yang \
             berisi makro perlu disimpan ulang dulu sebagai .docx atau .xlsx."
        }
        ImportError::Unreadable => "Berkas ini sudah tidak ada atau tidak bisa dibuka.",
        ImportError::TooLarge => {
            "Berkas ini terlalu besar. Batasnya 25 MB untuk PDF, Word, dan Excel, serta 5 MB untuk teks."
        }
        ImportError::TooLong => {
            "Isi dokumen ini terlalu panjang untuk satu sumber. Pecah menjadi beberapa berkas, lalu impor yang dibutuhkan."
        }
        ImportError::NotText => {
            "Berkas ini bukan teks UTF-8. Simpan ulang sebagai teks UTF-8, lalu impor lagi."
        }
        ImportError::Damaged => {
            "Berkas ini rusak, atau isinya bukan jenis yang tertulis di namanya. Buka di aplikasinya, simpan ulang, lalu \
             impor lagi."
        }
        ImportError::Locked => {
            "Dokumen ini dikunci kata sandi. Simpan salinannya tanpa kata sandi, lalu impor salinan itu."
        }
        ImportError::Barred => "Pembuat PDF ini melarang isinya disalin, jadi COSMUS tidak mengambilnya.",
        ImportError::TooManyPages => {
            "PDF ini lebih dari 500 halaman. Pecah dulu, lalu impor bagian yang dibutuhkan."
        }
        ImportError::TooManyScans => {
            "Lebih dari 50 halaman PDF ini hanya berisi gambar, misalnya hasil pindai. Pecah dulu, lalu impor bagian yang \
             dibutuhkan."
        }
        ImportError::ReaderNotReady => {
            "PDF ini berisi halaman pindaian, dan pengenal tulisan macOS belum siap. Pastikan disk masih punya ruang, lalu \
             coba lagi beberapa menit lagi."
        }
        ImportError::Empty => "Tidak ada tulisan yang bisa dibaca di berkas ini.",
        ImportError::Unsupported => {
            "PDF belum bisa dibaca COSMUS di perangkat ini. Simpan isinya sebagai .docx atau .txt, lalu impor lagi."
        }
    }
}

/// Yang terbaca dan yang tidak ikut dari sebuah dokumen. Kosong bila seluruhnya pasti terbaca.
pub fn imported(notes: &ImportNotes) -> Option<Notice> {
    let mut parts = Vec::new();
    let mut is_whole = true;
    if let Some(pages) = notes.pages {
        parts.push(format!("{} halaman PDF terbaca.", number((pages.count - pages.blank) as i64)));
        if pages.recognised > 0 {
            is_whole = false;
            parts.push(format!(
                "{} di antaranya hasil pindai yang dibaca dari gambarnya, jadi periksa angka dan namanya.",
                number(pages.recognised as i64)
            ));
        }
        if pages.blank > 0 {
            is_whole = false;
            parts.push(format!("{} halaman tidak berisi tulisan.", number(pages.blank as i64)));
        }
    }
    for part in &notes.left_out {
        is_whole = false;
        let (count, what) = match *part {
            LeftOut::Pictures(count) => (count, "gambar"),
            LeftOut::Notes(count) => (count, "catatan kaki"),
            LeftOut::HiddenSheets(count) => (count, "lembar tersembunyi"),
        };
        parts.push(format!("{} {what} tidak ikut diimpor.", number(count as i64)));
    }
    let tone = if is_whole { Tone::Good } else { Tone::Attention };
    (!parts.is_empty()).then(|| Notice::new(tone, parts.join(" ")))
}

/// Nama berkas dari sebuah judul, tanpa huruf yang ditolak salah satu OS.
pub fn file_name(title: &str) -> String {
    const LONGEST: usize = 80;
    let is_plain = |c: char| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.' | ',' | '(' | ')');
    let name: String = title.chars().map(|c| if is_plain(c) { c } else { ' ' }).take(LONGEST).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_matches(['.', ' ']);
    if name.is_empty() { "hasil".to_owned() } else { name.to_owned() }
}

pub const fn barred(why: Barred) -> &'static str {
    match why {
        Barred::Stopped => "Otomasi sedang berhenti, jadi tidak ada yang dikirim ke connector.",
        Barred::SessionNotFresh => either(
            "Sesinya belum dibenarkan lagi oleh SSO-AUTH, jadi panggilannya tidak dikirim.",
            "Lisensinya belum bisa diperiksa lagi, jadi panggilannya tidak dikirim.",
        ),
        Barred::SessionChanged => "Sesi yang menyetujuinya sudah berganti, jadi panggilannya tidak dikirim.",
        Barred::ApproverNotAllowed => {
            "Orang yang menyetujuinya tidak lagi berhak, jadi panggilannya tidak dikirim."
        }
        Barred::MissionChanged => "Pekerjaannya berubah sesudah disetujui, jadi panggilannya tidak dikirim.",
        Barred::CallChanged => "Panggilannya berubah sesudah diusulkan, jadi tidak dikirim.",
        Barred::ConnectorOff => "Connector ini sudah dilepas.",
        Barred::ConnectorChanged => "Connector ini berubah sesudah disetujui. Tinjau lagi.",
        Barred::ToolOff => {
            "Alat ini mati, atau connectornya belum siap. Pilih alatnya di Pengaturan, bagian Connectors."
        }
        Barred::ToolChanged => {
            "Alat ini berubah sejak Anda memilihnya. Baca lagi daftarnya di Pengaturan, bagian Connectors."
        }
        Barred::ToolForbidden => {
            "Alat ini membayar, menghapus, atau mengubah akses, atau namanya menyebut perubahan. COSMUS tidak \
             mengizinkan pilihan itu."
        }
        Barred::AnswerRequired => "Panggilan ini belum Anda izinkan, atau izinnya sudah terpakai.",
        Barred::AnswerExpired => "Panggilan ini tidak dijawab dalam lima menit, jadi tidak dikirim.",
        Barred::PresenceRequired => {
            "Alat yang boleh jalan sendiri membutuhkan verifikasi Anda. Simpan lagi pilihannya."
        }
        Barred::AlreadySent => {
            "Panggilan yang sama pernah dikirim dan hasilnya belum pasti, jadi tidak dikirim lagi."
        }
        Barred::LimitReached => "Batas panggilan atau waktu pekerjaan ini sudah habis.",
    }
}

pub fn call_status(status: CallStatus) -> Notice {
    let (tone, text) = match status {
        CallStatus::Ready | CallStatus::Allowed => (Tone::Info, "Segera dikirim"),
        CallStatus::Waiting => (Tone::Attention, "Menunggu jawaban Anda"),
        CallStatus::Declined => (Tone::Info, "Tidak Anda izinkan"),
        CallStatus::Sending => (Tone::Good, "Sedang dikirim"),
        CallStatus::Done => (Tone::Good, "Dijawab servernya"),
        CallStatus::Failed => (Tone::Danger, "Tidak terjadi"),
        CallStatus::Unsure => (Tone::Attention, "Belum pasti"),
        CallStatus::Refused => (Tone::Info, "Ditolak aturan COSMUS"),
    };
    Notice::new(tone, text)
}

/// Sebab akhir satu panggilan, dari kode yang tersimpan.
pub fn call_end(code: &str) -> &'static str {
    match code {
        "CONNECTOR_TOOL_FAILED" => "Alatnya berjalan, tetapi melaporkan kegagalan. Baca jawabannya.",
        "CONNECTOR_REFUSED" => "Servernya menolak permintaan ini.",
        "CONNECTOR_SIGN_IN" => "Tokennya tidak diterima, jadi alatnya tidak berjalan.",
        "CONNECTOR_UNAVAILABLE" => "Servernya tidak menjawab.",
        "CONNECTOR_UNSUPPORTED" => "Jawaban servernya memakai bentuk yang belum didukung.",
        "CONNECTOR_ADDRESS_REFUSED" => "Alamat servernya tidak berada di internet publik, jadi ditolak.",
        "RATE_LIMITED" => "Servernya sedang membatasi jumlah permintaan.",
        "ended" => "Pekerjaannya berhenti sebelum jawabannya diterima.",
        _ => Barred::parse(code).map_or("Panggilan ini berakhir tanpa jawaban.", barred),
    }
}

/// Keadaan satu pekerjaan dengan connector.
pub fn mission_run(run: &MissionRun) -> Notice {
    let is_waiting = run.calls.iter().any(|call| call.status == CallStatus::Waiting);
    match run.status {
        RunStatus::Running if is_waiting => call_status(CallStatus::Waiting),
        RunStatus::Running => Notice::new(Tone::Good, "Sedang bekerja"),
        RunStatus::Failed => Notice::new(Tone::Attention, "Berhenti"),
        status => run_status(status),
    }
}

/// Keadaan satu pantauan.
pub fn vigil_status(vigil: &VigilRun) -> Notice {
    let (tone, text) = match vigil.status {
        VigilStatus::Watching if vigil.code.is_some() => (Tone::Attention, "Menunggu terlihat lagi"),
        VigilStatus::Watching => (Tone::Good, "Sedang dipantau"),
        VigilStatus::Met => (Tone::Good, "Terpenuhi"),
        VigilStatus::Expired => (Tone::Attention, "Waktunya habis"),
        VigilStatus::Stopped => (Tone::Info, "Berhenti"),
    };
    Notice::new(tone, text)
}

/// Mengapa pantauannya sedang tidak terlihat, atau mengapa berhenti.
pub fn vigil_code(vigil: &VigilRun) -> Option<String> {
    let code = vigil.code.as_deref()?;
    Some(match (vigil.status, code) {
        (VigilStatus::Stopped, "cancelled") => "Anda menghentikannya.".into(),
        (VigilStatus::Stopped, "stopped") => "Otomasi dihentikan, jadi pantauannya ikut berakhir.".into(),
        (VigilStatus::Stopped, "restarted") => {
            "COSMUS atau ruang kerjanya ditutup, jadi yang muncul sesudahnya tidak diketahui. Mulai lagi bila masih \
             diperlukan."
                .into()
        }
        (VigilStatus::Stopped, "session_changed") => {
            "Sesi yang menyetujuinya sudah berganti. Mulai lagi bila masih diperlukan.".into()
        }
        (VigilStatus::Stopped, "target_changed") => {
            "Aplikasi atau izinnya berubah, jadi pantauannya berakhir. Mulai lagi bila masih diperlukan.".into()
        }
        (VigilStatus::Stopped, _) => flow_end(code).into(),
        (_, "target_missing") => "Aplikasinya sedang tidak berjalan.".into(),
        (_, "element_missing" | "unanswered" | "withdrawn") => "Tempatnya sedang tidak terlihat.".into(),
        (_, "element_ambiguous") => "Ada lebih dari satu tempat yang cocok, jadi tidak ada yang dibaca.".into(),
        (_, "device_locked") => "Layar komputernya terkunci, jadi tidak dibaca.".into(),
        (_, code) => flow_end(code).into(),
    })
}

/// Tempat yang dibaca sebuah pantauan.
pub fn vigil_place(place: &Action) -> String {
    match place {
        Action::ScreenRead { window: None } => "Jendela yang sedang terbuka".into(),
        Action::ScreenRead { window: Some(window) } => format!("Jendela {}", spelled(window)),
        Action::Read { control } => {
            let window = control.window.as_deref().map(|window| format!(" · {}", spelled(window)));
            let kind = control_kind(control.kind);
            format!("{} · {kind}{}", control_name(control), window.unwrap_or_default())
        }
        other => deed("aplikasinya", other),
    }
}

/// Yang ditunggu sebuah pantauan.
pub fn vigil_until(until: &Until) -> String {
    let quoted = |text: &String| format!("“{}”", spelled(text));
    match until {
        Until::Appears { texts } => {
            let texts: Vec<_> = texts.iter().map(quoted).collect();
            format!("Muncul tulisan {}", texts.join(" atau "))
        }
        Until::Gone { text } => format!("Tulisan {} hilang", quoted(text)),
        Until::Still { minutes } => format!("Isinya tidak berubah selama {}", span(*minutes)),
    }
}

/// Lamanya dalam menit, dengan jam bila pas.
pub fn span(minutes: u16) -> String {
    if minutes >= 60 && minutes % 60 == 0 {
        format!("{} jam", minutes / 60)
    } else {
        format!("{minutes} menit")
    }
}

/// Alasan sebuah gerbang menolak.
pub const fn denied(denied: StepDenied) -> &'static str {
    match denied {
        StepDenied::Stopped => "Otomasi dihentikan, jadi tidak ada langkah baru yang dijalankan.",
        StepDenied::SessionNotFresh => either(
            "SSO-AUTH belum membenarkan sesi ini dalam 90 detik terakhir. Otomasi membutuhkan koneksi.",
            "Lisensi uji coba belum bisa diperiksa, jadi otomasi menunggu.",
        ),
        StepDenied::SessionChanged => "Sesinya berganti sejak permintaan ini dibuat. Tinjau lagi dari awal.",
        StepDenied::DeviceLocked => "Layar perangkat atau COSMUS terkunci.",
        StepDenied::ApproverNotAllowed => "Peran yang menyetujuinya tidak lagi mengizinkan tindakan ini.",
        StepDenied::PlanChanged => "Rencananya berbeda dari yang disetujui.",
        StepDenied::StepChanged => "Langkahnya berbeda dari yang disetujui.",
        StepDenied::ApprovalRequired => "Belum ada persetujuan yang berlaku untuk langkah ini. Tinjau lagi.",
        StepDenied::ApprovalExpired => "Persetujuannya sudah lewat lima menit. Tinjau lagi.",
        StepDenied::PresenceRequired => "Kehadiran Anda belum dibuktikan untuk langkah ini.",
        StepDenied::TargetDisabled => "Aplikasi atau aksi ini belum diizinkan di ruang kerja ini.",
        StepDenied::TargetMissing => {
            "Aplikasinya tidak terbuka, atau tidak ada di perangkat ini. Buka aplikasinya, lalu coba lagi."
        }
        StepDenied::TargetAmbiguous => {
            "Aplikasinya berjalan lebih dari satu kali, jadi COSMUS tidak menebak. Tutup salah satunya."
        }
        StepDenied::TargetChanged => {
            "Penanda tangan aplikasinya atau izinnya berubah. Periksa aplikasinya, lalu izinkan lagi."
        }
        StepDenied::TargetMoved => {
            "Targetnya bergeser atau berubah sejak persetujuannya diminta. Periksa jendelanya, lalu ajukan lagi."
        }
        StepDenied::TargetCovered => {
            "Targetnya tertutup jendela lain. Tampilkan jendelanya, lalu ajukan lagi."
        }
        StepDenied::FieldUnproven => {
            "Kolomnya tidak bisa dipastikan, jadi tidak ada yang diketik. Aplikasinya harus menyebutkan kolom di dekat \
             nama itu. Pilih nama atau letak lain, lalu ajukan lagi."
        }
        StepDenied::FieldOccupied => {
            "Kolom pesannya sudah berisi tulisan lain, jadi tidak ada yang diketik. Kosongkan kolomnya, lalu ajukan lagi."
        }
        StepDenied::TextAltered => {
            "Aplikasinya mengubah tulisan yang diketik COSMUS, jadi pesannya tidak dikirim. Hapus tulisan yang \
             tertinggal di kolom pesannya."
        }
        StepDenied::NotSent => {
            "Pesannya belum dikirim, dan tulisannya mungkin masih ada di kolom pesan. Periksa percakapannya, lalu \
             ajukan lagi."
        }
        StepDenied::PersonActive => {
            "Anda sedang memakai mouse atau papan ketik, jadi COSMUS berhenti. Ajukan lagi bila Anda sudah selesai."
        }
        StepDenied::TargetBlocked => "Aplikasi ini tidak dapat diotomasi.",
        StepDenied::PermissionMissing => "COSMUS belum mendapat izin Aksesibilitas dari OS.",
        StepDenied::ScreenPermissionMissing => "COSMUS belum mendapat izin Perekaman Layar dari OS.",
        StepDenied::ScreenUnreadable => {
            "Pengenal tulisan milik OS sedang tidak bekerja, jadi layarnya tidak bisa dibaca. Coba lagi nanti. Bila \
             tetap begitu, mulai ulang perangkat ini."
        }
        StepDenied::ElementMissing => {
            "Kontrol, tulisan, atau jendelanya tidak ditemukan, atau sedang tidak bisa dipakai."
        }
        StepDenied::ElementAmbiguous => {
            "Ada lebih dari satu kontrol atau tulisan yang cocok, jadi COSMUS tidak menebak."
        }
        StepDenied::SecretField => "Kolom ini menyimpan rahasia, jadi tidak pernah dibaca atau diisi.",
        StepDenied::Prohibited => {
            "Tombol pembayaran, penghapusan, login, dan pemberian izin hanya boleh Anda tekan sendiri."
        }
        StepDenied::ProhibitedHere => {
            "Dialog atau formulirnya menyebut penghapusan, pembayaran, transfer, atau perubahan yang tidak bisa \
             dibatalkan. Tombol seperti itu hanya boleh Anda tekan sendiri."
        }
        StepDenied::ImpactUnknown => {
            "COSMUS tidak bisa membaca apa yang akan dilakukan tombol ini, jadi tidak ditekan. Periksa aplikasinya, \
             lalu tekan sendiri bila sudah benar."
        }
        StepDenied::FileChanged => {
            "Berkasnya sudah berubah, dipindahkan, atau dihapus sejak dipilih, jadi tidak dibuka. Pilih lagi berkasnya \
             di workflow ini."
        }
        StepDenied::GuestRemoved => {
            "Agen coding itu sudah tidak menunggu, atau sambungannya dicabut. Minta lagi dari agennya bila masih perlu."
        }
        StepDenied::RunActive => "Workflow lain sedang berjalan. Tunggu sampai selesai, atau batalkan dulu.",
        StepDenied::BudgetExceeded => "Batas 20 langkah atau 10 menit bekerja sudah terlewati.",
    }
}

/// Mengapa sebuah run berakhir, dari kode yang tersimpan.
pub fn flow_end(code: &str) -> &'static str {
    match code {
        "rejected" => "Anda menolaknya. Langkah yang ditolak dan sesudahnya tidak dijalankan.",
        "restarted" => "COSMUS tertutup sebelum semua langkahnya selesai.",
        "paused" => {
            "COSMUS terkunci atau baru dibuka saat run ini bekerja, jadi langkah berikutnya tidak dijalankan."
        }
        "waited_too_long" => "Pertanyaannya tidak dijawab selama tujuh hari, jadi run ini ditutup.",
        "project_deleted" => "Proyeknya dihapus, jadi run ini ditutup.",
        "restored" => "Ruang kerjanya dipulihkan dari cadangan, jadi run lama tidak dilanjutkan.",
        "not_done" => "Aplikasinya berubah tepat sebelum langkah ini, jadi langkahnya dibatalkan.",
        "withdrawn" => "Izinnya berakhir sebelum langkah ini dimulai, jadi tidak ada yang dilakukan.",
        "unanswered" => "Aplikasinya tidak menjawab, jadi langkah ini tidak dilakukan.",
        "uncertain" => "COSMUS tidak bisa memastikan apakah langkah terakhir berhasil.",
        "partial" => {
            "Ketikannya dihentikan di tengah karena fokus, izin, atau waktunya berubah. Periksa isi kolomnya, lalu \
             lengkapi atau hapus sendiri."
        }
        _ => StepDenied::parse(code).map_or("Run ini berhenti sebelum selesai.", denied),
    }
}

/// Mengapa tahap berikutnya belum diajukan, dari kode yang tersimpan.
pub fn stage_end(code: &str) -> &'static str {
    let known = Stuck::ALL.into_iter().find(|why| why.as_str() == code);
    known.map(stuck).or_else(|| StepDenied::parse(code).map(denied)).unwrap_or("Alasannya tidak dikenal.")
}

pub const fn value_kind(kind: ValueKind) -> &'static str {
    match kind {
        ValueKind::Code => "Kode atau nomor",
        ValueKind::Number => "Angka",
        ValueKind::Date => "Tanggal",
        ValueKind::Text => "Baris teks",
    }
}

pub const fn check(check: Check) -> &'static str {
    match check {
        Check::Is => "Sama dengan",
        Check::IsNot => "Tidak sama dengan",
        Check::Contains => "Memuat",
        Check::Begins => "Diawali",
        Check::AtLeast => "Paling sedikit",
        Check::AtMost => "Paling banyak",
    }
}

const fn workflow_error(error: WorkflowError) -> &'static str {
    match error {
        WorkflowError::Plan(error) => plan_error(error),
        WorkflowError::UnknownTarget => "Aplikasi salah satu langkahnya belum dipilih atau tidak terdaftar.",
        WorkflowError::BadQuestion => {
            "Pertanyaannya harus diisi, paling panjang 200 karakter, tanpa karakter tersembunyi."
        }
        WorkflowError::Values => "Jawab semua pertanyaannya dulu.",
        WorkflowError::BadTake => {
            "Nilai hanya bisa diambil dari langkah yang membaca. Namanya harus diisi dan belum dipakai."
        }
        WorkflowError::UnknownValue => {
            "Salah satu langkahnya memakai nilai yang belum diambil langkah sebelumnya."
        }
        WorkflowError::BadCondition => {
            "Syarat salah satu langkahnya belum lengkap, atau tidak cocok dengan jenis nilainya."
        }
        WorkflowError::BadReport => {
            "Laporan membutuhkan langkah yang membaca aplikasi, agen, dan permintaan yang jelas."
        }
        WorkflowError::BadRepeat => {
            "Bagian yang diulang tidak ada, atau jumlah langkahnya menjadi lebih dari 20."
        }
        WorkflowError::Stuck(why) => stuck(why),
    }
}

/// Mengapa tahap berikutnya tidak bisa disusun dari yang terbaca.
const fn stuck(why: Stuck) -> &'static str {
    match why {
        Stuck::Missing => "Nilai untuk langkah berikutnya tidak ditemukan di teks yang dibaca.",
        Stuck::Ambiguous => {
            "Ada lebih dari satu nilai yang cocok di teks yang dibaca, jadi COSMUS tidak menebak salah satunya."
        }
        Stuck::WrongKind => "Yang terbaca bukan jenis nilai yang diminta langkah berikutnya.",
        Stuck::Refused => "Nilai yang terbaca tidak memenuhi syarat, jadi langkah berikutnya tidak diajukan.",
        Stuck::Gone => {
            "Teks yang dibaca sudah dihapus, jadi langkah berikutnya tidak bisa disusun. Jalankan workflownya dari \
             awal."
        }
        Stuck::Cut => "Teks yang dibaca terlalu panjang untuk memastikan nilainya hanya satu.",
    }
}

const fn goal_error(error: RejectedGoal) -> &'static str {
    match error {
        RejectedGoal::BadGoal => {
            "Tulis tujuannya dulu, paling panjang 2.000 karakter dan tanpa karakter kendali."
        }
        RejectedGoal::BadLimits => "Batasnya 1 sampai 60 langkah dan 1 sampai 30 menit.",
        RejectedGoal::Blocked => "Aplikasi ini tidak dapat diotomasi.",
        RejectedGoal::Unreadable => {
            "Nama aplikasi atau modelnya tidak bisa ditampilkan dengan aman, jadi tidak dipakai."
        }
    }
}

const fn vigil_error(error: RejectedVigil) -> &'static str {
    match error {
        RejectedVigil::BadText => {
            "Tulis satu sampai tiga tulisan yang ditunggu, masing-masing paling sedikit dua huruf atau angka. Untuk \
             tulisan yang hilang, tulis satu saja dalam satu baris."
        }
        RejectedVigil::BadTime => {
            "Lamanya 1 menit sampai 8 jam, dan lebih lama dari waktu tanpa perubahan yang ditunggu."
        }
        RejectedVigil::BadPlace => "Yang bisa dipantau hanya satu jendela atau satu kolom yang boleh dibaca.",
        RejectedVigil::Blocked => "Aplikasi ini tidak dapat diotomasi.",
        RejectedVigil::Unreadable => {
            "Nama aplikasinya tidak bisa ditampilkan dengan aman, jadi tidak dipantau."
        }
    }
}

/// Usulan yang tidak lolos pemeriksaan tidak pernah disimpan sebagai workflow.
const fn suggestion_error(error: SuggestError) -> &'static str {
    match error {
        SuggestError::Unreadable => {
            "Jawaban model bukan langkah yang dikenal COSMUS, jadi tidak dipakai. Jalankan tugasnya lagi, atau pilih \
             model lain."
        }
        SuggestError::UnknownItem => {
            "Usulan model menunjuk sesuatu yang tidak ada di daftar, jadi tidak dipakai. Jalankan tugasnya lagi."
        }
        SuggestError::NotAllowed => {
            "Usulan model memakai aksi yang belum Anda izinkan untuk aplikasi ini, jadi tidak dipakai."
        }
        SuggestError::Flow(WorkflowError::Plan(RejectedPlan::StepCount)) => {
            "Model tidak menemukan langkah untuk tujuan itu, atau langkahnya lebih dari 20. Tulis tujuannya lebih \
             jelas."
        }
        SuggestError::Flow(error) => workflow_error(error),
    }
}

pub const fn plan_error(error: RejectedPlan) -> &'static str {
    match error {
        RejectedPlan::Unreadable => "Versi workflow ini rusak atau dibuat COSMUS yang lebih baru.",
        RejectedPlan::StepCount => "Workflow berisi 1 sampai 20 langkah.",
        RejectedPlan::VagueControl => {
            "Nama kontrol atau jendelanya kosong, terlalu panjang, atau berisi karakter tersembunyi."
        }
        RejectedPlan::WrongControl => "Aksi itu tidak berlaku untuk jenis kontrol yang dipilih.",
        RejectedPlan::BadValue => {
            "Isinya terlalu panjang, atau berisi baris baru untuk kolom yang hanya satu baris."
        }
        RejectedPlan::Prohibited => denied(StepDenied::Prohibited),
        RejectedPlan::BadApp => "Identitas aplikasinya tidak sah.",
        RejectedPlan::BadWait => "Waktu menunggunya harus 1 sampai 120 detik.",
        RejectedPlan::BadPages => {
            "Jumlah layarnya di luar batas: 2 sampai 10 untuk menggulir, 1 sampai 5 untuk tiap percakapan."
        }
        RejectedPlan::BadNames => "Sebutkan 1 sampai 10 nama percakapan yang berbeda, satu di tiap baris.",
        RejectedPlan::BadName => "Nama penerimanya terpotong atau tidak terbaca.",
        RejectedPlan::Blocked => denied(StepDenied::TargetBlocked),
        RejectedPlan::BadFile => {
            "Berkas ini tidak bisa dipakai. Pilih satu dokumen, tabel, teks, PDF, atau gambar, paling besar 50 MB."
        }
        RejectedPlan::BadAddress => {
            "Alamat ini tidak bisa dibuka. Pakai alamat https yang lengkap dengan nama domainnya, misalnya \
             https://contoh.id/pesanan. Cara termudah: salin dari bilah alamat browser."
        }
        RejectedPlan::BadOrigin => "Situsnya tidak dikenali. Buka halamannya, lalu periksa aplikasinya lagi.",
        RejectedPlan::Secret => denied(StepDenied::SecretField),
    }
}

// Pekerjaan

pub const fn activity_kind(kind: ActivityKind) -> &'static str {
    match kind {
        ActivityKind::Work => "Tugas dan hasil",
        ActivityKind::Crew => "Agen dan peran",
        ActivityKind::Automation => "Otomasi aplikasi",
        ActivityKind::Models => "Model AI",
        ActivityKind::Messages => "Kotak masuk dan Telegram",
        ActivityKind::Workspace => "Ruang kerja",
    }
}

pub fn outcome(outcome: Outcome) -> Notice {
    let (tone, text) = match outcome {
        Outcome::Allowed => (Tone::Good, "Berhasil"),
        Outcome::Denied => (Tone::Attention, "Ditolak"),
        Outcome::Failed => (Tone::Danger, "Gagal"),
    };
    Notice::new(tone, text)
}

/// Hasil satu baris riwayat. Run otomasi memakai status akhirnya sendiri.
pub fn activity_end(entry: &Entry) -> Notice {
    entry.ending.map_or_else(|| outcome(entry.outcome), flow_status)
}

/// Mengapa sebuah tindakan gagal atau ditolak. Kode yang tidak dikenal ditampilkan apa adanya.
pub fn activity_reason(entry: &Entry) -> Option<String> {
    let code = entry.code.as_deref()?;
    if entry.outcome == Outcome::Allowed {
        return None;
    }
    let is_flow = code.chars().all(|c| c.is_ascii_lowercase() || c == '_');
    let (sentence, unknown) = if is_flow || StepDenied::parse(code).is_some() {
        (flow_end(code), flow_end(""))
    } else {
        (run_error(code, Route::Cloud), run_error("", Route::Cloud))
    };
    Some(if sentence == unknown { format!("Kode: {code}") } else { sentence.to_owned() })
}

pub fn task_status(status: TaskStatus) -> Notice {
    let (tone, text) = match status {
        TaskStatus::Draft => (Tone::Info, "Draf"),
        TaskStatus::Ready => (Tone::Info, "Siap dijalankan"),
        TaskStatus::Queued => (Tone::Info, "Antre"),
        TaskStatus::Running => (Tone::Good, "Sedang dikerjakan"),
        TaskStatus::Review => (Tone::Attention, "Menunggu tinjauan"),
        TaskStatus::RevisionRequested => (Tone::Attention, "Perlu revisi"),
        TaskStatus::Approved => (Tone::Good, "Disetujui"),
        TaskStatus::Archived => (Tone::Info, "Diarsipkan"),
    };
    Notice::new(tone, text)
}

/// Seperti [`task_status`], kecuali agennya menunggu keterangan, bukan persetujuan.
pub fn standing_of(task: &Task) -> Notice {
    if task.is_stuck { Notice::new(Tone::Attention, "Butuh bantuan Anda") } else { task_status(task.status) }
}

pub fn run_status(status: RunStatus) -> Notice {
    let (tone, text) = match status {
        RunStatus::Queued => (Tone::Info, "Antre"),
        RunStatus::Running => (Tone::Good, "Sedang berjalan"),
        RunStatus::Succeeded => (Tone::Good, "Selesai"),
        RunStatus::Failed => (Tone::Danger, "Gagal"),
        RunStatus::Cancelled => (Tone::Info, "Dibatalkan"),
        RunStatus::Interrupted => (Tone::Attention, "Terputus"),
    };
    Notice::new(tone, text)
}

pub const fn template(template: Template) -> &'static str {
    match template {
        Template::General => "Umum",
        Template::Brief => "Brief",
        Template::Script => "Naskah",
        Template::Checklist => "Checklist",
    }
}

/// Kerja nyata seorang agen, sebagai ganti kegiatannya di denah.
pub const fn work(work: &Assignment) -> Option<&'static str> {
    match work.status {
        TaskStatus::Running => Some(match work.template {
            Template::General => "Mengerjakan tugas",
            Template::Brief => "Menyusun brief",
            Template::Script => "Menulis naskah",
            Template::Checklist => "Memeriksa checklist",
        }),
        TaskStatus::Queued => Some("Bersiap mengerjakan"),
        TaskStatus::Review if work.is_stuck => Some("Butuh bantuan Anda"),
        TaskStatus::Review => Some("Menunggu tinjauan"),
        _ => None,
    }
}

/// Mengapa status tugas berubah.
pub fn change_reason(reason: &str) -> &'static str {
    match reason {
        "task.created" => "Tugas dibuat.",
        "task.edited" => "Isi tugas diubah.",
        "task.archived" => "Tugas diarsipkan.",
        "task.released" => "Berhenti menunggu tugas yang diarsipkan atau dihapus.",
        "task.deleted" => "Tugas dihapus.",
        "rule.drafted" => "Dibuat aturan kotak masuk sebagai draf.",
        "schedule.created" => "Dibuat oleh jadwal.",
        "run.queued" => "Diminta berjalan.",
        "run.started" => "Mulai dikerjakan.",
        "run.succeeded" => "Hasilnya siap ditinjau.",
        "run.failed" => "Pengerjaannya gagal.",
        "run.cancelled" => "Pengerjaannya dibatalkan.",
        "run.interrupted" => "COSMUS tertutup saat tugas ini berjalan.",
        "work.handed" => "Selesai dikerjakan, lalu diserahkan ke QA.",
        "check.started" => "QA mulai memeriksa hasilnya.",
        "check.passed" => "QA menyatakan hasilnya layak. Siap ditinjau.",
        "check.noted" => "QA memberi catatan. Hasilnya siap ditinjau.",
        "check.returned" => "QA meminta perbaikan.",
        "check.skipped" => "Hasilnya tidak diperiksa QA. Siap ditinjau.",
        "check.failed" => "Pemeriksaan QA gagal. Hasilnya siap ditinjau.",
        "check.kept" => "Perbaikannya gagal. Hasil sebelumnya siap ditinjau.",
        "review.approved" => "Hasilnya disetujui.",
        "review.revision_requested" => "Peninjau meminta revisi.",
        "agent.left" => "Agennya dikeluarkan dari kantor.",
        _ => "Statusnya berubah.",
    }
}

/// Mengapa sebuah run gagal, termasuk jeda yang diminta provider.
pub fn run_failure(run: &Run) -> Option<String> {
    let code = run.error_code.as_deref()?;
    Some(match run.retry_at_ms {
        Some(at_ms) => format!("Provider meminta jeda. Coba lagi sesudah {}.", when(at_ms)),
        None => run_error(code, run.route).to_owned(),
    })
}

/// Bagian COSMUS yang bekerja di latar.
/// Keadaan otomasi di bagian atas jendela. "Otomasi siap" hanya bila semua izinnya ada dan pembaca layarnya sudah
/// terbukti bekerja.
pub const fn automation(is_stopped: bool, readiness: Readiness) -> &'static str {
    if is_stopped {
        return "Otomasi berhenti";
    }
    match readiness {
        Readiness { controls: false, .. } | Readiness { input: false, .. } => "Izin otomasi kurang",
        Readiness { screen: false, .. } => "Siap tanpa layar",
        Readiness { reader: Reader::Works, .. } => "Otomasi siap",
        Readiness { reader: Reader::ReadsOnly, .. } => "Siap membaca saja",
        Readiness { reader: Reader::Broken, .. } => "Pembaca layar gagal",
        Readiness { reader: Reader::Unchecked | Reader::Checking, .. } => "Menyiapkan otomasi",
    }
}

pub fn duty(name: &str) -> &str {
    match name {
        "lock" => "Kunci otomatis",
        "screen" => "Pembaruan layar",
        "verify" => "Pemeriksaan sesi",
        "local" => "Pekerjaan lokal",
        "cloud" => "Pekerjaan cloud",
        "transfer" => "Pemindahan model",
        "model_check" => "Uji model",
        "automation" => "Otomasi aplikasi",
        "inbox" => "Kotak masuk",
        "telegram_in" => "Pesan masuk Telegram",
        "telegram_out" => "Laporan Telegram",
        "model_release" => "Pelepasan memori model",
        "continuity" => "Penanda keutuhan data",
        "copy" => "Salinan harian",
        "monitor" => "Pengukuran beban",
        "schedule" => "Jadwal",
        "reader" => "Pemeriksaan pembaca layar",
        "vigil" => "Pantau layar",
        "guests" => "Agen coding",
        other => other,
    }
}

pub fn event_name(name: &str) -> &str {
    match name {
        "app.started" => "COSMUS dibuka",
        "update.checked" => "Berkas pembaruan diterima",
        "update.refused" => "Berkas pembaruan ditolak",
        "update.installed" => "Pembaruan dipasang",
        "update.failed" => "Pembaruan gagal dipasang",
        "part.crashed" => "Bagian yang gagal dan dimulai lagi",
        "run.started" => "Pengerjaan dimulai",
        "run.ended" => "Pengerjaan berakhir",
        "order.failed" => "Perintah dari Telegram belum bisa disiapkan",
        "run.unsaved" => "Jawaban belum bisa disimpan",
        "step.unsaved" => "Hasil sebuah langkah belum bisa dicatat",
        "report.unsaved" => "Laporan belum bisa disimpan",
        "film.unsaved" => "Rekaman sesi tidak bisa disimpan",
        "copy.made" => "Membuat salinan harian",
        "copy.failed" => "Salinan harian gagal",
        "anchor.failed" => "Penanda keutuhan data gagal ditulis",
        "transfer.recovery_failed" => "Pemindahan model belum bisa dilanjutkan",
        "workspace.not_opened" => "Ruang kerja tidak dibuka",
        "workspace.not_resumed" => "Ruang kerja tidak dibuka untuk melayani Telegram",
        "workspace.resumed" => "Ruang kerja dibuka lagi untuk melayani Telegram",
        "workspace.frozen" => "Ruang kerja hanya bisa dibaca",
        "workspace.thawed" => "Ruang kerja bisa ditulis lagi",
        "workspace.restored" => "Memulihkan ruang kerja",
        "workspace.older_accepted" => "Membuka data yang lebih lama",
        "workspace.deleted" => "Menghapus ruang kerja",
        "workspace.delete_unfinished" => "Penghapusan ruang kerja belum selesai dan akan dilanjutkan",
        "pilot.license_ended" => "Menutup masa uji coba",
        "pilot.not_entered" => "Ruang uji coba belum bisa dibuka",
        "pilot.wind_down" => "Merapikan pekerjaan sebelum uji coba ditutup",
        other => other,
    }
}

/// Satu baris catatan kerja. Kode dan ID-nya ikut tampil supaya bisa dicocokkan dengan laporannya.
pub fn event(event: &Event) -> String {
    let name = event_name(event.name);
    let code = match (event.name, event.code) {
        ("part.crashed", Some(part)) => format!(": {}", duty(part)),
        (_, Some(code)) => format!(" · {code}"),
        (_, None) => String::new(),
    };
    let run = event.run_id.as_deref().map(|id| format!(" · {id}")).unwrap_or_default();
    format!("{name}{code}{run}")
}

/// Kode dari `docs/04-api-contract.md`. Beberapa kode berarti lain di model lokal dan di cloud.
pub fn run_error(code: &str, route: Route) -> &'static str {
    let is_cloud = route == Route::Cloud;
    match code {
        "INPUT_TOO_LONG" if is_cloud => {
            "Instruksi dan bahannya terlalu panjang untuk model ini. Kurangi cuplikan, lalu tinjau lagi."
        }
        "INPUT_TOO_LONG" => {
            "Instruksi dan bahannya terlalu panjang untuk konteks model ini. Kurangi cuplikan, lalu jalankan lagi."
        }
        "MODEL_TIMEOUT" if is_cloud => {
            "Provider belum selesai menjawab dalam lima menit, jadi ditinggalkan. Provider mungkin tetap menagihnya."
        }
        "MODEL_TIMEOUT" => {
            "Model melewati batas waktunya: dua menit untuk dimuat, atau sepuluh menit untuk menjawab. Coba model yang \
             lebih kecil."
        }
        "RUNTIME_UNAVAILABLE" => {
            "Modelnya belum bisa dijalankan di perangkat ini. Periksa uji load-nya di Model AI."
        }
        "RUNTIME_DAMAGED" => {
            "Runtime model di perangkat ini berbeda dari yang dikenal COSMUS, jadi tidak dijalankan. Pasang ulang \
             aplikasinya."
        }
        "MODEL_FILE_MISSING" => {
            "File modelnya hilang atau berubah, jadi tidak dipakai. Hapus modelnya di Model AI, lalu pasang lagi."
        }
        "MODEL_INCOMPATIBLE" => "Runtime tidak bisa menjalankan model ini. Pilih model lain.",
        "MEMORY_LIMIT" => {
            "Model ini memakai memori melebihi batas amannya, jadi dihentikan. Tutup beberapa aplikasi, atau pilih \
             model yang lebih kecil."
        }
        "PROVIDER_ERROR" if is_cloud => "Jawaban provider tidak dikenali, jadi tidak dipakai.",
        "PROVIDER_ERROR" => "Model berhenti sebelum selesai. Jalankan lagi.",
        "INTERRUPTED" => "COSMUS tertutup saat tugas ini berjalan. Jalankan lagi.",
        "FORBIDDEN" => "Orang yang memintanya tidak lagi berhak menjalankan tugas.",
        "VERSION_CONFLICT" => "Pengaturan modelnya berubah sesudah tugas ini diminta. Jalankan lagi.",
        "STORAGE_UNAVAILABLE" => "Catatan pemakaiannya tidak bisa ditulis, jadi model tidak dipanggil.",
        "NETWORK_DISABLED" => "Pengiriman ke cloud sedang dimatikan, jadi tidak ada yang dikirim.",
        "COST_UNKNOWN" => NO_PRICE,
        "COST_DAILY_LIMIT" => DAILY_LIMIT,
        "COST_MONTHLY_LIMIT" => MONTHLY_LIMIT,
        "ONLINE_VERIFICATION_REQUIRED" | "APP_LOCKED" => either(
            "Sesinya belum dibenarkan lagi oleh SSO-AUTH, jadi tidak ada yang dikirim. Tinjau lagi.",
            "Lisensinya belum bisa diperiksa lagi, jadi tidak ada yang dikirim. Tinjau lagi.",
        ),
        "APPROVAL_REQUIRED" => "Persetujuan pengirimannya dicabut, jadi tidak ada yang dikirim.",
        "APPROVAL_EXPIRED" => "Persetujuannya lewat 30 menit sebelum sempat dikirim. Tinjau lagi.",
        "EGRESS_CHANGED" => "Isinya berubah sejak disetujui, jadi tidak ada yang dikirim. Tinjau lagi.",
        "PROVIDER_UNREACHABLE" => {
            "Provider tidak bisa dihubungi, jadi tidak ada yang dikirim. Periksa koneksi."
        }
        "PROVIDER_ADDRESS_REFUSED" => {
            "Alamat provider mengarah ke jaringan lokal, jadi koneksinya ditolak. Periksa DNS, VPN, atau proxy."
        }
        "CREDENTIAL_REJECTED" => {
            "Provider menolak kunci API ini. Putuskan koneksinya di Pengaturan, lalu hubungkan dengan kunci yang \
             berlaku."
        }
        "CREDENTIAL_MISSING" => {
            "Kunci API koneksi ini tidak ada di perangkat ini. Putuskan koneksinya di Pengaturan, lalu hubungkan lagi."
        }
        "VAULT_UNAVAILABLE" => VAULT,
        "PROVIDER_FORBIDDEN" => "Kunci API ini tidak berhak memakai model atau region itu.",
        "PROVIDER_QUOTA" => "Saldo atau kuota akun di provider sudah habis.",
        "MODEL_NOT_FOUND" => "Provider tidak mengenal ID model ini. Periksa ejaannya.",
        "PROVIDER_PATH_NOT_FOUND" => {
            "Layanan itu tidak mengenal alamat atau ID modelnya. Periksa OPENAI_API_BASE, yang biasanya berakhiran \
             /v1, lalu ejaan ID modelnya."
        }
        "WORKER_CRASHED" => {
            "Pekerjaan ini berhenti karena kesalahan di COSMUS. Bagian lain tetap berjalan. Jalankan lagi."
        }
        "DISK_FULL" => FROZEN,
        "RATE_LIMITED" => "Provider sedang membatasi permintaan. Coba lagi nanti.",
        "CONTROL_LIMIT" => {
            "Sesi Kendali AI mencapai batas langkah, waktu, atau pertanyaannya sebelum tujuannya selesai. Lihat yang \
             sudah dikerjakan, lalu mulai lagi untuk sisanya."
        }
        "CONTROL_REFUSED" => {
            "Dua langkah yang dipilih AI ditolak aturan COSMUS atau tidak Anda izinkan, jadi sesinya berhenti."
        }
        "CONTROL_STALLED" => {
            "AI mencoba langkah yang sama tiga kali dan layarnya tidak berubah, jadi sesinya berhenti. Perjelas \
             tujuannya, atau pilih model lain."
        }
        "CONTROL_UNREADABLE" => {
            "Dua jawaban model berturut-turut tidak bisa dipakai sebagai langkah. Pilih model yang lebih mampu, lalu \
             mulai lagi."
        }
        "CONTROL_PERSON_ACTIVE" => {
            "Anda memakai mouse atau papan ketik saat COSMUS bekerja, jadi sesinya berhenti. Mulai lagi bila Anda \
             sudah selesai."
        }
        "CONTROL_AGENT_GONE" => {
            "Agen codingnya tertutup, tidak menjawab selama lima menit, atau dicabut, jadi sesinya berhenti. Bila masih \
             perlu, minta lagi dari agennya."
        }
        "CONTROL_UNANSWERED" => {
            "Satu langkah tidak dijawab dalam lima menit, jadi langkah itu tidak dilakukan dan sesinya berhenti."
        }
        "AUTOMATION_PAUSED" => {
            "Otomasi dihentikan, atau COSMUS terkunci, saat sesinya berjalan. Aktifkan otomasi, lalu mulai lagi."
        }
        "DEVICE_LOCKED" => {
            "Komputer atau COSMUS terkunci saat sesinya berjalan. Buka kuncinya, lalu mulai lagi."
        }
        "PERMISSION_REQUIRED" => {
            "Izin aplikasi atau connectornya tidak cukup, atau dicabut. Periksa aplikasinya di Workflow, atau \
             connectornya di Pengaturan."
        }
        "CONNECTOR_CHANGED" => {
            "Connector, alat, atau pekerjaannya berubah sesudah disetujui, jadi pekerjaannya berhenti. Periksa di \
             Pengaturan, bagian Connectors, lalu mulai lagi."
        }
        "CONNECTOR_LIMIT" => {
            "Pekerjaan ini mencapai batas panggilan, waktu, atau pertanyaannya sebelum tujuannya selesai. Lihat yang \
             sudah dikerjakan, lalu mulai lagi untuk sisanya."
        }
        "CONNECTOR_DENIED" => {
            "Dua panggilan yang dipilih AI ditolak aturan COSMUS atau tidak Anda izinkan, jadi pekerjaannya berhenti."
        }
        "CONNECTOR_STALLED" => {
            "AI meminta panggilan yang sama tiga kali, jadi pekerjaannya berhenti. Perjelas tujuannya, atau pilih model \
             lain."
        }
        "CONNECTOR_UNREADABLE" => {
            "Dua jawaban model berturut-turut tidak bisa dipakai sebagai panggilan. Pilih model yang lebih mampu, lalu \
             mulai lagi."
        }
        "CONNECTOR_UNANSWERED" => {
            "Satu panggilan tidak dijawab dalam lima menit, jadi panggilan itu tidak dikirim dan pekerjaannya berhenti."
        }
        "CONNECTOR_SIGN_IN" => service_error(ServiceError::SignIn),
        "CONNECTOR_CLIENT_NEEDED" => service_error(ServiceError::ClientNeeded),
        "CONNECTOR_UNAVAILABLE" => service_error(ServiceError::Unavailable),
        "CONNECTOR_UNSUPPORTED" => service_error(ServiceError::Unsupported),
        "CONNECTOR_REFUSED" => service_error(ServiceError::Refused),
        "CONNECTOR_ADDRESS_REFUSED" => service_error(ServiceError::AddressRefused),
        "TARGET_CHANGED" => {
            "Aplikasi atau jendelanya berubah, tertutup, atau tidak ditemukan. Buka aplikasinya, lalu mulai lagi."
        }
        "TARGET_BLOCKED" => "Aplikasi atau tombol itu tidak dapat diotomasi.",
        "PRESENCE_REQUIRED" => {
            "Bukti kehadiran untuk pekerjaan ini tidak cocok atau sudah lewat, jadi tidak ada yang dilanjutkan. Tinjau dan \
             mulai lagi."
        }
        "PROVIDER_REJECTED" => {
            "Provider menolak bentuk permintaannya. Model ini mungkin tidak menerima teks biasa."
        }
        "PROVIDER_BUSY" => "Provider sedang gangguan. Coba lagi nanti.",
        "MODEL_REFUSED" => "Model menolak menjawab permintaan ini.",
        "OUTPUT_LIMIT" if !is_cloud => {
            "Jawabannya terpotong di batas keluaran model ini. Minta hasil yang lebih pendek."
        }
        "OUTPUT_LIMIT" => "Jawabannya terpotong di batas 8.192 token. Minta hasil yang lebih pendek.",
        "PROVIDER_INTERRUPTED" => "Sambungannya putus di tengah jawaban. Provider mungkin tetap menagihnya.",
        _ => "Pengerjaannya gagal. Jalankan lagi.",
    }
}

// Model lokal

/// Ukuran file dan disk, dalam satuan yang dipakai pengelola file dan Hugging Face.
pub fn storage(bytes: u64) -> String {
    sized(bytes, 1_000)
}

fn kilobytes(bytes: u64) -> String {
    if bytes < 1_000_000 { format!("{} KB", bytes.div_ceil(1_000)) } else { storage(bytes) }
}

/// Memori, dalam satuan yang dipakai spesifikasi perangkat: 8 GB berarti 8 × 1.024³ byte.
pub fn memory(bytes: u64) -> String {
    sized(bytes, 1_024)
}

fn sized(bytes: u64, step: u64) -> String {
    let (megabyte, gigabyte) = (step * step, step * step * step);
    if bytes < gigabyte {
        return format!("{} MB", bytes.div_ceil(megabyte));
    }
    let tenths = (u128::from(bytes) * 10 + u128::from(gigabyte) / 2) / u128::from(gigabyte);
    let (whole, rest) = (tenths / 10, tenths % 10);
    if rest == 0 { format!("{whole} GB") } else { format!("{whole},{rest} GB") }
}

pub fn fit(fit: &Fit) -> Notice {
    let (tone, text) = match fit.level {
        Level::Recommended => (Tone::Good, "Cocok"),
        Level::Adjust => (Tone::Attention, "Perlu penyesuaian"),
        Level::NotCompatible => (Tone::Danger, "Terlalu besar"),
        Level::Unknown => (Tone::Info, "Belum diketahui"),
    };
    Notice::new(tone, text)
}

/// Kemampuan menurut kartu model resminya, bukan yang sudah dibuktikan COSMUS.
pub fn skills(skills: &[Skill]) -> String {
    let names = skills.iter().map(|skill| match skill {
        Skill::Reasoning => "penalaran",
        Skill::ComputerUse => "penggunaan komputer",
    });
    format!("Kemampuan menurut kartu modelnya: {}.", names.collect::<Vec<_>>().join(" dan "))
}

/// Mengapa sebuah model dinilai begitu, dengan angkanya.
pub fn fit_reason(reason: &Reason) -> String {
    match *reason {
        Reason::Fits { needed, available } => {
            format!("Perkiraan memorinya {}, dan {} sedang tersedia.", memory(needed), memory(available))
        }
        Reason::CloseApps { needed, available } => format!(
            "Perkiraan memorinya {}, sedangkan yang tersedia {}. Tutup beberapa aplikasi sebelum memakainya.",
            memory(needed),
            memory(available)
        ),
        Reason::SmallerContext { tokens } => format!(
            "Konteksnya dikecilkan menjadi {} token supaya muat di memori.",
            number(i64::from(tokens))
        ),
        Reason::TooLarge { needed, usable } => format!(
            "Perkiraan memorinya {}, sedangkan perangkat ini hanya bisa menyediakan {}.",
            memory(needed),
            memory(usable)
        ),
        Reason::Disk { needed, free } => format!(
            "Perlu {} ruang disk termasuk sisa untuk OS, sedangkan yang kosong {}.",
            storage(needed),
            storage(free)
        ),
        Reason::DeviceUnknown => {
            "Memori atau disk perangkat ini tidak bisa dibaca, jadi kecocokannya tidak ditebak.".into()
        }
    }
}

/// Keadaan satu unduhan atau impor. `can_download` berarti SSO-AUTH baru saja membenarkan sesinya.
pub fn transfer(moving: &Moving, can_download: bool) -> Notice {
    let is_import = matches!(moving.transfer.source, TransferSource::Import(_));
    let (tone, text) = match moving.transfer.state {
        TransferState::Queued if !is_import && !can_download => {
            (Tone::Attention, either("Menunggu koneksi ke SSO-AUTH", "Menunggu koneksi internet"))
        }
        TransferState::Queued => (Tone::Info, "Menunggu giliran"),
        TransferState::Running if is_import => (Tone::Good, "Menyalin"),
        TransferState::Running => (Tone::Good, "Mengunduh"),
        TransferState::Paused => (Tone::Info, "Dijeda"),
        TransferState::Verifying => (Tone::Good, "Memeriksa isinya"),
        TransferState::Ready => (Tone::Good, "Terpasang"),
        TransferState::Cancelled => (Tone::Info, "Dibatalkan"),
        TransferState::Failed => (Tone::Danger, "Gagal"),
    };
    Notice::new(tone, text)
}

/// Mengapa sebuah model tidak bisa diunduh, disalin, atau dipasang.
pub fn transfer_error(code: &str) -> &'static str {
    match code {
        "MODEL_FILE_INVALID" => "File ini bukan model GGUF yang utuh, jadi tidak dipasang.",
        "MODEL_SHARDED" => {
            "Model ini terbagi menjadi beberapa file. COSMUS hanya menerima GGUF dalam satu file."
        }
        "MODEL_HASH_MISMATCH" => "Isi filenya berbeda dari yang seharusnya, jadi dibuang. Ulangi dari awal.",
        "MODEL_GATED" => {
            "Hugging Face meminta persetujuan untuk model ini, dan COSMUS tidak menyimpan akun Hugging Face. Unduh lewat \
             browser, lalu impor filenya."
        }
        "MODEL_SOURCE_CHANGED" => {
            "File di Hugging Face sudah berubah atau tidak ada lagi, jadi tidak dipakai. Perbarui COSMUS, atau pilih \
             model lain."
        }
        "DOWNLOAD_INTERRUPTED" => {
            "Unduhannya terputus. Yang sudah diterima masih tersimpan, jadi bisa dilanjutkan."
        }
        "NETWORK_DISABLED" => "COSMUS sedang dipaksa offline, jadi tidak ada yang diunduh.",
        "INSUFFICIENT_DISK" => {
            "Ruang disk tidak cukup. Kosongkan sebesar modelnya ditambah 1 GB, lalu coba lagi."
        }
        "MEMORY_LIMIT" => "Model ini terlalu besar untuk memori perangkat ini.",
        "STORAGE_UNAVAILABLE" => {
            "File modelnya tidak bisa ditulis atau dihapus. Periksa disknya, lalu coba lagi."
        }
        "MODEL_TRANSFER_EXISTS" => "Model dengan nama ini sedang dipindahkan. Tunggu sampai selesai.",
        "INTERRUPTED" => "COSMUS tertutup sebelum filenya selesai disalin. Pilih lagi filenya.",
        _ => "Pemindahannya gagal. Coba lagi.",
    }
}

/// Hasil uji load sebuah model, atau yang menghalanginya.
pub fn load_check(installed: &Installed) -> Notice {
    if installed.is_checking {
        return Notice::new(
            Tone::Info,
            "Sedang diuji. Isi filenya diperiksa, lalu modelnya dimuat ke memori.",
        );
    }
    if !installed.is_present {
        return Notice::new(Tone::Danger, run_error("MODEL_FILE_MISSING", Route::Gguf));
    }
    match installed.model.check.as_ref().map(|check| (check, &check.result)) {
        None => Notice::new(Tone::Attention, "Belum diuji, jadi belum bisa dipilih untuk tugas."),
        Some((check, _)) if check.runtime_build != RUNTIME_BUILD => {
            Notice::new(Tone::Attention, "Runtime-nya sudah diperbarui. Uji lagi sebelum dipakai.")
        }
        Some((_, Err(code))) => Notice::new(Tone::Danger, run_error(code, Route::Gguf)),
        Some((check, Ok(load_ms))) => {
            let tenths = load_ms.div_ceil(100);
            let text = format!(
                "Siap dipakai. Dimuat dalam {},{} detik dengan konteks {} token.",
                tenths / 10,
                tenths % 10,
                number(i64::from(check.context))
            );
            Notice::new(Tone::Good, text)
        }
    }
}

// Model cloud

pub const fn provider(provider: Provider) -> &'static str {
    match provider {
        Provider::OpenAi => "OpenAI",
        Provider::Anthropic => "Claude",
        Provider::Gemini => "Gemini",
        Provider::DeepSeek => "DeepSeek",
        Provider::QwenCloud => "Qwen Cloud",
        Provider::Compatible => "Kompatibel OpenAI",
    }
}

/// Nama tujuan yang tampil. Layanan yang kompatibel disebut dengan hostnya, karena itulah yang menerima isinya.
pub fn service(known: Provider, base: Option<&BaseUrl>) -> String {
    base.map_or_else(|| provider(known).into(), |base| base.host().to_owned())
}

/// Tujuan beserta hostnya, untuk kalimat persetujuan. Hostnya ditulis utuh supaya bisa diperiksa.
pub fn place(known: Provider, region: Option<Region>, base: Option<&BaseUrl>) -> String {
    let host = base.map_or_else(|| known.host(region).unwrap_or_default(), |base| base.host().to_owned());
    format!("{} ({host})", provider(known))
}

pub fn address_error(error: AddressError) -> String {
    match error {
        AddressError::NotHttps => "Alamat dasar harus diawali https://.".into(),
        AddressError::NotPublic => {
            "Alamat dasar harus memakai nama domain publik. Server di perangkat ini atau di jaringan lokal tidak \
             bisa dipakai. Untuk model di perangkat ini, buka Model AI."
                .into()
        }
        AddressError::Malformed => {
            "Bentuk alamat dasar itu tidak bisa dipakai. Isi sampai /v1 saja, tanpa tanda tanya, spasi, atau kunci."
                .into()
        }
        AddressError::Known(known) => {
            let name = provider(known);
            format!("Alamat itu milik {name}. Pilih {name} di daftar provider, lalu pakai kunci yang sama.")
        }
    }
}

pub const fn region(region: Region) -> &'static str {
    match region {
        Region::Singapore => "Singapura",
        Region::Beijing => "Beijing",
        Region::Frankfurt => "Frankfurt",
        Region::HongKong => "Hong Kong",
        Region::Tokyo => "Tokyo",
        Region::Virginia => "Virginia",
    }
}

/// Contoh per Desember 2026. Daftar lengkapnya ada di provider.
pub const fn model_example(provider: Provider) -> &'static str {
    match provider {
        Provider::OpenAi => "Contohnya gpt-6.1-terra. Salin persis dari daftar model OpenAI.",
        Provider::Anthropic => "Contohnya claude-opus-5-6. Salin persis dari daftar model Claude.",
        Provider::Gemini => "Contohnya gemini-3.8-flash. Salin persis dari daftar model Gemini.",
        Provider::DeepSeek => "Contohnya deepseek-flash. Salin persis dari daftar model DeepSeek.",
        Provider::QwenCloud => "Contohnya qwen4-max. Salin persis dari daftar model Qwen Cloud.",
        Provider::Compatible => {
            "Contohnya openai/gpt-oss-120b. Salin persis dari daftar model di layanan itu."
        }
    }
}

/// Tempat membuat kunci API-nya, menurut dokumentasi resminya pada 28 Desember 2026.
pub const fn key_source(provider: Provider) -> &'static str {
    match provider {
        Provider::OpenAi => {
            "Belum punya kunci? Buat di platform.openai.com/api-keys. Pemakaian API ditagih terpisah dari langganan \
             ChatGPT."
        }
        Provider::Anthropic => {
            "Belum punya kunci? Buka platform.claude.com/keys/api-keys, lalu tekan Create key. Pemakaian API ditagih \
             terpisah dari langganan Claude."
        }
        Provider::Gemini => "Belum punya kunci? Buka aistudio.google.com/apikey, lalu tekan Create API key.",
        Provider::DeepSeek => "Belum punya kunci? Buat di platform.deepseek.com/api_keys.",
        Provider::QwenCloud => {
            "Belum punya kunci? Buka home.qwencloud.com/api-keys, pilih region yang sama dengan di atas, lalu tekan \
             Create API key."
        }
        Provider::Compatible => "Kunci dan alamatnya diberikan oleh layanan yang Anda pakai.",
    }
}

/// Yang perlu diketahui sebelum memakai kuncinya.
pub const fn provider_note(provider: Provider) -> Option<&'static str> {
    match provider {
        Provider::Gemini => Some(
            "Menurut ketentuan Gemini API, isi yang dikirim dengan kunci tingkat gratis bisa dipakai Google untuk \
             mengembangkan produknya dan dibaca peninjau manusia. Untuk isi yang rahasia, pakai kunci berbayar.",
        ),
        Provider::QwenCloud => Some(
            "Kunci Qwen Cloud hanya berlaku di region tempat kunci itu dibuat, dan isinya diproses di region itu.",
        ),
        Provider::Compatible => Some(
            "Kunci dan isi yang Anda setujui dikirim ke alamat ini. Pakai hanya layanan yang Anda percaya, dan \
             periksa ejaan alamatnya.",
        ),
        Provider::OpenAi | Provider::Anthropic | Provider::DeepSeek => None,
    }
}

/// `Claude · claude-opus-5-6`, atau nama model lokalnya.
pub fn connection(model: &ModelProfile) -> String {
    let Some(cloud) = &model.cloud else { return model.title.clone() };
    let name = format!("{} · {}", service(cloud.provider, cloud.base.as_ref()), model.model_ref);
    cloud.region.map(|known| format!("{name} · {}", region(known))).unwrap_or(name)
}

/// Model yang menjawab satu panggilan. `models` memuat nama model lokal yang pernah dipakai.
pub fn model_of(call: &Call, models: &[ModelProfile]) -> String {
    match Provider::parse(&call.provider_key) {
        Some(known) => {
            let base = BaseUrl::parse(&call.scope).ok().filter(|_| known == Provider::Compatible);
            format!("{} · {}", service(known, base.as_ref()), call.model_ref)
        }
        None if call.scope == SIMULATION => format!("{} · Simulasi", call.model_ref),
        None => {
            let known = models.iter().find(|model| model.model_ref == call.model_ref);
            known.map_or_else(|| "Model lokal".into(), |model| model.title.clone())
        }
    }
}

/// Pemakaian satu run. `None` berarti aturan lokal, yang tidak memakai model.
pub fn usage(call: Option<&Call>) -> String {
    let Some(call) = call else { return "0 token".into() };
    match (call.usage_state, call.input, call.output) {
        (UsageState::Reported, Some(input), Some(output)) => {
            format!("{} masuk + {} keluar", number(input), number(output))
        }
        (UsageState::Unknown, ..) => "Tidak diketahui".into(),
        _ => "Belum dilaporkan".into(),
    }
}

pub fn count(count: usize) -> String {
    number(i64::try_from(count).unwrap_or(i64::MAX))
}

// Inbox

pub const fn source(key: SourceKey) -> &'static str {
    match key {
        SourceKey::Cosmus => "Ruang kerja ini",
        SourceKey::Calendar => "Kalender",
        SourceKey::Reminders => "Pengingat",
        SourceKey::OtherApps => "Aplikasi lain",
    }
}

/// Apa yang diambil dari sebuah sumber, atau mengapa tidak bisa.
pub const fn source_about(key: SourceKey) -> &'static str {
    match key {
        SourceKey::Cosmus => {
            "Hasil yang siap ditinjau, tugas yang gagal, dan run workflow yang menunggu Anda. Sumber ini tidak \
             memerlukan izin perangkat."
        }
        SourceKey::Calendar => {
            "Acara yang dimulai dalam 10 menit. COSMUS membaca judul dan waktunya di perangkat ini, dan tidak \
             mengirimnya ke mana pun."
        }
        SourceKey::Reminders => {
            "Pengingat yang jatuh tempo dalam 24 jam terakhir dan belum selesai. COSMUS membaca judul dan waktunya di \
             perangkat ini, dan tidak mengirimnya ke mana pun."
        }
        SourceKey::OtherApps if cfg!(target_os = "macos") => {
            "macOS tidak menyediakan cara resmi untuk membaca notifikasi milik aplikasi lain, jadi COSMUS tidak \
             mencobanya."
        }
        SourceKey::OtherApps => {
            "Membaca notifikasi milik aplikasi lain belum terbukti aman di sistem operasi ini, jadi belum ditawarkan."
        }
    }
}

pub fn source_state(state: SourceState, access: AgendaAccess) -> Notice {
    let (tone, text) = match (state, access) {
        (SourceState::Unsupported, _) | (_, AgendaAccess::Unsupported) => {
            (Tone::Info, "Sumber belum didukung")
        }
        (_, AgendaAccess::NotAsked | AgendaAccess::Refused) => (Tone::Attention, "Izin diperlukan"),
        (SourceState::PermissionRequired, AgendaAccess::Granted) => {
            (Tone::Attention, "Berhenti karena izinnya sempat dicabut")
        }
        (SourceState::Active, AgendaAccess::Granted) => (Tone::Good, "Menyala"),
        (SourceState::Disabled, AgendaAccess::Granted) => (Tone::Info, "Mati"),
    };
    Notice::new(tone, text)
}

/// Yang harus dilakukan supaya sumbernya bisa dinyalakan. `None` bila tidak ada.
pub fn source_help(key: SourceKey, access: AgendaAccess) -> Option<String> {
    if key == SourceKey::OtherApps {
        return None;
    }
    let name = source(key);
    Some(match access {
        AgendaAccess::Granted => return None,
        AgendaAccess::NotAsked => format!(
            "macOS akan menanyakan izin {name}. COSMUS hanya membacanya, tidak pernah mengubah isinya, dan sumber ini \
             tetap mati sampai Anda menyalakannya sesudah itu."
        ),
        AgendaAccess::Refused => format!(
            "macOS menolak aksesnya. Izinkan COSMUS di Pengaturan Sistem, bagian Privasi & Keamanan, lalu {name}."
        ),
        AgendaAccess::Unsupported if cfg!(target_os = "macos") => format!(
            "Izin {name} hanya bisa diminta oleh COSMUS.app, dan yang sedang berjalan bukan aplikasi itu. Tutup \
             COSMUS, lalu buka dari COSMUS.app."
        ),
        AgendaAccess::Unsupported => format!("{name} baru bisa dibaca di macOS."),
    })
}

/// Kalimat COSMUS untuk sebuah notifikasi. Isi notifikasinya tidak ikut menyusunnya.
pub const fn category(category: Category) -> &'static str {
    match category {
        Category::ReviewReady => "Hasil siap ditinjau",
        Category::TaskFailed => "Tugas gagal",
        Category::ApprovalWaiting => "Run menunggu persetujuan",
        Category::ConfirmationNeeded => "Run perlu verifikasi",
        Category::FlowStopped => "Run berhenti",
        Category::FlowDone => "Run selesai",
        Category::EventSoon => "Acara segera dimulai",
        Category::ReminderDue => "Pengingat jatuh tempo",
        Category::VigilMet => "Pantauan terpenuhi",
        Category::VigilEnded => "Pantauan berakhir sebelum terpenuhi",
    }
}

pub const fn hours(hours: Hours) -> &'static str {
    match hours {
        Hours::Any => "Kapan saja",
        Hours::Day => "Pukul 08.00 sampai 17.00",
        Hours::Outside => "Di luar pukul 08.00 sampai 17.00",
    }
}

pub const fn priority(priority: Priority) -> &'static str {
    match priority {
        Priority::Quiet => "Tenang",
        Priority::Normal => "Biasa",
        Priority::Important => "Penting",
    }
}

pub fn notice_state(state: NoticeState) -> Notice {
    match state {
        NoticeState::Unread => Notice::new(Tone::Attention, "Belum dibaca"),
        NoticeState::Read => Notice::new(Tone::Info, "Dibaca"),
        NoticeState::Dismissed => Notice::new(Tone::Info, "Diabaikan"),
    }
}

/// Syarat sebuah aturan, seperti saat aturannya bekerja.
pub fn cause(key: SourceKey, filter: &RuleFilter) -> String {
    let categories: Vec<_> = filter.categories.iter().map(|chosen| category(*chosen)).collect();
    format!("{} · {} · {}", source(key), categories.join(", "), hours(filter.hours))
}

/// Yang dihasilkan sebuah aturan untuk satu notifikasi.
pub fn match_end(found: &RuleMatch) -> Notice {
    let (tone, text) = match found.end {
        MatchEnd::Marked => (Tone::Info, "Prioritasnya diubah".into()),
        MatchEnd::Drafted => (Tone::Good, "Draf tugas dibuat".into()),
        MatchEnd::Proposed if found.made.is_some() => (Tone::Good, "Usulannya sudah diajukan".into()),
        MatchEnd::Proposed => (Tone::Attention, "Usulan menunggu Anda".into()),
        MatchEnd::Relayed => (Tone::Good, "Kabarnya diantrekan ke Telegram".into()),
        MatchEnd::Cooling => (Tone::Info, "Ditahan jeda aturan ini".into()),
        MatchEnd::OverQuota => {
            (Tone::Attention, format!("Ditahan batas {EFFECTS_PER_DAY} draf, usulan, dan kabar per hari"))
        }
        MatchEnd::Stale => (
            Tone::Attention,
            "Tujuannya sudah tidak berlaku: proyek, versi workflow, atau laporan Telegram".into(),
        ),
    };
    Notice::new(tone, text)
}

/// Yang tidak pernah sampai ke Inbox. Hanya jumlahnya yang diketahui.
pub fn discarded(discarded: Discarded) -> Option<String> {
    let Discarded { sensitive, over_limit } = discarded;
    let sensitive = (sensitive > 0).then(|| {
        format!(
            "{} notifikasi dibuang karena memuat kode, kata sandi, atau tautan masuk. Isinya tidak disimpan.",
            count(sensitive)
        )
    });
    let over_limit = (over_limit > 0).then(|| {
        format!(
            "{} notifikasi melewati batas {RECEIVED_PER_DAY} per sumber dalam 24 jam, jadi tidak disimpan.",
            count(over_limit)
        )
    });
    let sentences: Vec<_> = sensitive.into_iter().chain(over_limit).collect();
    (!sentences.is_empty()).then(|| format!("Sejak ruang kerja ini dibuka: {}", sentences.join(" ")))
}

const fn rule_error(error: RuleError) -> &'static str {
    match error {
        RuleError::NoCategory => "Pilih paling sedikit satu kategori.",
        RuleError::WrongCategory => "Kategori itu tidak pernah datang dari sumber ini. Pilih yang lain.",
        RuleError::Retention => "Masa simpan notifikasi harus 1 sampai 90 hari.",
        RuleError::Unreadable => "Pilihan yang tersimpan tidak bisa dibaca. Simpan ulang pilihannya.",
    }
}

/// `1.234.567`
pub fn number(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut text = if value < 0 { "-".to_owned() } else { String::new() };
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            text.push('.');
        }
        text.push(digit);
    }
    text
}

/// `14.05.32` menurut zona waktu perangkat.
pub fn time(at_ms: i64) -> String {
    let at = DateTime::from_timestamp_millis(at_ms).map(|at| at.with_timezone(&Local));
    at.map_or_else(|| "-".into(), |at| at.format("%H.%M.%S").to_string())
}

const MONTHS: [&str; 12] =
    ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des"];

/// `25 Des 2026, 14.05` menurut zona waktu perangkat.
pub fn when(at_ms: i64) -> String {
    let Some(at) = DateTime::from_timestamp_millis(at_ms).map(|at| at.with_timezone(&Local)) else {
        return "-".into();
    };
    format!(
        "{} {} {}, {:02}.{:02}",
        at.day(),
        MONTHS[at.month0() as usize],
        at.year(),
        at.hour(),
        at.minute()
    )
}

/// `Baru saja`, `5 menit lalu`, atau `3 jam lalu`. Yang lebih lama dari sehari memakai tanggalnya.
pub fn ago(at_ms: i64, now_ms: i64) -> String {
    const MINUTE_MS: i64 = 60_000;
    match now_ms - at_ms {
        ..MINUTE_MS => "Baru saja".into(),
        past if past < HOUR_MS => format!("{} menit lalu", past / MINUTE_MS),
        past if past < DAY_MS => format!("{} jam lalu", past / HOUR_MS),
        _ => when(at_ms),
    }
}

/// `2026-12-05` menjadi `5 Des 2026`. Yang bentuknya lain dikembalikan apa adanya.
pub fn day(date: &str) -> String {
    let mut parts = date.splitn(3, '-').map(str::parse::<usize>);
    let (Some(Ok(year)), Some(Ok(month)), Some(Ok(day))) = (parts.next(), parts.next(), parts.next()) else {
        return date.to_owned();
    };
    let month = month.checked_sub(1).and_then(|month| MONTHS.get(month));
    month.map_or_else(|| date.to_owned(), |month| format!("{day} {month} {year}"))
}

// Jadwal

/// Senin sampai Minggu, seperti nomor harinya di sebuah jadwal.
pub const DAYS: [&str; 7] = ["Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu", "Minggu"];
pub const SHORT_MONTHS: &str = "Bulan yang lebih pendek memakai hari terakhirnya.";

pub const fn task_priority(priority: rules::Priority) -> &'static str {
    match priority {
        rules::Priority::High => "Tinggi",
        rules::Priority::Normal => "Biasa",
        rules::Priority::Low => "Rendah",
    }
}

/// `Setiap Senin dan Jumat pukul 07.30 (Asia/Tokyo)`
pub fn timing(timing: &Timing) -> String {
    let when = match timing.repeat() {
        Repeat::Once(date) => format!("Sekali, {}", day(&date.to_string())),
        Repeat::Daily => "Setiap hari".into(),
        Repeat::Weekly(days) => {
            let index = |day: &i8| usize::try_from(*day - 1).ok();
            let names: Vec<_> = days.iter().filter_map(|day| DAYS.get(index(day)?).copied()).collect();
            match names.split_last() {
                Some((last, [])) => format!("Setiap {last}"),
                Some((last, rest)) => format!("Setiap {} dan {last}", rest.join(", ")),
                None => String::new(),
            }
        }
        Repeat::Monthly(day) => format!("Setiap tanggal {day}"),
    };
    format!("{when} pukul {} ({})", timing.clock().replace(':', "."), timing.zone())
}

/// Warnanya mengikuti yang terakhir terjadi, dan kalimatnya ada di [`fire`].
pub fn schedule_state(schedule: &Schedule) -> Notice {
    let went_well = schedule.fires.first().is_none_or(|fire| fire.code.is_none());
    let tone = if went_well { Tone::Good } else { Tone::Attention };
    match (schedule.state, schedule.next_due_ms) {
        (ScheduleState::Active, Some(at_ms)) => Notice::new(tone, format!("Berikutnya {}", when(at_ms))),
        (ScheduleState::Paused, _) => Notice::new(Tone::Info, "Dijeda"),
        _ => Notice::new(if went_well { Tone::Info } else { tone }, "Selesai, tidak ada waktu berikutnya"),
    }
}

/// Yang terjadi pada satu saat sebuah jadwal, dengan alasannya bila tidak dikerjakan.
pub fn fire(fire: &Fire, schedule: &Schedule, flows: &[Flow]) -> String {
    let why = fire.code.as_deref().map(|code| schedule_error(code, &schedule.work)).unwrap_or_default();
    let said = match fire.outcome {
        FireOutcome::Proposed => {
            let flow = flows.iter().find(|flow| Some(&flow.id) == fire.flow_id.as_ref());
            match flow.map(|flow| flow.status) {
                Some(FlowStatus::PendingApproval) => "Run menunggu persetujuan Anda.".into(),
                Some(status) => format!("Run diajukan · {}", flow_status(status).text),
                None => "Run diajukan.".into(),
            }
        }
        FireOutcome::Started => "Dikerjakan di perangkat ini.".into(),
        FireOutcome::Drafted => format!("Tugasnya disiapkan, belum dikerjakan: {why}"),
        FireOutcome::Missed => format!("Terlewat: {why}"),
        FireOutcome::Skipped => format!("Dilewati: {why}"),
        FireOutcome::Failed => format!("Gagal: {why}"),
    };
    if fire.earlier == 0 {
        return said;
    }
    format!("{said} {} waktu sebelumnya tidak dikerjakan.", number(fire.earlier))
}

/// Kode dari `docs/04-api-contract.md` untuk satu saat yang tidak dikerjakan.
pub fn schedule_error(code: &str, work: &Planned) -> String {
    let is_task = matches!(work, Planned::Task(_));
    let text = match code {
        "late" => "COSMUS tertutup, perangkatnya tidur, atau sesinya tidak berlaku saat itu.",
        "still_waiting" => "yang sebelumnya masih menunggu Anda.",
        "stopped" => "otomasi sedang dihentikan orang.",
        "no_local_model" => "belum ada model di perangkat ini.",
        "timing_unreadable" => "zona waktunya tidak dikenal lagi.",
        "FORBIDDEN" => "akses pembuatnya tidak lagi mengizinkannya.",
        "INVALID_INPUT" if is_task => "agen atau cuplikan dokumennya sudah tidak ada. Ubah jadwalnya.",
        "INVALID_INPUT" => {
            "workflow-nya berubah, jadi jawaban di jadwal ini tidak cocok lagi. Ubah jadwalnya."
        }
        "NOT_FOUND" => "yang dijadwalkan sudah diarsipkan atau dihapus.",
        "INVALID_STATE" if is_task => "tugasnya belum bisa dijalankan, atau antreannya penuh.",
        "INVALID_STATE" => "workflow-nya belum punya versi yang aktif.",
        "DISK_FULL" => "ruang disk perangkat ini habis.",
        code => return format!("belum bisa dikerjakan ({code})."),
    };
    text.into()
}

// Telegram

const fn bot_error(error: BotError) -> &'static str {
    match error {
        BotError::InvalidToken => {
            "Token bot tidak dikenal. Salin seluruhnya dari @BotFather, dengan angka di depan dan titik duanya."
        }
        BotError::Refused => {
            "Telegram menolak token ini. Minta token baru ke @BotFather, lalu hubungkan lagi."
        }
        BotError::Offline => "Jaringan dimatikan untuk COSMUS, jadi Telegram tidak bisa dihubungi.",
        BotError::Unreachable => "Telegram tidak bisa dihubungi. Periksa koneksi internet, lalu ulangi.",
        BotError::Busy => "Telegram meminta menunggu. Coba lagi beberapa saat lagi.",
        BotError::Broken => "Jawaban Telegram tidak dikenal, jadi tidak dipakai. Coba lagi nanti.",
    }
}

pub fn bot_state(bot: &BotLink, reach: Reach) -> Notice {
    match (bot.blocked, bot.state) {
        (Some(BlockReason::Token), _) => {
            Notice::new(Tone::Danger, "Bot Telegram berhenti: tokennya tidak berlaku lagi")
        }
        (Some(BlockReason::Conflict), _) => {
            Notice::new(Tone::Danger, "Bot Telegram berhenti: bot ini juga dibaca dari tempat lain")
        }
        (None, ConnectionState::Disabled) => {
            Notice::new(Tone::Attention, "Dipulihkan dari cadangan. Tokennya perlu dimasukkan lagi")
        }
        (None, ConnectionState::Active) => match reach {
            Reach::Untried => Notice::new(Tone::Info, "Menyambungkan…"),
            Reach::Connected => Notice::new(Tone::Good, "Tersambung"),
            Reach::Unreachable => {
                Notice::new(Tone::Attention, "Telegram belum bisa dihubungi. COSMUS mencobanya lagi sendiri")
            }
        },
        (None, _) => Notice::new(Tone::Attention, "Belum ada chat yang dipasangkan"),
    }
}

/// Yang perlu dilakukan pemiliknya setelah botnya berhenti sendiri.
pub const fn bot_help(reason: BlockReason) -> &'static str {
    match reason {
        BlockReason::Token => {
            "Telegram menolak tokennya, atau tokennya tidak ada lagi di penyimpanan kunci. Minta token baru ke \
             @BotFather, lalu masukkan di bawah. Chat yang sudah dipasangkan tetap berlaku."
        }
        BlockReason::Conflict => {
            "Program lain membaca pesan bot ini dengan token yang sama. Bila itu bukan program Anda, tokennya \
             diketahui orang lain: kirim /revoke ke @BotFather, lalu masukkan token barunya di bawah. Bila itu \
             program Anda sendiri, hentikan dulu, lalu nyalakan lagi di sini."
        }
    }
}

/// Jenis pesannya. Isinya sudah ada di chat.
pub const fn report(report: &Report) -> &'static str {
    match report {
        Report::Paired => "Pemberitahuan chat terpasang",
        Report::Test => "Pesan uji",
        Report::Help => "Jawaban /help",
        Report::Status { .. } => "Jawaban /status",
        Report::Daily { .. } => "Ringkasan harian",
        Report::Tasks { .. } => "Jawaban /tasks",
        Report::Approvals { .. } | Report::Waiting { .. } => "Jawaban /approvals",
        Report::ApprovalRequest { .. } => "Pertanyaan persetujuan",
        Report::Requested { .. } => "Jawaban /run",
        Report::Cancelled { .. } => "Jawaban /cancel",
        Report::Decided { .. } => "Hasil keputusan dari chat",
        Report::Refused { .. } => "Perintah yang ditolak",
        Report::Dropped { .. } => "Pemberitahuan pesan lama",
        Report::Notice { .. } => "Kabar dari kotak masuk",
        Report::Team { about } => match about {
            Team::Welcome => "Izin mengelola tim",
            Team::Refused { .. } => "Perintah yang ditolak",
            Team::Help => "Jawaban /help",
            Team::Agents => "Jawaban /agents",
            Team::Tasks => "Jawaban /tasks",
            Team::Task { .. } => "Kabar tugas",
            Team::Result { .. } => "Hasil kerja agen",
            Team::Held { .. } => "Pengumuman hasil",
            Team::Cloud(_) => "Pertanyaan kirim ke cloud",
            Team::Consent { .. } => "Pertanyaan persetujuan",
            Team::AtDesk { .. } | Team::Flow { .. } => "Kabar run",
            Team::Reply { .. } => "Kabar balasan",
            Team::Office { .. } => "Kabar kantor",
        },
    }
}

pub fn delivery(status: Delivery) -> Notice {
    let (tone, text) = match status {
        Delivery::Queued => (Tone::Info, "Menunggu dikirim"),
        Delivery::Sending => (Tone::Info, "Sedang dikirim"),
        Delivery::Sent => (Tone::Good, "Terkirim"),
        Delivery::Unknown => (Tone::Attention, "Belum pasti sampai"),
        Delivery::Failed => (Tone::Danger, "Gagal dikirim"),
        Delivery::Cancelled => (Tone::Info, "Tidak jadi dikirim"),
    };
    Notice::new(tone, text)
}

/// Tindakan di riwayat keamanan.
pub fn audit_action(action: &str) -> &str {
    match action {
        "project.create" => "Membuat proyek",
        "project.archive" => "Mengarsipkan proyek",
        "project.reopen" => "Membuka lagi proyek",
        "project.delete" => "Menghapus proyek",
        "task.create" => "Membuat tugas",
        "task.update" => "Mengubah tugas",
        "task.archive" => "Mengarsipkan tugas",
        "task.delete" => "Menghapus tugas",
        "run.start" => "Menjalankan tugas",
        "run.cancel" => "Membatalkan tugas",
        "run.succeeded" => "Pengerjaan selesai",
        "run.failed" => "Pengerjaan gagal",
        "run.cancelled" => "Pengerjaan dibatalkan",
        "run.interrupted" => "Pengerjaan terputus",
        "run.follow" => "Tugas mulai sendiri sesudah prasyaratnya",
        "schedule.create" => "Membuat jadwal",
        "schedule.change" => "Mengubah jadwal",
        "schedule.pause" => "Menjeda jadwal",
        "schedule.resume" => "Melanjutkan jadwal",
        "schedule.remove" => "Menghapus jadwal",
        "schedule.fire" => "Jadwal memakai waktunya",
        "task.review" => "Meninjau hasil",
        "document.import" => "Mengimpor dokumen",
        "document.learn" => "Menyimpan hasil sebagai pengetahuan",
        "knowledge.recall" => "Mengubah rujukan pengetahuan otomatis",
        "document.delete" => "Menghapus dokumen",
        "workspace.delete" => "Menghapus ruang kerja",
        "usage.conflict" => "Menolak laporan pemakaian yang berbeda",
        "usage.unusable" => "Mengabaikan laporan pemakaian yang tidak cocok",
        "model.connect" => "Menghubungkan model cloud",
        "model.disconnect" => "Memutuskan model cloud",
        "model.check" => "Memeriksa model cloud",
        "model.price" => "Mengubah harga model cloud",
        "cost.limit" => "Mengubah batas biaya model cloud",
        "cloud.allow" => "Mengizinkan model cloud",
        "cloud.forbid" => "Melarang model cloud",
        "cloud.send" => "Mengirim ke model cloud",
        "run.preview" => "Meninjau pengiriman ke model cloud",
        "model.download" => "Mengunduh model",
        "model.import" => "Mengimpor model",
        "model.pause" => "Menjeda unduhan model",
        "model.resume" => "Melanjutkan unduhan model",
        "model.cancel" => "Membatalkan pemindahan model",
        "model.load_check" => "Menguji load model",
        "model.remove" => "Menghapus model",
        "model.unload" => "Melepas model dari memori",
        "pilot.consent" => "Memutuskan syarat uji coba",
        "pilot.license_activated" => "Mengaktifkan lisensi uji coba",
        "pilot.license_ended" => "Lisensi uji coba berakhir dan dihapus",
        "pilot.work_exported" => "Mengekspor data kerja uji coba",
        "pilot.work_erased" => "Menghapus data kerja uji coba",
        "backup.export" => "Membuat cadangan",
        "backup.decline" => "Memilih tanpa cadangan",
        "workspace.restored" => "Memulihkan dari cadangan",
        "workspace.older_accepted" => "Membuka data yang lebih lama",
        "workspace.key_recovered" => "Memulihkan kunci dari cadangan",
        "workspace.found" => "Menemukan kembali ruang kerja",
        "registry.older_accepted" => "Memakai daftar ruang kerja yang lebih lama",
        "target.permission" => "Meminta izin OS untuk otomasi",
        "target.discover" => "Mencari aplikasi yang berjalan",
        "target.add" => "Mendaftarkan aplikasi",
        "target.enable" => "Mengizinkan otomasi aplikasi",
        "target.disable" => "Mencabut izin otomasi aplikasi",
        "target.inspect" => "Memeriksa isi jendela aplikasi",
        "task.plan" => "Menyiapkan rencana untuk sebuah aplikasi",
        "workflow.suggest" => "Menyimpan usulan model",
        "workflow.create" => "Membuat workflow",
        "workflow.save" => "Menyimpan versi workflow",
        "workflow.activate" => "Mengaktifkan versi workflow",
        "workflow.state" => "Menonaktifkan workflow",
        "flow.request" => "Mengajukan run workflow",
        "flow.cancel" => "Membatalkan run workflow",
        "flow.resolve" => "Memastikan hasil langkah",
        "flow.end" => "Mengakhiri run workflow",
        "film.set" | "film.on" | "film.off" => "Mengubah rekaman sesi Kendali AI",
        "film.remove" => "Menghapus rekaman sesi Kendali AI",
        "control.preview" => "Meninjau sesi Kendali AI",
        "control.start" => "Memulai sesi Kendali AI",
        "control.choose" => "AI memilih langkah di aplikasi",
        "control.allow" => "Mengizinkan langkah pilihan AI",
        "control.decline" => "Tidak mengizinkan langkah pilihan AI",
        "control.follow" => "Melanjutkan panduan AI",
        "control.step" => "Langkah pilihan AI berakhir",
        "guest.add" => "Menghubungkan agen coding",
        "guest.remove" => "Mencabut agen coding",
        "guest.decline" => "Menolak permintaan agen coding",
        "guest.hand_over" => "Menyerahkan tulisan di aplikasi ke agen coding",
        "connector.add" => "Menghubungkan connector",
        "connector.sign_in" => "Masuk ke connector lewat browser",
        "connector.read" => "Membaca daftar alat connector",
        "connector.tools" => "Memilih alat connector",
        "connector.remove" => "Melepas connector",
        "connector.preview" => "Meninjau pekerjaan dengan connector",
        "connector.start" => "Memulai pekerjaan dengan connector",
        "connector.choose" => "AI memilih panggilan connector",
        "connector.allow" => "Mengizinkan panggilan connector",
        "connector.decline" => "Tidak mengizinkan panggilan connector",
        "connector.dispatch" => "Mengirim panggilan ke connector",
        "connector.call" => "Panggilan connector berakhir",
        "vigil.places" => "Mencari jendela untuk dipantau",
        "vigil.preview" => "Meninjau pantauan layar",
        "vigil.start" => "Memulai pantauan layar",
        "vigil.stop" | "vigil.end" => "Mengakhiri pantauan layar",
        "approval.ask" => "Membuka persetujuan otomasi",
        "approval.approve" => "Menyetujui otomasi",
        "approval.reject" => "Menolak otomasi",
        "step.dispatch" => "Menjalankan langkah di aplikasi lain",
        "step.verified" => "Langkah selesai",
        "step.failed" => "Langkah gagal tanpa efek",
        "step.uncertain" => "Hasil langkah belum pasti",
        "step.denied" => "Langkah ditolak gerbang keamanan",
        "automation.release" => "Melepas penghentian otomasi",
        "source.permission" => "Meminta izin sumber notifikasi",
        "source.configure" => "Mengatur sumber notifikasi",
        "source.enable" => "Menyalakan sumber notifikasi",
        "source.disable" => "Mematikan sumber notifikasi",
        "source.suspend" => "Menghentikan sumber karena izinnya dicabut",
        "source.clear" => "Mengosongkan notifikasi tersimpan",
        "notification.mark" => "Menandai notifikasi",
        "rule.save" => "Menyimpan aturan kotak masuk",
        "rule.enable" => "Menyalakan aturan kotak masuk",
        "rule.disable" => "Mematikan aturan kotak masuk",
        "rule.remove" => "Menghapus aturan kotak masuk",
        "rule.draft" => "Aturan kotak masuk membuat draf tugas",
        "rule.propose" => "Aturan kotak masuk mengusulkan workflow",
        "rule.relay" => "Aturan kotak masuk mengabari lewat Telegram",
        "proposal.accept" => "Mengajukan usulan workflow",
        "telegram.connect" => "Menghubungkan bot Telegram",
        "telegram.disconnect" => "Memutuskan bot Telegram",
        "telegram.block" => "Bot Telegram berhenti sendiri",
        "telegram.unblock" => "Menyalakan lagi bot Telegram",
        "telegram.policy" => "Mengubah laporan Telegram",
        "telegram.test" => "Mengirim pesan uji Telegram",
        "telegram.resend" => "Mengirim ulang pesan Telegram",
        "telegram.pair" => "Memasangkan chat Telegram",
        "telegram.unpair" => "Melepas chat Telegram",
        "telegram.allow_approval" => "Mengizinkan chat menjawab run baca-saja",
        "telegram.allow_team" => "Mengizinkan chat mengelola tim",
        "telegram.forbid_team" => "Mencabut izin mengelola tim dari chat",
        "telegram.order" => "Menyimpan perintah dari Telegram",
        "telegram.task" => "Memberi tugas dari Telegram",
        "telegram.work" => "Memulai tugas dari Telegram",
        "telegram.review" => "Meninjau hasil dari Telegram",
        "telegram.press" => "Menekan tombol kerja di Telegram",
        "telegram.show_result" => "Mengirim isi hasil ke Telegram",
        "telegram.send_reply" => "Menekan Kirim untuk sebuah balasan",
        "task.delegate" => "Menugaskan agen lain dari sebuah hasil",
        "task.go_on" => "Mengerjakan isi hasil yang disetujui",
        "task.staff" => "Planner membagi tugas dari Telegram",
        "task.skip_check" => "Meneruskan hasil tanpa pemeriksaan QA",
        "task.read_first" => "Membaca aplikasi untuk sebuah tugas",
        "telegram.forbid_approval" => "Mencabut izin menjawab dari chat",
        "telegram.approvals" => "Meminta daftar persetujuan dari Telegram",
        "telegram.run" => "Mengajukan run dari Telegram",
        "telegram.cancel" => "Membatalkan run dari Telegram",
        "telegram.decide" => "Menjawab persetujuan dari Telegram",
        "agent.create" => "Menambah agen",
        "agent.update" => "Mengubah agen",
        "agent.pause" => "Menonaktifkan agen",
        "agent.resume" => "Mengaktifkan agen",
        "agent.dismiss" => "Mengeluarkan agen dari kantor",
        "role.create" => "Membuat peran agen",
        "role.update" => "Mengubah peran agen",
        "role.archive" => "Mengarsipkan peran agen",
        "history.export" => "Mengekspor riwayat aktivitas",
        "result.export" => "Menyimpan hasil ke file",
        other => other,
    }
}

pub fn pin_error(error: PinError) -> Notice {
    let (tone, text) = match error {
        PinError::Invalid => (Tone::Attention, "PIN harus 6 sampai 64 angka.".into()),
        PinError::NotSet => (Tone::Attention, "PIN belum dibuat. Buka kunci lewat browser.".into()),
        PinError::Wrong { left: 0 } | PinError::Disabled => {
            (Tone::Danger, "PIN dimatikan setelah lima kali salah. Buka kunci lewat browser.".into())
        }
        PinError::Wrong { left } => (Tone::Danger, format!("PIN salah. Sisa {left} percobaan.")),
        PinError::ProofRefused => {
            (Tone::Danger, "Verifikasi tidak berlaku untuk tindakan ini. Ulangi.".into())
        }
        PinError::VaultUnavailable => (Tone::Danger, VAULT.into()),
        PinError::Session(refusal) => (Tone::Danger, refusal_text(refusal).into()),
    };
    Notice::new(tone, text)
}

pub fn presence_error(error: PresenceError) -> Notice {
    match error {
        PresenceError::NotConfirmed => Notice::new(Tone::Attention, "Verifikasi dibatalkan atau gagal."),
        PresenceError::Unavailable | PresenceError::EmptyReason | PresenceError::UnsafeReason => {
            let text = either(
                "Verifikasi perangkat tidak tersedia. Buka kunci lewat browser.",
                "Verifikasi macOS tidak tersedia. Pasang password atau Touch ID di Pengaturan Sistem, lalu ulangi.",
            );
            Notice::new(Tone::Attention, text)
        }
    }
}

pub fn settings_error(error: &SettingsError) -> String {
    match error {
        SettingsError::Missing(name) => {
            format!("{name} belum diisi. Salin .env.example menjadi .env, lalu isi alamat SSO-AUTH dan client_id.")
        }
        SettingsError::InvalidIssuer => {
            "Alamat SSO-AUTH tidak sah. Tulis sama persis dengan APP_URL di SSO-AUTH, tanpa garis miring di akhir."
                .into()
        }
        SettingsError::NotEmbedded => "Paket aplikasi ini tidak lengkap. Pasang ulang dari sumber resmi.".into(),
        SettingsError::Invalid(name) => {
            format!("Nilai {name} di environment tidak bisa dipakai. Perbaiki atau hapus variabel itu, lalu buka lagi COSMUS.")
        }
        SettingsError::NoDataFolder => "Folder data pengguna tidak ditemukan di perangkat ini.".into(),
    }
}
