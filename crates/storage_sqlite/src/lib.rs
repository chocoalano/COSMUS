//! Registry dan database workspace terenkripsi. Urutan pembukaan koneksi mengikuti `docs/03-database.md`.

mod accounts;
mod agents;
mod anchor;
mod audit;
mod automation;
mod backup;
mod chat;
mod cloud;
mod connection;
mod connectors;
mod control;
mod copies;
mod costs;
mod crew;
mod documents;
mod events;
mod films;
mod guests;
mod history;
mod inbox;
mod learned;
mod ledger;
mod models;
mod orders;
mod phrases;
#[cfg(feature = "pilot")]
mod pilot;
mod plans;
mod removal;
mod replies;
mod reports;
mod schedules;
mod settings;
mod telegram;
mod vigils;
mod work;
mod workspaces;

use std::{
    cell::Cell,
    collections::BTreeMap,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

use cosmus_approval::{Barred, Denied, PlanError};
use cosmus_notifications::RuleError;
use cosmus_secure_store::{DataKey, KeyError, Vault, database_key, open_artifact, seal_artifact, stored_key};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, params};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

pub use accounts::{Principal, SignIn, StoredSession};
pub use agents::{
    Agent, AgentDraft, AgentLoad, AgentRole, CrewError, HandOver, NewAgent, NewRole, RoleDraft,
};
pub use anchor::{Continuity, Head};
pub use audit::AuditEntry;
pub use automation::{
    Allowance, AppGrant, Ask, AskedReport, Flow, FlowStep, Made, NOTHING_LEFT, NewProof, ReadText, StepEnd,
    Verdict, Workflow, WorkflowVersion,
};
pub use backup::{BackupState, Restored, StagedBackup, is_strong};
pub use chat::{Does, FoundTask};
pub use cloud::{CloudModel, EgressRefusal, NewConnection};
pub use connection::prepare_dir;
pub use connectors::{
    CallBegin, Connector, ConnectorTool, MissionCall, MissionJob, MissionRun, NewConnector, NewMission,
    ServiceEnd, ToolChoice, ToolNews,
};
pub use control::{Begin, ControlEnd, ControlJob, ControlRun, ControlStep, NewControl, SentRound};
pub use copies::{CopyKind, LocalCopy, local_copies, prune_copies};
pub use costs::Costs;
pub use crew::Checked;
pub use documents::{Document, Hit, NewDocument, Version};
pub use events::Outcome;
pub use films::{Film, Frame};
pub use guests::Guest;
pub use history::{Activity, ActivityFilter, ActivityKind, ActivityPage, Pulse, Subject};
pub use inbox::{
    News, Notification, NotificationSource, Place, Received, Rule, RuleAction, RuleDraft, RuleMatch, Waiting,
};
pub use ledger::{Call, CallEnd, Ledger, LedgerEntry, LedgerFilter, Recorded, Usage};
pub use models::{
    InstalledModel, LoadCheck, NewModel, NewTransfer, Origin, Transfer, TransferSource, TransferState,
};
pub use orders::{Order, Unfound};
pub use phrases::Phrase;
#[cfg(feature = "pilot")]
pub use pilot::{ConsentEntry, DeliveryStep, LicenseEntry, PilotStore};
pub use plans::{AppSight, Sight, Suggestion};
pub use removal::{Affected, Archive, ArchivedTask, Impact, Item};
pub use replies::Draft;
pub use reports::{DueReport, Lack, Reading, ReportOf, Wanted, app_to_read};
pub use schedules::{Deed, Fire, Follower, NewSchedule, Planned, PlannedTask, Schedule};
pub use settings::{DeviceSettings, Guide, GuidePart, OfficePreferences};
pub use telegram::{BotLink, Button, ChatMessage, ChatPairing, Handled, Outgoing, ReportPolicy, SendEnd};
pub use vigils::{VigilEnd, VigilRun};
pub use work::{
    Actor, Assignment, CHECKED_RESULT, Cancel, Change, Colleague, Finish, How, Input, InputKind, Job,
    JobRole, Limits, ModelProfile, NewProfile, NewReview, Prerequisite, Project, ReadyWork, Review, Revision,
    Run, RunRequest, Source, Task, TaskDetail, TaskDraft, Terms, UsedSource,
};
pub use workspaces::{NewWorkspace, WorkspaceEntry};

const REGISTRY_MIGRATIONS: &[&str] = &[
    include_str!("../migrations/registry/0001_awal.sql"),
    include_str!("../migrations/registry/0002_pengaturan.sql"),
    include_str!("../migrations/registry/0003_model_lokal.sql"),
    include_str!("../migrations/registry/0004_tetap_menyala.sql"),
    include_str!("../migrations/registry/0005_perkenalan.sql"),
    include_str!("../migrations/registry/0006_sambungan.sql"),
    include_str!("../migrations/registry/0007_penghentian.sql"),
    include_str!("../migrations/registry/0008_hapus.sql"),
    include_str!("../migrations/registry/0009_pemberitahuan.sql"),
    include_str!("../migrations/registry/0010_suara.sql"),
    include_str!("../migrations/registry/0011_tenang.sql"),
    include_str!("../migrations/registry/0012_panduan.sql"),
];
const WORKSPACE_MIGRATIONS: &[&str] = &[
    include_str!("../migrations/workspace/0001_inti.sql"),
    include_str!("../migrations/workspace/0002_otomasi.sql"),
    include_str!("../migrations/workspace/0003_pekerjaan.sql"),
    include_str!("../migrations/workspace/0004_cloud.sql"),
    include_str!("../migrations/workspace/0005_run_otomasi.sql"),
    include_str!("../migrations/workspace/0006_inbox.sql"),
    include_str!("../migrations/workspace/0007_telegram.sql"),
    include_str!("../migrations/workspace/0008_alamat.sql"),
    include_str!("../migrations/workspace/0009_layar.sql"),
    include_str!("../migrations/workspace/0010_kehadiran_cloud.sql"),
    include_str!("../migrations/workspace/0011_sambungan.sql"),
    include_str!("../migrations/workspace/0012_hasil_terpotong.sql"),
    include_str!("../migrations/workspace/0013_lanjutan.sql"),
    include_str!("../migrations/workspace/0014_hapus.sql"),
    include_str!("../migrations/workspace/0015_jadwal.sql"),
    include_str!("../migrations/workspace/0016_tenggat.sql"),
    include_str!("../migrations/workspace/0017_agen_dan_peran.sql"),
    include_str!("../migrations/workspace/0018_laporan_run.sql"),
    include_str!("../migrations/workspace/0019_telegram_tim.sql"),
    include_str!("../migrations/workspace/0020_lanjutkan_tugas.sql"),
    include_str!("../migrations/workspace/0021_langsung_baca.sql"),
    include_str!("../migrations/workspace/0022_alur_tim.sql"),
    include_str!("../migrations/workspace/0023_balasan.sql"),
    include_str!("../migrations/workspace/0024_pengetahuan.sql"),
    include_str!("../migrations/workspace/0025_kendali.sql"),
    include_str!("../migrations/workspace/0026_biaya.sql"),
    include_str!("../migrations/workspace/0027_pantau.sql"),
    include_str!("../migrations/workspace/0028_connector.sql"),
    include_str!("../migrations/workspace/0029_agen_luar.sql"),
    include_str!("../migrations/workspace/0030_rekam_layar.sql"),
    include_str!("../migrations/workspace/0031_frasa.sql"),
];

/// Jumlah migrasi yang dikenal build ini untuk setiap database. Data yang lebih maju dari ini ditolaknya.
pub fn schemas() -> BTreeMap<String, usize> {
    let known = [
        ("registry", REGISTRY_MIGRATIONS),
        ("workspace", WORKSPACE_MIGRATIONS),
        #[cfg(feature = "pilot")]
        ("pilot", pilot::MIGRATIONS),
    ];
    known.into_iter().map(|(name, migrations)| (name.to_owned(), migrations.len())).collect()
}

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("vault OS tidak tersedia atau terkunci")]
    VaultUnavailable,
    #[error("data ada, tetapi kuncinya tidak ada di vault")]
    KeyLost,
    #[error("kunci di vault tidak cocok dengan data")]
    WrongKey,
    #[error("file database tidak terenkripsi")]
    NotEncrypted,
    #[error("mesin database berjalan tanpa enkripsi atau tanpa pelindung skema")]
    EngineUnsafe,
    #[error("data berasal dari versi COSMUS yang lebih baru")]
    SchemaTooNew,
    #[error("isi workspace bukan milik organisasi ini")]
    BindingMismatch,
    #[error("organisasi ini tidak lagi memberi akses")]
    TenantAccessLost,
    #[error("kunci permintaan sudah dipakai untuk isi yang berbeda")]
    RequestConflict,
    #[error("judul kosong, terlalu panjang, atau memuat karakter tersembunyi")]
    InvalidTitle,
    #[error("waktunya harus 1 sampai 60 menit")]
    InvalidSetting,
    #[error("data sudah berubah sejak terakhir dibaca")]
    VersionConflict,
    #[error("ID workspace atau artefak tidak sah")]
    InvalidWorkspaceId,
    #[error("sesi tidak ada atau sudah ditutup")]
    SessionClosed,
    #[error("file sudah ada")]
    AlreadyExists,
    #[error("tidak ditemukan")]
    Missing,
    #[error("tindakan ini tidak berlaku untuk keadaan sekarang")]
    InvalidState,
    #[error("teks yang dibaca dari aplikasinya sudah dihapus sesudah masa simpannya")]
    TextGone,
    #[error("waktu yang dipilih sudah lewat atau tidak pernah tiba")]
    NeverDue,
    #[error("tugas lain masih menunggu tugas ini")]
    StillNeeded,
    #[error("nama yang diketik tidak sama")]
    NameMismatch,
    #[error("prasyaratnya belum disetujui")]
    PrerequisitesOpen,
    #[error("prasyarat membentuk lingkaran")]
    DependencyLoop,
    #[error("teks kosong, terlalu panjang, atau memuat karakter yang tidak bisa ditampilkan")]
    InvalidText,
    #[error("cuplikan di luar dokumen, terlalu panjang, atau terlalu banyak")]
    InvalidExcerpt,
    #[error("isi database tidak bisa dibaca")]
    DamagedRow,
    #[error("passphrase terlalu pendek atau terlalu mudah ditebak")]
    WeakPassphrase,
    #[error("data ini lebih lama dari yang terakhir dipakai di perangkat ini")]
    RolledBack,
    #[error("catatan audit workspace ini pernah diubah")]
    AuditBroken,
    #[error("passphrase salah, atau file cadangannya rusak")]
    BackupRefused,
    #[error("cadangan ini dibuat akun lain")]
    BackupNotYours,
    #[error("artefaknya terlalu banyak untuk satu paket cadangan")]
    BackupTooLarge,
    #[error("artefak rusak, dipindah, atau bukan milik workspace ini")]
    ArtifactDamaged,
    #[error("ID model tidak sah, atau region tidak sesuai dengan providernya")]
    InvalidConnection,
    #[error("model ini sudah terhubung, atau ruang kerja ini sudah punya bot lain")]
    AlreadyConnected,
    #[error("bot ini sudah dipakai ruang kerja lain di perangkat ini")]
    BotTaken,
    #[error("terlalu banyak run yang menunggu")]
    QueueFull,
    #[error(transparent)]
    Crew(#[from] CrewError),
    #[error(transparent)]
    Egress(#[from] EgressRefusal),
    #[error(transparent)]
    Denied(#[from] Denied),
    #[error(transparent)]
    Barred(#[from] Barred),
    #[error(transparent)]
    Plan(#[from] PlanError),
    #[error(transparent)]
    Rule(#[from] RuleError),
    #[error("database sedang dipakai penulis lain")]
    Busy,
    #[error("penyimpanan gagal: {0}")]
    Io(#[from] std::io::Error),
    #[error("database gagal: {0}")]
    Database(#[from] rusqlite::Error),
}

impl StoreError {
    /// Penyimpanannya sendiri yang gagal, jadi permintaan yang sama boleh dicoba lagi.
    pub const fn is_storage_down(&self) -> bool {
        matches!(self, Self::Database(_) | Self::Io(_) | Self::Busy)
    }

    /// Disknya penuh atau hanya bisa dibaca. Data yang sudah ada tetap utuh dan bisa dibaca.
    pub fn is_out_of_room(&self) -> bool {
        match self {
            Self::Io(error) => matches!(
                error.kind(),
                ErrorKind::StorageFull | ErrorKind::QuotaExceeded | ErrorKind::ReadOnlyFilesystem
            ),
            Self::Database(error) => {
                matches!(error.sqlite_error_code(), Some(ErrorCode::DiskFull | ErrorCode::ReadOnly))
            }
            _ => false,
        }
    }
}

impl From<KeyError> for StoreError {
    fn from(error: KeyError) -> Self {
        match error {
            KeyError::VaultUnavailable | KeyError::NoRandomness => Self::VaultUnavailable,
            KeyError::Lost => Self::KeyLost,
            KeyError::Corrupt | KeyError::Different => Self::WrongKey,
        }
    }
}

/// Database tingkat perangkat: akun, tenant, sesi, dan rute workspace.
pub struct Registry {
    conn: Connection,
    audit_key: DataKey,
    /// Penghentian otomasi yang sudah diminta tetapi belum bisa ditulis, misalnya karena disk penuh.
    unwritten_stop: Cell<bool>,
    is_continuous: Cell<bool>,
}

impl Registry {
    /// Membuka registry, atau membuatnya bila perangkat ini belum punya.
    pub fn open(data_dir: &Path, vault: &dyn Vault) -> Result<Self, StoreError> {
        let path = data_dir.join("registry.db");
        let key = database_key(vault, "registry", &path)?;
        connection::prepare_dir(data_dir)?;
        let conn = connection::open(&path, &key).map_err(damaged)?;
        let answer = conn.query_row("PRAGMA quick_check(1)", [], |row| row.get::<_, String>(0));
        if answer.map_err(|error| damaged(error.into()))? != "ok" {
            return Err(StoreError::DamagedRow);
        }
        connection::migrate(&conn, REGISTRY_MIGRATIONS)?;
        let registry = Self {
            conn,
            audit_key: key.derive("audit/v1"),
            unwritten_stop: Cell::new(false),
            is_continuous: Cell::new(false),
        };
        registry.is_continuous.set(registry.continuity(vault)? != Continuity::Broken);
        Ok(registry)
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Dibuka saat disk penuh, jadi belum ada yang bisa ditulis.
    pub fn is_read_only(&self) -> bool {
        self.conn.is_readonly(rusqlite::MAIN_DB).unwrap_or(false)
    }

    /// Membuka lagi registry yang tadinya hanya bisa dibaca. Penghentian yang belum tertulis ikut terbawa.
    pub fn reopen(&mut self, data_dir: &Path, vault: &dyn Vault) -> Result<(), StoreError> {
        let fresh = Self::open(data_dir, vault)?;
        if !fresh.is_read_only() {
            fresh.unwritten_stop.set(self.unwritten_stop.get());
            *self = fresh;
        }
        Ok(())
    }

    /// Memindahkan registry yang tidak bisa dibuka supaya daftar baru bisa dibuat. Semua sesi ikut ditinggalkan, jadi
    /// tidak ada yang terbuka tanpa login baru.
    pub fn set_aside(data_dir: &Path, vault: &dyn Vault, now_ms: i64) -> Result<(), StoreError> {
        let unavailable = |_| StoreError::VaultUnavailable;
        if let Err(KeyError::Corrupt) = stored_key(vault, "registry") {
            let old = vault.read("registry").map_err(unavailable)?.unwrap_or_default();
            vault.write(&format!("registry.lama-{now_ms}"), &old).map_err(unavailable)?;
            vault.delete("registry").map_err(unavailable)?;
        }
        // File utamanya terakhir, sehingga proses yang mati di tengahnya mengulang dari awal.
        for name in ["registry.db-wal", "registry.db-shm", "registry.db"] {
            let from = data_dir.join(name);
            match fs::rename(&from, data_dir.join(format!("{name}.lama-{now_ms}"))) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
                _ => {}
            }
        }
        Ok(())
    }
}

/// Isi yang tidak bisa dibaca SQLite dibedakan dari disk yang gagal, karena jalan keluarnya lain.
fn damaged(error: StoreError) -> StoreError {
    match error {
        StoreError::Database(error)
            if matches!(
                error.sqlite_error_code(),
                Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            ) =>
        {
            StoreError::DamagedRow
        }
        other => other,
    }
}

/// Pemilik sebuah workspace. Berasal dari registry dan sesi SSO, tidak pernah dari payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub workspace_id: String,
    pub issuer: String,
    pub tenant_id: String,
}

pub struct Workspace {
    conn: Connection,
    key: DataKey,
    audit_key: DataKey,
    artifacts: PathBuf,
}

impl Workspace {
    /// Membuat workspace, atau melanjutkan pembuatan yang terhenti. Data yang sudah ada tidak ditimpa.
    pub fn create(
        data_dir: &Path,
        vault: &dyn Vault,
        binding: &Binding,
        now_ms: i64,
    ) -> Result<Self, StoreError> {
        let path = workspace_path(data_dir, &binding.workspace_id)?;
        let key = database_key(vault, &dek_name(&binding.workspace_id), &path)?;
        connection::prepare_dir(data_dir)?;
        connection::prepare_dir(&data_dir.join("workspaces"))?;
        connection::prepare_dir(path.parent().expect("path workspace selalu punya folder"))?;
        let conn = connection::open(&path, &key)?;
        connection::migrate(&conn, WORKSPACE_MIGRATIONS)?;
        conn.execute(
            "INSERT INTO workspace_meta (slot, workspace_id, issuer, tenant_id, created_at_ms) \
             VALUES (1, ?1, ?2, ?3, ?4) ON CONFLICT DO NOTHING",
            params![binding.workspace_id, binding.issuer, binding.tenant_id, now_ms],
        )?;
        check_binding(&conn, binding)?;
        Ok(Self { conn, audit_key: key.derive("audit/v1"), key, artifacts: path.with_file_name("artifacts") })
    }

    pub fn open(data_dir: &Path, vault: &dyn Vault, binding: &Binding) -> Result<Self, StoreError> {
        let path = workspace_path(data_dir, &binding.workspace_id)?;
        if !fs::exists(&path)? {
            return Err(StoreError::Missing);
        }
        let key = stored_key(vault, &dek_name(&binding.workspace_id))?.ok_or(StoreError::KeyLost)?;
        let conn = connection::open(&path, &key)?;
        if connection::is_behind(&conn, WORKSPACE_MIGRATIONS)? {
            copies::keep_before_upgrade(&conn, &key, data_dir, &binding.workspace_id)?;
        }
        Self::with(conn, key, &path, binding)
    }

    /// Pemilik yang tertulis di sebuah database, sebelum ada yang menyatakan siapa pemiliknya.
    fn binding_at(path: &Path, key: &DataKey) -> Result<Option<Binding>, StoreError> {
        if !fs::exists(path)? {
            return Ok(None);
        }
        stored_binding(&connection::open(path, key)?)
    }

    fn at(path: &Path, key: DataKey, binding: &Binding) -> Result<Self, StoreError> {
        Self::with(connection::open(path, &key)?, key, path, binding)
    }

    fn with(conn: Connection, key: DataKey, path: &Path, binding: &Binding) -> Result<Self, StoreError> {
        connection::migrate(&conn, WORKSPACE_MIGRATIONS)?;
        check_binding(&conn, binding)?;
        Ok(Self { conn, audit_key: key.derive("audit/v1"), key, artifacts: path.with_file_name("artifacts") })
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Dibuka saat disk penuh tanpa file baru. Koneksinya perlu dibuka lagi sebelum ada yang bisa ditulis.
    pub fn is_read_only(&self) -> bool {
        self.conn.is_readonly(rusqlite::MAIN_DB).unwrap_or(false)
    }

    /// Berubah setiap kali ada yang ditulis ke database ini, juga lewat koneksi lain.
    pub fn stamp(&self) -> Result<(i64, u64), StoreError> {
        let others = self.conn.pragma_query_value(None, "data_version", |row| row.get(0))?;
        Ok((others, self.conn.total_changes()))
    }

    pub fn id(&self) -> Result<String, StoreError> {
        Ok(stored_binding(&self.conn)?.ok_or(StoreError::BindingMismatch)?.workspace_id)
    }

    /// Salinan konsisten lewat Backup API, terenkripsi dengan DEK yang sama. File yang sudah ada tidak ditimpa.
    pub fn snapshot_to(&self, destination: &Path) -> Result<(), StoreError> {
        connection::snapshot(&self.conn, &self.key, destination)
    }

    /// Menyimpan artefak baru. Yang sudah ada tidak ditimpa, dan isi yang setengah tertulis tidak pernah terbaca.
    pub fn write_artifact(&self, id: &str, content: &[u8]) -> Result<(), StoreError> {
        self.seal_in(&self.artifacts, id, content)
    }

    pub fn read_artifact(&self, id: &str) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        self.open_in(&self.artifacts, id)
    }

    fn seal_in(&self, folder: &Path, id: &str, content: &[u8]) -> Result<(), StoreError> {
        let path = sealed_path(folder, id)?;
        connection::prepare_dir(folder)?;
        if path.symlink_metadata().is_ok() {
            return Err(StoreError::AlreadyExists);
        }
        let sealed = seal_artifact(&self.key, id, content)?;
        let part = path.with_extension("part");
        match fs::remove_file(&part) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        let mut file = connection::create_private(&part)?;
        file.write_all(&sealed)?;
        file.sync_all()?;
        fs::rename(&part, &path)?;
        Ok(())
    }

    fn open_in(&self, folder: &Path, id: &str) -> Result<Zeroizing<Vec<u8>>, StoreError> {
        let stored = match fs::read(sealed_path(folder, id)?) {
            Err(error) if error.kind() == ErrorKind::NotFound => return Err(StoreError::Missing),
            stored => stored?,
        };
        open_artifact(&self.key, id, &stored).map_err(|_| StoreError::ArtifactDamaged)
    }
}

fn sealed_path(folder: &Path, id: &str) -> Result<PathBuf, StoreError> {
    if is_uuid(id) { Ok(folder.join(id)) } else { Err(StoreError::InvalidWorkspaceId) }
}

fn check_binding(conn: &Connection, binding: &Binding) -> Result<(), StoreError> {
    if stored_binding(conn)?.as_ref() == Some(binding) { Ok(()) } else { Err(StoreError::BindingMismatch) }
}

fn stored_binding(conn: &Connection) -> Result<Option<Binding>, StoreError> {
    Ok(conn
        .query_row("SELECT workspace_id, issuer, tenant_id FROM workspace_meta WHERE slot = 1", [], |row| {
            Ok(Binding { workspace_id: row.get(0)?, issuer: row.get(1)?, tenant_id: row.get(2)? })
        })
        .optional()?)
}

/// Kata yang tidak dikenal berarti datanya rusak atau dari versi lain, jadi pembacaannya gagal.
pub(crate) fn word<T>(row: &Row<'_>, column: usize, parse: fn(&str) -> Option<T>) -> rusqlite::Result<T> {
    let text: String = row.get(column)?;
    parse(&text).ok_or(rusqlite::Error::InvalidQuery)
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub(crate) fn hex_digest(text: &str) -> String {
    hex(&Sha256::digest(text))
}

/// Salinan kunci selalu disengaja, jadi `DataKey` tidak punya `Clone`.
pub(crate) fn same_key(key: &DataKey) -> DataKey {
    DataKey::from_bytes(*key.expose())
}

fn dek_name(workspace_id: &str) -> String {
    format!("workspace/{workspace_id}")
}

/// Path dibentuk hanya dari UUID huruf kecil, sehingga nilai lain tidak bisa keluar dari folder data.
fn workspace_path(data_dir: &Path, id: &str) -> Result<PathBuf, StoreError> {
    if !is_uuid(id) {
        return Err(StoreError::InvalidWorkspaceId);
    }
    Ok(data_dir.join("workspaces").join(id).join("workspace.db"))
}

fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.bytes().enumerate().all(|(i, byte)| match i {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => matches!(byte, b'0'..=b'9' | b'a'..=b'f'),
        })
}
