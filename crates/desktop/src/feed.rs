//! Potret keadaan untuk digambar. Layar hanya digambar ulang bila potretnya berubah.

use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

use cosmus_app_core::{
    AgendaAccess, AppError, AppService, Attention, Confirmation, DeviceSettings, DeviceState, Event, Guests,
    Guide, Load, LoginAttempt, OpenedWorkspace, Part, Readiness, SessionError, Shelf, SourceKey, Status,
    Tenant, Trouble, WorkspaceEntry,
};
use cosmus_presence::{Act, PresenceError, Proof, Reason};
use tokio::sync::watch;

use crate::text::{self, Notice};

const HOUR_MS: i64 = 3_600_000;

/// Bagian OS yang dipakai layar. Dipisahkan agar tes tidak memunculkan dialog sungguhan.
pub trait System: Send + Sync {
    fn can_confirm(&self) -> bool;
    /// Memblokir sampai pengguna menjawab dialog OS.
    fn confirm(&self, act: Act, reason: &Reason) -> Result<Proof, PresenceError>;
    fn is_locked(&self) -> bool;
    /// Lama sejak input terakhir di aplikasi mana pun. `None` bila tidak diketahui.
    fn idle(&self) -> Option<Duration>;
    /// Pengguna meminta OS mengurangi animasi.
    fn reduces_motion(&self) -> bool;
    /// Desktop boleh terlihat di belakang jendela.
    fn allows_transparency(&self) -> bool;
    /// Angka di ikon aplikasi. Nol menghapusnya. Dipanggil dari thread utama.
    fn set_badge(&self, count: usize);
    /// Suara peringatan pilihan pengguna di OS. Dipanggil dari thread utama.
    fn beep(&self);
    /// Membuka alamat di aplikasi bawaannya. `true` berarti OS menerimanya.
    #[cfg(feature = "pilot")]
    fn open_link(&self, address: &str) -> bool;
}

/// Adapter OS yang sebenarnya.
pub struct Native;

impl System for Native {
    fn can_confirm(&self) -> bool {
        cosmus_presence::is_available()
    }

    fn confirm(&self, act: Act, reason: &Reason) -> Result<Proof, PresenceError> {
        cosmus_presence::confirm(act, reason)
    }

    /// Baru macOS yang bisa menjawab. Di Windows dan Linux kunci tetap terjadi karena tidur dan 15 menit tanpa
    /// input, tetapi belum karena layar dikunci. Lihat `docs/10-platform-matrix.md`.
    fn is_locked(&self) -> bool {
        cfg!(target_os = "macos")
            && cosmus_platform_bridge::os_session() != cosmus_platform_bridge::OsSession::Interactive
    }

    fn idle(&self) -> Option<Duration> {
        cosmus_platform_bridge::user_idle()
    }

    fn reduces_motion(&self) -> bool {
        cosmus_platform_bridge::reduces_motion()
    }

    fn allows_transparency(&self) -> bool {
        cosmus_platform_bridge::allows_transparency()
    }

    fn set_badge(&self, count: usize) {
        cosmus_platform_bridge::set_badge(count);
    }

    fn beep(&self) {
        cosmus_platform_bridge::beep();
    }

    #[cfg(feature = "pilot")]
    fn open_link(&self, address: &str) -> bool {
        cosmus_platform_bridge::open_link(address)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub status: Status,
    /// Kosong selama terkunci, sehingga judul tidak pernah sampai ke layar kunci.
    pub tenants: Vec<Tenant>,
    pub workspaces: Vec<WorkspaceEntry>,
    pub opened: Option<OpenedWorkspace>,
    /// Hanya dibaca selama halaman Model AI terbuka.
    pub shelf: Option<Shelf>,
    /// Hanya dibaca selama Kantor terbuka.
    pub load: Option<Load>,
    pub unlock: Unlock,
    pub settings: DeviceSettings,
    pub reduces_motion: bool,
    pub is_glass: bool,
    pub has_seen_intro: bool,
    /// Persiapan wajib dan tur menu yang sudah selesai di perangkat ini.
    pub guide: Guide,
    pub automation: Automation,
    /// Tahap uji cobanya, terbaca juga selama terkunci dan sesudah berakhir.
    #[cfg(feature = "pilot")]
    pub pilot: cosmus_app_core::pilot::PilotStatus,
    /// Izin OS untuk tiap sumber notifikasi. Kosong selama tidak ada ruang kerja yang terbuka.
    pub source_access: HashMap<SourceKey, AgendaAccess>,
    /// Agen coding dan permintaannya. Kosong tanpa ruang kerja yang terbuka, atau bila bagiannya ditahan.
    pub guests: Option<Guests>,
    pub health: Health,
    /// Terbaca juga selama terkunci, karena isinya hanya jumlah.
    pub attention: Attention,
}

/// Pekerjaan latar yang pernah gagal, dan catatan kerja terakhir.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Health {
    pub troubles: BTreeMap<&'static str, Trouble>,
    pub events: Vec<Event>,
}

impl Snapshot {
    pub fn access_of(&self, key: SourceKey) -> AgendaAccess {
        self.source_access.get(&key).copied().unwrap_or(AgendaAccess::Unsupported)
    }
}

/// Keadaan otomasi perangkat. Terbaca pada semua keadaan sesi, karena menghentikannya juga selalu bisa.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Automation {
    pub is_stopped: bool,
    /// Orang yang menghentikannya. Selain itu, COSMUS terkunci atau baru dibuka.
    pub is_called_off: bool,
    pub readiness: Readiness,
}

/// Cara membuka kunci di perangkat ini. Login ulang lewat browser selalu tersedia.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unlock {
    System,
    Pin { left: u8 },
    BrowserOnly,
}

/// `Err` memuat kalimat untuk pengguna.
pub type Reading = Result<Snapshot, String>;

/// Membaca keadaan dan mengirimnya ke layar.
pub struct Feed {
    pub app: Arc<AppService>,
    pub system: Arc<dyn System>,
    readings: watch::Sender<Reading>,
    /// Nomor urut pembacaan yang terakhir dimulai, dan yang sedang tampil.
    started: AtomicU64,
    shown: AtomicU64,
    wants_shelf: AtomicBool,
    wants_load: AtomicBool,
}

/// Yang hanya dibaca selama halamannya terbuka.
#[derive(Clone, Copy, Default)]
struct Wants {
    shelf: bool,
    load: bool,
}

impl Feed {
    pub fn new(app: Arc<AppService>, system: Arc<dyn System>) -> Self {
        let readings = watch::Sender::new(read(&app, &*system, Wants::default()));
        Self {
            app,
            system,
            readings,
            started: AtomicU64::new(0),
            shown: AtomicU64::new(0),
            wants_shelf: AtomicBool::new(false),
            wants_load: AtomicBool::new(false),
        }
    }

    /// Memulai atau berhenti membaca perangkat dan modelnya. `true` bila baru dimulai.
    pub fn show_shelf(&self, wants: bool) -> bool {
        !self.wants_shelf.swap(wants, Ordering::AcqRel) && wants
    }

    /// Seperti [`Self::show_shelf`], untuk beban perangkat di Kantor.
    pub fn show_load(&self, wants: bool) -> bool {
        !self.wants_load.swap(wants, Ordering::AcqRel) && wants
    }

    pub fn subscribe(&self) -> watch::Receiver<Reading> {
        self.readings.subscribe()
    }

    pub fn latest(&self) -> Reading {
        self.readings.borrow().clone()
    }

    /// Boleh dipanggil bersamaan dari beberapa thread. Pembacaan yang dimulai lebih dulu tetapi selesai belakangan
    /// dibuang, supaya layar tidak kembali ke isi yang lama. Yang menggantikannya dimulai sesudahnya, jadi perubahan
    /// milik pemanggilnya sudah ikut terbaca.
    pub fn refresh(&self) {
        let turn = self.started.fetch_add(1, Ordering::AcqRel) + 1;
        let wants = Wants {
            shelf: self.wants_shelf.load(Ordering::Acquire),
            load: self.wants_load.load(Ordering::Acquire),
        };
        let next = read(&self.app, &*self.system, wants);
        self.readings.send_if_modified(|current| {
            if self.shown.load(Ordering::Acquire) > turn {
                return false;
            }
            self.shown.store(turn, Ordering::Release);
            let has_changed = *current != next;
            *current = next;
            has_changed
        });
    }

    /// Memakai login ulang di browser sebagai bukti untuk satu pekerjaan yang memblokir.
    pub async fn confirmed(
        self: Arc<Self>,
        attempt: LoginAttempt,
        act: impl Into<Act>,
        work: impl FnOnce(&Self, Confirmation) -> Result<Notice, Notice> + Send + 'static,
    ) -> Result<Option<Notice>, Notice> {
        let proof = self.app.confirm_with_login(attempt, act).await;
        let proof = proof.map_err(|error| text::app_error(&error))?;
        let job = tokio::task::spawn_blocking(move || {
            let result = work(&self, proof);
            self.refresh();
            result
        });
        job.await.unwrap_or_else(|_| Err(text::crashed())).map(Some)
    }

    /// Kunci otomatis, verifikasi, dan antrean pekerjaan selama aplikasi hidup.
    pub async fn watch(self: Arc<Self>) {
        let (system, feed) = (self.system.clone(), self.clone());
        let device = move || DeviceState { is_locked: system.is_locked(), idle: system.idle() };
        self.app.clone().watch(device, move || feed.refresh()).await;
    }
}

fn read(app: &AppService, system: &dyn System, wants: Wants) -> Reading {
    let reading = match snapshot(app, system, wants) {
        // Kunci atau pencabutan bisa jatuh di antara dua pembacaan. Pembacaan kedua melihat keadaan barunya.
        Err(AppError::Session(SessionError::Refused(_))) => snapshot(app, system, wants),
        reading => reading,
    };
    reading.map_err(|error| text::app_error(&error).text)
}

fn snapshot(app: &AppService, system: &dyn System, wants: Wants) -> Result<Snapshot, AppError> {
    let mut status = app.status()?;
    let (settings, has_seen_intro) = (app.device_settings()?, app.has_seen_intro()?);
    let guide = app.guide()?;
    // Palet profil uji coba selalu pekat.
    let is_glass = system.allows_transparency() && !cfg!(feature = "pilot");
    let reduces_motion = system.reduces_motion();
    let attention = app.attention()?;
    let automation = Automation {
        is_stopped: app.automation_stop().is_engaged,
        is_called_off: app.is_called_off(),
        readiness: app.readiness(),
    };
    #[cfg(feature = "pilot")]
    let pilot = app.pilot_status().map_err(|error| match error {
        cosmus_app_core::pilot::PilotError::App(error) => error,
        _ => AppError::Store(cosmus_app_core::StoreError::DamagedRow),
    })?;
    // Sisa waktu ditampilkan per jam, jadi perubahan yang lebih kecil tidak menggambar ulang layar.
    status.grace_left_ms = status.grace_left_ms.map(|ms| ms / HOUR_MS * HOUR_MS);
    if status.state.is_live() && status.lock.is_none() {
        let opened = app.opened()?;
        let access = |key: &SourceKey| (*key, app.source_access(*key));
        return Ok(Snapshot {
            tenants: app.tenants()?,
            workspaces: app.workspaces()?,
            source_access: opened.iter().flat_map(|_| SourceKey::ALL.iter().map(access)).collect(),
            guests: match &opened {
                Some(_) if app.offers(Part::Guests) => Some(app.guests()?),
                _ => None,
            },
            opened,
            shelf: if wants.shelf { Some(app.shelf()?) } else { None },
            load: wants.load.then(|| app.load()),
            unlock: Unlock::System,
            status,
            settings,
            reduces_motion,
            is_glass,
            has_seen_intro,
            guide,
            automation,
            #[cfg(feature = "pilot")]
            pilot,
            health: Health { troubles: app.troubles(), events: app.events() },
            attention,
        });
    }
    let unlock = if status.lock.is_none() || system.can_confirm() {
        Unlock::System
    } else {
        match app.pin_attempts_left() {
            Some(left) if left > 0 => Unlock::Pin { left },
            _ => Unlock::BrowserOnly,
        }
    };
    let (tenants, workspaces) = (Vec::new(), Vec::new());
    let (opened, shelf, source_access) = (None, None, HashMap::new());
    Ok(Snapshot {
        status,
        tenants,
        workspaces,
        opened,
        shelf,
        load: None,
        unlock,
        settings,
        reduces_motion,
        is_glass,
        has_seen_intro,
        guide,
        automation,
        #[cfg(feature = "pilot")]
        pilot,
        source_access,
        guests: None,
        health: Health::default(),
        attention,
    })
}
