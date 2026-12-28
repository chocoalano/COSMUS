//! Satu pintu antara antarmuka dan sesi, organisasi, serta workspace. Kode error mengikuti
//! `docs/04-api-contract.md`.

mod attention;
mod backup;
mod board;
mod check_up;
mod cli;
mod cloud;
mod connectors;
mod control;
mod conversation;
mod crew;
mod duties;
mod errand;
mod film;
mod flows;
mod guests;
mod import;
mod inbox;
mod instance;
mod journal;
mod material;
mod missions;
mod models;
mod monitor;
mod orders;
mod phrases;
#[cfg(feature = "pilot")]
pub mod pilot;
mod plans;
mod readiness;
mod report;
mod schedules;
mod scope;
mod settings;
mod sync;
mod talk;
mod team;
mod telegram;
mod transfers;
mod updates;
mod vigils;
mod voice;
mod work;
mod worker;

use std::{
    collections::{BTreeMap, HashMap},
    path::PathBuf,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicI64, AtomicU64},
    },
    time::Duration,
};

use cosmus_ai_gateway::{
    GatewayError, InferenceGateway, NoModel, Simulator,
    cloud::{CloudError, LIMITS as PROVIDER_LIMITS},
};
use cosmus_approval::{Denied, MandateError, MissionError, PlanError, VigilError};
use cosmus_egress::{BotEgress, ConnectorEgress, Egress, Limits, ProviderEgress};
use cosmus_platform_bridge::{Agenda, Bundle, Desktop, NativeAgenda, NativeDesktop};
use cosmus_presence::{Act, Proof};
use cosmus_secure_store::{OsVault, Vault};
use cosmus_sso_client::{
    Access, Clock, Need, Options, Purpose, Sessions, SsoClient, SystemClock, VerifiedSession,
};
use cosmus_storage_sqlite::{Actor, Binding, Continuity, Head, NewWorkspace, Registry, Workspace};
use cosmus_voice::Voice;
use cosmus_workflow_engine::FlowError;
use secrecy::SecretString;
use tokio::sync::Notify;

pub use attention::Attention;
pub use board::{Board, PAGE_CHARS, Reading, View};
pub use check_up::{AgentDoor, Checked, Fitness, LocalModel};
pub use cli::{CliError, cli_files, read_cli};
pub use cloud::{CloudPreview, NewModel, NewPrice, cost_limits_act, whole_workspace};
pub use connectors::{Entrance, NewService, ServiceError, ServiceSignIn, connector_act, own_client_redirect};
pub use control::{Brain, ControlPreview, ControlRequest, can_steer, control_act};
pub use conversation::{ATTENTIVE, Asked, PAUSE, REST, SECOND_THOUGHT, Spoken, Talk};
pub use cosmus_ai_gateway::{Model, SIMULATION, cloud::can_check};
pub use cosmus_approval::{
    Action, App, Barred, Control, ControlKind, Denied as StepDenied, Document as PickedFile, Door, Expect,
    Mandate, MandateError as RejectedGoal, Manner, Mark, Mission, MissionError as RejectedMission, Pane,
    Place as Side, Plan, PlanError as RejectedPlan, Shortcut, Signer, Standing, Step, Stop, Stroke, Taken,
    Until, Vigil, VigilError as RejectedVigil, Way, page_of, standing,
};
pub use cosmus_connectors::Item as KitItem;
pub use cosmus_documents::{LeftOut, tables};
pub use cosmus_domain::crew::{Verdict, stuck, verdict};
pub use cosmus_domain::errand::{talk_app, wants_reading};
pub use cosmus_domain::model::{Device, Fit, Level, Reason};
pub use cosmus_domain::{
    OfficeView, SessionState, Tenant, Theme,
    address::{AddressError, BaseUrl},
    automation, connector, cost, guest,
    inbox::{self as notices, SourceKey, SourceState},
    new_id, phrase,
    schedule::{FireOutcome, Repeat, ScheduleState, Timing, is_date, local_zone, today},
    shown, spelled,
    telegram::{BlockReason, ConnectionState, Delivery},
    work as rules,
};
pub use cosmus_local_runtime::{
    catalog::{Entry, Skill},
    manifest::BUILD as RUNTIME_BUILD,
};
pub use cosmus_notifications::{Filter as RuleFilter, Policy as SourcePolicy, RuleError};
pub use cosmus_platform_bridge::{AgendaAccess, FoundApp, os_version};
pub use cosmus_sso_client::{
    Confirmation, LOGIN_TIME, LockReason, LoginAttempt, LoginError, PinError, Refusal, Revocation,
    SessionError, Status, is_valid_pin,
};
pub use cosmus_storage_sqlite::{
    Activity, ActivityFilter, ActivityKind, ActivityPage, Affected, Agent, AgentDraft, AgentLoad, AgentRole,
    Allowance, AppGrant, AppSight, Archive, ArchivedTask, Ask, AskedReport, Assignment, AuditEntry,
    BackupState, BotLink, Call, ChatMessage, ChatPairing, CloudModel, Connector, ConnectorTool, ControlRun,
    ControlStep, CopyKind, Costs, CrewError, DeviceSettings, Document, EgressRefusal, Film, Fire, Flow,
    FlowStep, Frame, Guest, Guide, GuidePart, HandOver, Hit, Impact, InstalledModel, Item, Lack, Ledger,
    LedgerEntry, LedgerFilter, LocalCopy, Made, MissionCall, MissionRun, ModelProfile, NOTHING_LEFT,
    NewReview, News, Notification, NotificationSource, OfficePreferences, Outcome, Phrase, Place, Planned,
    PlannedTask, Principal, Project, Pulse, ReadyWork, ReportOf, ReportPolicy, Restored, RoleDraft, Rule,
    RuleAction, RuleDraft, RuleMatch, Run, Schedule, Source, StoreError, Subject, Task, TaskDetail,
    TaskDraft, Terms, ToolChoice, ToolNews, TransferSource, TransferState, UsedSource, Version, VigilRun,
    Waiting, Workflow, WorkflowVersion, WorkspaceEntry, app_to_read, is_strong,
};
pub use cosmus_telegram_bridge::{Report, Sender, Team};
pub use cosmus_updater::UpdateError;
pub use cosmus_voice::Hearing;
pub use cosmus_workflow_engine::{
    Again, Change, Check, Definition, FlowError as WorkflowError, NAME_CHARS, Report as FlowReport,
    StepDraft, Stuck, SuggestError, Take, ValueKind, When,
};
pub use duties::{DUTIES, DeviceState};
pub use errand::Errand;
pub use film::Recording;
pub use flows::Scene;
pub use guests::{GuestDoor, GuestRequest, Guests};
pub use import::{ImportError, ImportNotes, Imported, Pages};
use inbox::Capture;
pub use inbox::{Discarded, Inbox};
pub use instance::InstanceLock;
use journal::Journal;
pub use journal::{EVENTS, Event, Trouble};
pub use missions::{MissionPreview, MissionRequest, call_act};
use models::LocalModels;
pub use models::{LocalParts, Resident};
use monitor::Monitor;
use monitor::native_meters;
pub use monitor::{Load, Sample, Worker, WorkerState};
pub use orders::{Needed, Unmet};
pub use plans::{Look, PlanRequest};
pub use readiness::{Reader, Readiness};
pub use report::ResultForm;
pub use scope::Part;
pub use settings::{Offered, Settings, SettingsError, parse_env};
pub use sync::sync_service;
pub use team::{Continued, HandedOut, proposed_orders};
use telegram::Line;
pub use telegram::{BotError, Pairing, Reach, Telegram, managing_team};
use transfers::Errands;
pub use transfers::{Installed, ModelError, Moving, Offer, Shelf};
pub use updates::UpdateState;
use vigils::Memories;
pub use vigils::{VigilPreview, can_watch, is_watching};
pub use voice::{Halt, LISTEN_MOST, SILENCE};
use worker::{Leftover, Running};

/// Cukup lama untuk melihat statusnya berubah.
const SIMULATOR_DELAY: Duration = Duration::from_secs(2);

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error(transparent)]
    Session(SessionError),
    #[error(transparent)]
    Store(StoreError),
    #[error("role Anda di workspace ini tidak mengizinkannya")]
    Forbidden,
    #[error("bagian ini ditahan di profil ini")]
    Held,
    #[error("tidak ada model yang bisa dipakai di perangkat ini")]
    NoModel,
    #[error("kunci API harus 8 sampai 512 karakter tanpa spasi")]
    InvalidKey,
    #[error(transparent)]
    InvalidAddress(#[from] AddressError),
    #[error("kunci API koneksi ini tidak ada di vault")]
    KeyMissing,
    #[error("isinya melebihi batas token masukan")]
    InputTooLong,
    #[error(transparent)]
    Cloud(#[from] CloudError),
    #[error(transparent)]
    Local(#[from] GatewayError),
    #[error(transparent)]
    Model(#[from] ModelError),
    #[error(transparent)]
    Flow(#[from] FlowError),
    #[error(transparent)]
    Suggestion(#[from] SuggestError),
    #[error(transparent)]
    Goal(#[from] MandateError),
    #[error(transparent)]
    Vigil(#[from] VigilError),
    #[error(transparent)]
    Connector(#[from] ServiceError),
    #[error(transparent)]
    Mission(#[from] MissionError),
    #[error(transparent)]
    Import(#[from] ImportError),
    #[error("tidak ada yang bisa ditunjuk di jendela aplikasi ini")]
    NothingToPoint,
    #[error("daftar percakapan di jendela aplikasi ini tidak terbaca")]
    NoTalks,
    #[error("percakapan yang harus dibalas belum jelas")]
    WhichChat,
    #[error("lebih dari satu percakapan cocok")]
    ManyChats,
    #[error(transparent)]
    Bot(#[from] BotError),
    #[error("izin OS untuk sumber ini belum diberikan")]
    SourcePermission,
    #[error(transparent)]
    Update(#[from] UpdateError),
    #[error("suara tidak bisa dipakai di perangkat ini")]
    NoVoice,
}

impl From<Denied> for AppError {
    fn from(denied: Denied) -> Self {
        Self::Store(denied.into())
    }
}

impl From<SessionError> for AppError {
    fn from(error: SessionError) -> Self {
        match error {
            SessionError::Store(error) => Self::Store(error),
            error => Self::Session(error),
        }
    }
}

impl From<Refusal> for AppError {
    fn from(refusal: Refusal) -> Self {
        Self::Session(refusal.into())
    }
}

impl From<LoginError> for AppError {
    fn from(error: LoginError) -> Self {
        Self::Session(error.into())
    }
}

impl From<StoreError> for AppError {
    fn from(error: StoreError) -> Self {
        Self::Store(error)
    }
}

impl AppError {
    /// Registry-nya sendiri yang tidak bisa dibuka, jadi hanya daftar baru yang bisa menolong.
    pub const fn needs_a_new_list(&self) -> bool {
        matches!(
            self,
            Self::Store(
                StoreError::KeyLost
                    | StoreError::WrongKey
                    | StoreError::NotEncrypted
                    | StoreError::DamagedRow
            )
        )
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::Session(SessionError::Login(error)) => match error {
                LoginError::CallbackPortBusy => "CALLBACK_PORT_BUSY",
                LoginError::TimedOut => "SIGN_IN_TIMEOUT",
                _ => "SIGN_IN_FAILED",
            },
            Self::Session(SessionError::Refused(refusal)) => refusal.code(),
            Self::Session(SessionError::VaultUnavailable) | Self::Store(StoreError::VaultUnavailable) => {
                "VAULT_UNAVAILABLE"
            }
            Self::Session(SessionError::ProofRefused) => "PRESENCE_REQUIRED",
            Self::Forbidden => "FORBIDDEN",
            Self::Held => "PART_HELD",
            Self::NoModel => "RUNTIME_UNAVAILABLE",
            Self::InvalidKey | Self::InvalidAddress(_) => "INVALID_INPUT",
            Self::KeyMissing => "CREDENTIAL_MISSING",
            Self::InputTooLong => "INPUT_TOO_LONG",
            Self::Cloud(error) => error.code(),
            Self::Local(error) => error.code(),
            Self::Model(error) => error.code(),
            Self::Bot(error) => error.code(),
            // Aplikasi terlarang punya kode yang sama, di mana pun ketahuannya.
            Self::Store(StoreError::Plan(PlanError::Blocked))
            | Self::Flow(FlowError::Plan(PlanError::Blocked)) => Denied::TargetBlocked.code(),
            Self::Goal(MandateError::Blocked) => Denied::TargetBlocked.code(),
            Self::Vigil(VigilError::Blocked) => Denied::TargetBlocked.code(),
            Self::Goal(_) | Self::Vigil(_) | Self::Mission(_) | Self::Import(_) => "INVALID_INPUT",
            Self::Connector(error) => error.code(),
            Self::Flow(FlowError::Stuck(_)) => "VALUE_UNCLEAR",
            Self::Flow(_) => "INVALID_INPUT",
            Self::Suggestion(_) => "SUGGESTION_INVALID",
            Self::NothingToPoint | Self::NoTalks | Self::WhichChat | Self::ManyChats => "INVALID_STATE",
            Self::SourcePermission => "PERMISSION_REQUIRED",
            Self::Update(error) => error.code(),
            Self::NoVoice => "VOICE_UNAVAILABLE",
            Self::Session(SessionError::Store(error)) | Self::Store(error) => match error {
                StoreError::TenantAccessLost => "TENANT_ACCESS_LOST",
                StoreError::RequestConflict => "IDEMPOTENCY_CONFLICT",
                StoreError::VersionConflict => "VERSION_CONFLICT",
                StoreError::InvalidTitle
                | StoreError::NameMismatch
                | StoreError::InvalidWorkspaceId
                | StoreError::InvalidSetting
                | StoreError::InvalidText
                | StoreError::InvalidExcerpt
                | StoreError::DependencyLoop
                | StoreError::InvalidConnection
                | StoreError::WeakPassphrase
                | StoreError::Plan(_)
                | StoreError::Rule(_) => "INVALID_INPUT",
                StoreError::Denied(denied) => denied.code(),
                StoreError::Barred(barred) => barred.code(),
                StoreError::InvalidState
                | StoreError::Crew(_)
                | StoreError::PrerequisitesOpen
                | StoreError::AlreadyExists
                | StoreError::AlreadyConnected
                | StoreError::BotTaken
                | StoreError::QueueFull => "INVALID_STATE",
                StoreError::Egress(refusal) => match refusal {
                    EgressRefusal::CloudOff => "NETWORK_DISABLED",
                    EgressRefusal::NotApproved => "APPROVAL_REQUIRED",
                    EgressRefusal::Expired => "APPROVAL_EXPIRED",
                    EgressRefusal::Changed => "EGRESS_CHANGED",
                    EgressRefusal::Forbidden => "FORBIDDEN",
                    EgressRefusal::ConnectionChanged => "VERSION_CONFLICT",
                    EgressRefusal::NoCallsLeft => "INVALID_STATE",
                    EgressRefusal::NoPrice => "COST_UNKNOWN",
                    EgressRefusal::DailyLimit => "COST_DAILY_LIMIT",
                    EgressRefusal::MonthlyLimit => "COST_MONTHLY_LIMIT",
                },
                StoreError::BackupRefused => "BACKUP_REFUSED",
                StoreError::StillNeeded => "STILL_NEEDED",
                StoreError::NeverDue => "INVALID_INPUT",
                StoreError::TextGone => "TEXT_GONE",
                StoreError::RolledBack => "DATA_ROLLED_BACK",
                StoreError::KeyLost | StoreError::WrongKey => "KEY_LOST",
                StoreError::AuditBroken => "AUDIT_BROKEN",
                error if error.is_out_of_room() => "DISK_FULL",
                StoreError::BackupNotYours => "FORBIDDEN",
                StoreError::Missing => "NOT_FOUND",
                StoreError::SessionClosed => "UNAUTHENTICATED",
                _ => "STORAGE_UNAVAILABLE",
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenedWorkspace {
    pub id: String,
    pub title: String,
    pub tenant_name: String,
    pub role: String,
    /// Disknya penuh, jadi isinya bisa dibaca tetapi tidak ada pekerjaan yang berjalan.
    pub is_frozen: bool,
    /// Run yang jawabannya sudah diterima dan belum tertulis.
    pub unsaved: Vec<String>,
    /// Cadangan otomatis dan data yang pernah diganti, yang terbaru lebih dulu.
    pub copies: Vec<LocalCopy>,
    /// Kode kegagalan cadangan otomatis yang terakhir.
    pub copy_failure: Option<&'static str>,
    pub office: Office,
    pub board: Arc<Board>,
}

/// Agen dan cara menampilkannya. Gerak mereka hanya ada di layar dan tidak pernah disimpan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Office {
    /// Termasuk yang nonaktif, dan tanpa yang sudah dikeluarkan.
    pub agents: Vec<Agent>,
    pub roles: Vec<AgentRole>,
    pub preferences: OfficePreferences,
}

struct Open {
    info: OpenedWorkspace,
    view: View,
    audit_is_intact: bool,
    /// Epoch penghentian yang sudah diterapkan pada run di workspace ini.
    epoch: i64,
    /// Paling banyak satu pekerjaan lokal dan dua pekerjaan cloud.
    running: Vec<Running>,
    capture: Capture,
    line: Line,
    /// Yang diingat tiap pantauan yang berjalan.
    vigils: Memories,
    /// Keadaan database saat papannya terakhir disusun.
    stamp: (i64, u64),
    counted: attention::Counted,
    /// Dilepas bersama kuncinya saat akses hilang.
    workspace: Workspace,
}

pub struct AppService {
    data_dir: PathBuf,
    sync_service: Option<&'static str>,
    registry: Arc<Mutex<Registry>>,
    vault: Arc<dyn Vault + Send + Sync>,
    sessions: Sessions,
    local: LocalModels,
    /// Pengganti model lokal saat pengembangan. Kosong di build rilis.
    gateway: Arc<dyn InferenceGateway>,
    providers: ProviderEgress,
    bots: BotEgress,
    services: ConnectorEgress,
    /// Token connector ditukar satu per satu.
    passes: tokio::sync::Mutex<()>,
    offered: Option<Offered>,
    /// Folder rumah, tempat konfigurasi terminal dicari. Kosong berarti tidak ada yang ditawarkan.
    home: Option<PathBuf>,
    errands: Mutex<Errands>,
    open: Mutex<Option<Open>>,
    /// Kapan ruang kerja yang melayani chat boleh dicari lagi sesudah COSMUS dibuka.
    resume_after_ms: AtomicI64,
    desktop: Arc<dyn Desktop>,
    agenda: Arc<dyn Agenda>,
    voice: Arc<dyn Voice>,
    /// Mendengarkan dan membacakan bergantian, tidak pernah bersamaan.
    voice_turn: tokio::sync::Mutex<()>,
    /// Dibangunkan saat ada run baru, supaya tidak menunggu detak berikutnya.
    wake: Notify,
    wake_cloud: Notify,
    wake_guest: Notify,
    wake_flow: Notify,
    wake_models: Notify,
    wake_checks: Notify,
    wake_bot: Notify,
    wake_outbox: Notify,
    wake_copy: Notify,
    /// Pemulihan, cadangan otomatis, dan penanda sambungan berjalan satu per satu.
    restoring: Arc<Mutex<()>>,
    /// Naik tiap kali pemulihan menulis penandanya sendiri.
    anchors: Arc<AtomicU64>,
    anchored: Mutex<HashMap<String, Head>>,
    copy_failure: Mutex<Option<&'static str>>,
    leftovers: Mutex<Vec<Arc<Leftover>>>,
    unsettled: Mutex<Vec<flows::Unsettled>>,
    journal: Journal,
    monitor: Monitor,
    asked: Mutex<Option<flows::Asked>>,
    lobby: Mutex<guests::Lobby>,
    reader: Mutex<readiness::ReaderCheck>,
    news: Mutex<News>,
    updates: updates::Updates,
    #[cfg(feature = "pilot")]
    pilot: Option<Arc<pilot::Pilot>>,
}

/// Simulator berada di samping model GGUF bila diminta. Tanpa itu, tugas menunggu model sungguhan.
fn gateway(is_simulated: bool) -> Arc<dyn InferenceGateway> {
    if is_simulated { Arc::new(Simulator::new(SIMULATOR_DELAY)) } else { Arc::new(NoModel) }
}

impl AppService {
    pub fn start(settings: &Settings) -> Result<Self, AppError> {
        let (is_offline, options) = (settings.force_offline, Options::default());
        // Uji coba tidak punya ESAS: tidak ada alamat yang bisa dihubungi dan tidak ada callback yang bisa dibuka.
        #[cfg(feature = "pilot")]
        let (is_offline, options) = match &settings.pilot {
            Some(_) => (true, Options { ports: Vec::new(), ..options }),
            None => (is_offline, options),
        };
        let egress =
            Egress::new(settings.issuer.clone(), is_offline, Limits::default()).map_err(LoginError::from)?;
        let sso = SsoClient::new(egress, settings.client_id.clone(), options);
        let providers =
            ProviderEgress::new(settings.force_offline, PROVIDER_LIMITS).map_err(CloudError::from)?;
        let vault = Arc::new(OsVault::new(settings.vault_service));
        let gateway = gateway(settings.is_simulated);
        let clock = Arc::new(SystemClock::default());
        let local = LocalParts::of(settings).map_err(LoginError::from)?;
        let bots = BotEgress::new(settings.force_offline).map_err(LoginError::from)?;
        let services = ConnectorEgress::new(settings.force_offline).map_err(LoginError::from)?;
        let app = Self::assemble(sso, providers, settings.data_dir.clone(), vault, clock, gateway, local)?;
        let app = app.with_bots(bots).with_services(services).with_voice(cosmus_voice::system());
        let app = app.with_offered(settings.offered.clone()).with_home(dirs::home_dir());
        let app = app.with_updates(option_env!("COSMUS_UPDATE_PUBLIC_KEY"), Bundle::own());
        #[cfg(feature = "pilot")]
        if let Some(config) = &settings.pilot {
            return app.with_pilot(config.clone());
        }
        Ok(app)
    }

    /// Memindahkan daftar yang tidak bisa dibuka, lalu memulai dengan daftar baru. Semua sesi ditinggalkan, jadi
    /// pengguna masuk lagi lewat ESAS sebelum ruang kerjanya bisa dicari.
    pub fn start_over(settings: &Settings) -> Result<Self, AppError> {
        let now_ms = SystemClock::default().wall_ms();
        Registry::set_aside(&settings.data_dir, &OsVault::new(settings.vault_service), now_ms)?;
        Self::start(settings)
    }

    pub fn assemble(
        sso: SsoClient,
        providers: ProviderEgress,
        data_dir: PathBuf,
        vault: Arc<dyn Vault + Send + Sync>,
        clock: Arc<dyn Clock>,
        gateway: Arc<dyn InferenceGateway>,
        local: LocalParts,
    ) -> Result<Self, AppError> {
        let journal = Journal::new(&data_dir);
        let registry = Arc::new(Mutex::new(Registry::open(&data_dir, &*vault)?));
        let sessions = Sessions::start(sso, registry.clone(), vault.clone(), clock.clone())?;
        let local = LocalModels::new(local, registry.clone(), clock)?;
        let real_dir = data_dir.canonicalize().unwrap_or_else(|_| data_dir.clone());
        let sync_service = sync::sync_service(&real_dir);
        let folder = data_dir.clone();
        let monitor = Monitor::new(Box::new(move || native_meters(&folder)));
        let app = Self {
            data_dir,
            sync_service,
            registry,
            vault,
            sessions,
            local,
            gateway,
            providers,
            // Tertutup sampai `with_bots`.
            bots: BotEgress::new(true).map_err(LoginError::from)?,
            // Tertutup sampai `with_services`.
            services: ConnectorEgress::new(true).map_err(LoginError::from)?,
            passes: tokio::sync::Mutex::default(),
            offered: None,
            home: None,
            errands: Mutex::default(),
            open: Mutex::new(None),
            resume_after_ms: AtomicI64::new(i64::MIN),
            desktop: Arc::<NativeDesktop>::default(),
            agenda: Arc::new(NativeAgenda),
            // Tidak ada sampai `with_voice`.
            voice: Arc::new(cosmus_voice::Nothing),
            voice_turn: tokio::sync::Mutex::default(),
            wake: Notify::new(),
            wake_cloud: Notify::new(),
            wake_flow: Notify::new(),
            wake_models: Notify::new(),
            wake_checks: Notify::new(),
            wake_bot: Notify::new(),
            wake_outbox: Notify::new(),
            wake_copy: Notify::new(),
            wake_guest: Notify::new(),
            restoring: Arc::default(),
            anchors: Arc::default(),
            anchored: Mutex::default(),
            copy_failure: Mutex::default(),
            leftovers: Mutex::default(),
            unsettled: Mutex::default(),
            journal,
            monitor,
            asked: Mutex::new(None),
            lobby: Mutex::default(),
            reader: Mutex::default(),
            news: Mutex::default(),
            updates: updates::Updates::default(),
            #[cfg(feature = "pilot")]
            pilot: None,
        };
        app.journal.note(app.now_ms(), "app.started");
        app.finish_deletions(app.now_ms());
        // Unduhan yang ditinggal proses sebelumnya dijeda, dan sisa impornya dihapus. Disk yang penuh tidak menahan
        // aplikasinya, karena unduhan tidak pernah berjalan tanpa ditulis lebih dulu.
        let recovered = app.registry().recover_transfers(app.now_ms());
        match recovered {
            Ok(ids) => ids.iter().for_each(|id| drop(std::fs::remove_file(app.local.part(id)))),
            Err(error) if error.is_out_of_room() => {
                app.journal.failure(app.now_ms(), "transfer.recovery_failed", "DISK_FULL");
            }
            Err(error) => return Err(error.into()),
        }
        Ok(app)
    }

    /// Mengganti desktop yang dikendalikan, untuk pengujian.
    #[must_use]
    pub fn with_desktop(mut self, desktop: Arc<dyn Desktop>) -> Self {
        self.desktop = desktop;
        self
    }

    /// Mengganti Kalender dan Pengingat milik OS, untuk pengujian.
    #[must_use]
    pub fn with_agenda(mut self, agenda: Arc<dyn Agenda>) -> Self {
        self.agenda = agenda;
        self
    }

    /// Membuka jalur ke Telegram.
    #[must_use]
    pub fn with_bots(mut self, bots: BotEgress) -> Self {
        self.bots = bots;
        self
    }

    /// Membuka jalur ke server connector.
    #[must_use]
    pub fn with_services(mut self, services: ConnectorEgress) -> Self {
        self.services = services;
        self
    }

    /// Kunci dan alamat dari environment yang boleh ditawarkan di isian koneksi.
    #[must_use]
    pub fn with_offered(mut self, offered: Option<Offered>) -> Self {
        self.offered = offered;
        self
    }

    #[must_use]
    pub fn with_home(mut self, home: Option<PathBuf>) -> Self {
        self.home = home;
        self
    }

    // Perangkat

    pub fn offered(&self) -> Option<&Offered> {
        self.offered.as_ref()
    }

    /// Konfigurasi terminal yang ada di perangkat ini. Isinya baru dibaca [`read_cli`], sesudah orangnya memilih.
    pub fn cli_files(&self) -> Vec<PathBuf> {
        self.home.as_deref().map(cli_files).unwrap_or_default()
    }

    /// Layanan cloud yang menyalin folder data keluar dari perangkat ini.
    pub fn sync_service(&self) -> Option<&'static str> {
        self.sync_service
    }

    /// Tidak memerlukan sesi, karena layar masuk sudah memakai temanya.
    pub fn device_settings(&self) -> Result<DeviceSettings, AppError> {
        Ok(self.registry().device_settings()?)
    }

    pub fn change_device_settings(&self, settings: &DeviceSettings) -> Result<(), AppError> {
        Ok(self.sessions.change_settings(settings)?)
    }

    /// Perkenalan tampil satu kali per perangkat, sebelum ada yang masuk.
    pub fn has_seen_intro(&self) -> Result<bool, AppError> {
        Ok(self.registry().has_seen_intro()?)
    }

    pub fn intro_was_seen(&self) -> Result<(), AppError> {
        Ok(self.registry().intro_was_seen(self.now_ms())?)
    }

    /// Persiapan wajib dan tur menu yang sudah selesai di perangkat ini.
    pub fn guide(&self) -> Result<Guide, AppError> {
        Ok(self.registry().guide()?)
    }

    /// Hanya mencatat bahwa panduannya selesai. Tidak ada izin atau wewenang yang ikut berubah.
    pub fn guide_finished(&self, part: GuidePart) -> Result<(), AppError> {
        Ok(self.registry().guide_finished(part, self.now_ms())?)
    }

    // Sesi

    pub fn status(&self) -> Result<Status, AppError> {
        Ok(self.sessions.status()?)
    }

    /// Apakah ESAS menjawab. Tanpa token, ESAS yang sehat menolak dengan 401.
    pub async fn is_server_reachable(&self) -> bool {
        matches!(self.sessions.sso().check_access(None, "").await, Access::Rejected)
    }

    pub async fn begin_sign_in(&self) -> Result<LoginAttempt, AppError> {
        Ok(self.sessions.sso().begin(Purpose::SignIn).await?)
    }

    /// ESAS menanyakan akunnya lagi. Sesi sekarang baru berakhir setelah login yang baru berhasil.
    pub async fn begin_switch_account(&self) -> Result<LoginAttempt, AppError> {
        Ok(self.sessions.sso().begin(Purpose::SwitchAccount).await?)
    }

    /// Melepas future ini membatalkan percobaan dan menutup listener.
    pub async fn finish_sign_in(&self, attempt: LoginAttempt) -> Result<(), AppError> {
        self.sessions.finish_sign_in(attempt).await?;
        // Role dan aksesnya milik akun yang tadi, jadi dibuka lagi dari awal.
        *self.open() = None;
        Ok(())
    }

    pub async fn sign_out(&self) -> Result<Revocation, AppError> {
        // Database ditutup lebih dulu, karena pencabutan token bisa menunggu jaringan.
        *self.open() = None;
        Ok(self.sessions.sign_out().await?)
    }

    pub async fn verify(&self) -> Result<Status, AppError> {
        let verified = self.sessions.verify().await;
        self.settle();
        Ok(verified?)
    }

    /// Melepas model yang menganggur, dan selalu melepasnya bila tidak ada workspace yang terbuka.
    pub(crate) async fn tend_model(&self) {
        let minutes = self.registry().device_settings().unwrap_or_default().unload_model_after_minutes;
        self.local.tend(Duration::from_secs(u64::from(minutes) * 60), self.holds_open_workspace()).await;
    }

    /// Dipanggil tiap beberapa detik.
    pub fn tick(&self, os_locked: bool) {
        self.sessions.tick(os_locked);
        #[cfg(feature = "pilot")]
        self.tend_license();
        self.settle();
    }

    pub fn input(&self) {
        self.sessions.input();
    }

    pub fn lock(&self) {
        self.sessions.lock();
    }

    pub fn unlock(&self, proof: Proof) -> Result<(), AppError> {
        Ok(self.sessions.unlock(proof)?)
    }

    pub async fn begin_relogin(&self, proves: impl Into<Act>) -> Result<LoginAttempt, AppError> {
        Ok(self.sessions.begin_relogin(proves).await?)
    }

    pub async fn unlock_with_login(&self, attempt: LoginAttempt) -> Result<(), AppError> {
        Ok(self.sessions.unlock_with_login(attempt).await?)
    }

    pub fn set_pin(&self, pin: &SecretString, proof: Proof) -> Result<(), PinError> {
        self.sessions.set_pin(pin, proof)
    }

    pub async fn set_pin_with_login(
        &self,
        pin: &SecretString,
        attempt: LoginAttempt,
    ) -> Result<(), PinError> {
        self.sessions.set_pin_with_login(pin, attempt).await
    }

    pub fn unlock_with_pin(&self, pin: &SecretString) -> Result<(), PinError> {
        self.sessions.unlock_with_pin(pin)
    }

    pub fn pin_attempts_left(&self) -> Option<u8> {
        self.sessions.pin_attempts_left()
    }

    // Organisasi dan workspace

    pub fn tenants(&self) -> Result<Vec<Tenant>, AppError> {
        let session = self.sessions.authorize(Need::Local)?;
        Ok(self.registry().tenants_of(&session.principal().id)?)
    }

    pub fn workspaces(&self) -> Result<Vec<WorkspaceEntry>, AppError> {
        let session = self.sessions.authorize(Need::Local)?;
        Ok(self.registry().workspaces(&session.principal().id)?)
    }

    pub fn create_workspace(
        &self,
        tenant_id: &str,
        title: &str,
        request_key: &str,
    ) -> Result<String, AppError> {
        let session = self.sessions.authorize(Need::Local)?;
        let new = NewWorkspace {
            owner: session.principal(),
            session_id: session.session_id(),
            tenant_id,
            title,
            request_key,
            now_ms: session.now_ms(),
        };
        let binding = {
            let registry = self.registry();
            let id = registry.plan_workspace(&new)?;
            registry.workspace_binding(&session.principal().id, &id)?
        };
        self.provision(&session, &binding)?;
        Ok(binding.workspace_id)
    }

    /// Membuka satu workspace dan menutup yang sebelumnya. Pembuatan yang terhenti dilanjutkan di sini.
    pub fn open_workspace(&self, workspace_id: &str) -> Result<OpenedWorkspace, AppError> {
        self.open_for(&self.sessions.authorize(Need::Local)?, workspace_id, true)
    }

    /// Tanpa `replaces`, ruang kerja yang sudah terbuka dibiarkan.
    fn open_for(
        &self,
        session: &VerifiedSession,
        workspace_id: &str,
        replaces: bool,
    ) -> Result<OpenedWorkspace, AppError> {
        let account = &session.principal().id;
        let (binding, entry) = {
            let registry = self.registry();
            let binding = registry.workspace_binding(account, workspace_id)?;
            let entry = registry.workspaces(account)?.into_iter().find(|entry| entry.id == workspace_id);
            (binding, entry.ok_or(StoreError::Missing)?)
        };
        let workspace = if entry.is_ready {
            Workspace::open(&self.data_dir, &*self.vault, &binding)?
        } else {
            self.provision(session, &binding)?
        };
        // Salinan yang lebih lama bisa memuat izin yang sudah dicabut, jadi tidak dibuka diam-diam.
        if workspace.continuity(&*self.vault)? == Continuity::Broken {
            self.journal.failure(session.now_ms(), "workspace.not_opened", "DATA_ROLLED_BACK");
            return Err(StoreError::RolledBack.into());
        }
        let role = workspace.role_of(account)?.ok_or(StoreError::Missing)?;
        let audit_is_intact = workspace.audit_intact()?;
        if !audit_is_intact {
            self.sessions.stop_automation("audit_broken")?;
        }
        let epoch = self.automation_stop().epoch;
        let is_frozen = match self.tidy(&workspace, epoch, audit_is_intact, session.now_ms()) {
            Ok(()) => false,
            Err(AppError::Store(error)) if error.is_out_of_room() => {
                self.journal.failure(session.now_ms(), "workspace.frozen", "DISK_FULL");
                true
            }
            Err(error) => return Err(error),
        };
        let office = Office {
            agents: workspace.agents()?,
            roles: workspace.roles()?,
            preferences: workspace.office_preferences()?,
        };
        let (view, capture, line) = (View::default(), Capture::default(), Line::default());
        let inbox = Inbox::of(&workspace, capture.discarded)?;
        let telegram = Telegram::of(&workspace, &line)?;
        let models = self.local_models();
        let (stamp, counted) = (workspace.stamp()?, attention::Counted::of(&workspace)?);
        let board = Board::of(&workspace, view.clone(), audit_is_intact, models, inbox, telegram, None)?;
        let board = Board { costs: workspace.costs(self.sessions.now_ms())?, ..board };
        let info = OpenedWorkspace {
            id: entry.id,
            title: entry.title,
            tenant_name: entry.tenant_name,
            role,
            is_frozen,
            unsaved: self.unsaved(),
            copies: self.copies_of(workspace_id),
            copy_failure: *self.copy_failure.lock().unwrap_or_else(PoisonError::into_inner),
            office,
            board: Arc::new(board),
        };
        let mut open = self.open();
        if !replaces && open.is_some() {
            return Err(StoreError::InvalidState.into());
        }
        *open = Some(Open {
            info: info.clone(),
            view,
            audit_is_intact,
            epoch,
            running: Vec::new(),
            capture,
            line,
            vigils: Memories::default(),
            stamp,
            counted,
            workspace,
        });
        drop(open);
        self.wake.notify_one();
        self.wake_cloud.notify_one();
        self.wake_bot.notify_one();
        self.wake_outbox.notify_one();
        self.wake_copy.notify_one();
        Ok(info)
    }

    /// Perawatan saat workspace dibuka. Yang ditinggal proses sebelumnya ditutup dulu, sebelum pekerja mengambil apa
    /// pun, jadi selama ini belum berhasil tidak ada pekerjaan yang berjalan.
    fn tidy(
        &self,
        workspace: &Workspace,
        epoch: i64,
        audit_is_intact: bool,
        now_ms: i64,
    ) -> Result<(), AppError> {
        // Workspace yang dibuat sebelum kantor ada diisi di sini.
        workspace.ensure_roles(&crew::ROLES, now_ms)?;
        workspace.ensure_office(&crew::CREW, now_ms)?;
        workspace.ensure_sources(&self.supported_sources(), now_ms)?;
        workspace.purge_inbox(now_ms)?;
        workspace.recover_runs(now_ms)?;
        workspace.recover_flows(epoch, now_ms)?;
        Self::leave_vigils(workspace, now_ms)?;
        workspace.halt_flows(epoch, self.last_call(), now_ms)?;
        self.propose_stages(workspace, now_ms)?;
        self.write_reports(workspace, now_ms);
        workspace.recover_messages(now_ms)?;
        workspace.purge_telegram(now_ms)?;
        workspace.purge_seen_text(now_ms)?;
        workspace.purge_films(now_ms)?;
        workspace.purge_records(now_ms)?;
        self.settle_bots(workspace, now_ms)?;
        if audit_is_intact {
            workspace.prune_audit(now_ms)?;
        }
        workspace.anchor(&*self.vault, now_ms)?;
        Ok(())
    }

    /// Mencoba lagi perawatan yang tertunda karena disk penuh. `true` bila pekerjaan sudah boleh berjalan.
    pub fn thaw(&self) -> bool {
        {
            let mut registry = self.registry();
            if registry.is_read_only() {
                let _ = registry.reopen(&self.data_dir, &*self.vault);
                if registry.is_read_only() {
                    return false;
                }
            }
        }
        if !self.is_frozen() || self.sessions.authorize(Need::Local).is_err() {
            return false;
        }
        let now_ms = self.now_ms();
        let epoch = self.automation_stop().epoch;
        let id = {
            let mut open = self.open();
            let Some(frozen) = open.as_ref().filter(|open| open.info.is_frozen) else { return false };
            let is_writable = !frozen.workspace.is_read_only();
            if is_writable && self.tidy(&frozen.workspace, epoch, frozen.audit_is_intact, now_ms).is_err() {
                return false;
            }
            let id = frozen.info.id.clone();
            // Koneksi yang dibuka saat disk penuh memegang database sendirian, jadi dibuka lagi seperti biasa.
            *open = None;
            id
        };
        let is_writable = self.open_workspace(&id).is_ok_and(|opened| !opened.is_frozen);
        if is_writable {
            self.journal.note(now_ms, "workspace.thawed");
        }
        is_writable
    }

    pub(crate) fn is_frozen(&self) -> bool {
        self.open().as_ref().is_some_and(|open| open.info.is_frozen)
    }

    /// Pekerjaan latar yang pernah gagal sejak aplikasi dibuka.
    pub fn troubles(&self) -> BTreeMap<&'static str, Trouble> {
        self.journal.troubles()
    }

    /// Catatan kerja terakhir, yang terbaru lebih dulu.
    pub fn events(&self) -> Vec<Event> {
        self.journal.recent()
    }

    /// Catatan kerja yang masih tersimpan, untuk disimpan pengguna sebagai laporan.
    pub fn diagnosis(&self) -> String {
        self.journal.text()
    }

    fn anchored(&self) -> MutexGuard<'_, HashMap<String, Head>> {
        self.anchored.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn copies_of(&self, workspace_id: &str) -> Vec<LocalCopy> {
        cosmus_storage_sqlite::local_copies(&self.data_dir, workspace_id).unwrap_or_default()
    }

    /// Mencatat keadaan cadangan otomatis. `true` bila berubah.
    pub(crate) fn copy_failure(&self, code: Option<&'static str>) -> bool {
        let has_changed = {
            let mut known = self.copy_failure.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::replace(&mut *known, code) != code
        };
        if let Some(open) = self.open().as_mut() {
            let _ = self.refresh(open);
        }
        has_changed
    }

    /// Mengubah tampilan kantor pada workspace yang terbuka. Boleh untuk semua anggota aktif.
    pub fn show_office_as(
        &self,
        view: OfficeView,
        reduce_motion: bool,
    ) -> Result<OfficePreferences, AppError> {
        self.change_office(|preferences| OfficePreferences { view, reduce_motion, ..preferences })
    }

    /// Menampilkan atau menyembunyikan tingkat dan XP agen. XP tetap dicatat.
    pub fn show_xp(&self, show_xp: bool) -> Result<OfficePreferences, AppError> {
        self.change_office(|preferences| OfficePreferences { show_xp, ..preferences })
    }

    fn change_office(
        &self,
        change: impl FnOnce(OfficePreferences) -> OfficePreferences,
    ) -> Result<OfficePreferences, AppError> {
        self.settle();
        let session = self.sessions.authorize(Need::Local)?;
        let mut open = self.open();
        let Open { info, workspace, .. } = open.as_mut().ok_or(StoreError::Missing)?;
        workspace.role_of(&session.principal().id)?.ok_or(StoreError::Missing)?;
        let wanted = change(info.office.preferences);
        info.office.preferences = workspace.save_office_preferences(&wanted, session.now_ms())?;
        Ok(info.office.preferences)
    }

    /// Waktu yang dipakai catatan pekerjaan.
    pub fn now_ms(&self) -> i64 {
        self.sessions.now_ms()
    }

    /// Model yang bisa dipilih untuk tugas. Yang terpasang di perangkat didahulukan.
    pub(crate) fn local_models(&self) -> Vec<Model> {
        let mut models = self.local.models();
        models.extend(self.gateway.models());
        models
    }

    /// Menyusun ulang isi layar setelah perubahan.
    fn refresh(&self, open: &mut Open) -> Result<(), AppError> {
        let inbox = Inbox::of(&open.workspace, open.capture.discarded)?;
        let telegram = Telegram::of(&open.workspace, &open.line)?;
        let (view, models) = (open.view.clone(), self.local_models());
        let stamp = open.workspace.stamp()?;
        let known = (stamp == open.stamp).then_some(&*open.info.board);
        let board = Board::of(&open.workspace, view, open.audit_is_intact, models, inbox, telegram, known)?;
        let board = Board { costs: open.workspace.costs(self.sessions.now_ms())?, ..board };
        open.stamp = stamp;
        open.view = board.view.clone();
        open.info.board = Arc::new(board);
        open.info.office.agents = open.workspace.agents()?;
        open.info.office.roles = open.workspace.roles()?;
        open.info.unsaved = self.unsaved();
        open.info.copies = self.copies_of(&open.info.id);
        open.info.copy_failure = *self.copy_failure.lock().unwrap_or_else(PoisonError::into_inner);
        Ok(())
    }

    pub fn opened(&self) -> Result<Option<OpenedWorkspace>, AppError> {
        self.settle();
        self.sessions.authorize(Need::Local)?;
        Ok(self.open().as_ref().map(|open| open.info.clone()))
    }

    /// Penandanya ditulis dulu, supaya file yang ditukar sesudah ini dikenali saat dibuka lagi.
    pub fn close_workspace(&self) {
        let Some(closed) = self.open().take() else { return };
        let _one = self.restoring.lock().unwrap_or_else(PoisonError::into_inner);
        let _ = closed.workspace.anchor(&*self.vault, self.now_ms());
    }

    /// Apakah kunci sebuah workspace masih ada di memori.
    pub fn holds_open_workspace(&self) -> bool {
        self.open().is_some()
    }

    fn provision(&self, session: &VerifiedSession, binding: &Binding) -> Result<Workspace, AppError> {
        let workspace = Workspace::create(&self.data_dir, &*self.vault, binding, session.now_ms())?;
        workspace.ensure_owner(session.principal(), session.now_ms())?;
        workspace.anchor(&*self.vault, session.now_ms())?;
        self.registry().activate_workspace(&binding.workspace_id)?;
        Ok(workspace)
    }

    /// Menutup workspace yang tidak lagi boleh terbuka karena sesi berakhir atau organisasi mencabut akses, dan
    /// mengakhiri run otomasi yang dihentikan.
    fn settle(&self) {
        let mut open = self.open();
        let Some(current) = &*open else { return };
        let account = self
            .sessions
            .status()
            .ok()
            .filter(|status| status.state.is_live())
            .and_then(|status| status.account.map(|account| account.id));
        let is_allowed = account
            .is_some_and(|account| self.registry().workspace_binding(&account, &current.info.id).is_ok());
        if !is_allowed {
            *open = None;
            return;
        }
        if let Some(current) = open.as_mut() {
            let is_halted = self.follow_stop(current);
            if current.line.expire(self.sessions.now_ms()) || is_halted {
                let _ = self.refresh(current);
            }
        }
    }

    fn open(&self) -> MutexGuard<'_, Option<Open>> {
        self.open.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn actor(session: &VerifiedSession) -> Actor<'_> {
    Actor {
        principal_id: &session.principal().id,
        session_id: session.session_id(),
        now_ms: session.now_ms(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Hasil contoh tidak boleh dikira pekerjaan model.
    #[test]
    fn a_model_is_only_simulated_on_request() {
        assert_eq!(gateway(true).models()[0].scope, SIMULATION);
        assert!(gateway(false).models().is_empty());
    }
}
