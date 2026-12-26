//! Model GGUF di registry: antrean pemindahan, file terpasang, dan hasil uji load. AC-08, AC-09, AC-35.

mod common;

use common::{ISSUER, MemoryVault, T0, registry_as_of};
use cosmus_domain::{Tenant, Theme, model::Needs};
use cosmus_storage_sqlite::{
    Actor, DeviceSettings, LoadCheck, NewModel, NewTransfer, NewWorkspace, Origin, Registry, SignIn,
    StoreError, TransferSource, TransferState,
};
use rusqlite::Connection;

const SHA: &str = "9465e63a22add5354d9bb4b99e90117043c7124007664907259bd16d043bb031";
const OTHER: &str = "061b54daade076b5d3362dac252678d17da8c68f07560be70818cace6590cb1a";
const NEEDS: Needs = Needs { weights: 1_000, kv_per_token: 10, max_context: 4_096 };

struct Device {
    dir: tempfile::TempDir,
    vault: MemoryVault,
    registry: Registry,
    owner: String,
    workspace: String,
}

impl Device {
    fn new() -> Self {
        let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
        let registry = Registry::open(dir.path(), &vault).unwrap();
        let tenant = Tenant {
            id: "t-1".into(),
            slug: "t-1".into(),
            name: "PT Satu".into(),
            is_admin: false,
            permissions: vec![],
        };
        registry
            .sign_in(&SignIn {
                session_id: "s-1",
                refresh_ref: "session/s-1",
                issuer: ISSUER,
                subject: "akun-1",
                name: None,
                email: None,
                tenants: &[tenant],
                auth_time_s: T0 / 1000,
                now_ms: T0,
            })
            .unwrap();
        let owner = registry.current_session().unwrap().unwrap().principal;
        let workspace = registry
            .plan_workspace(&NewWorkspace {
                owner: &owner,
                session_id: "s-1",
                tenant_id: "t-1",
                title: "Studio",
                request_key: "k",
                now_ms: T0,
            })
            .unwrap();
        Self { dir, vault, registry, owner: owner.id, workspace }
    }

    fn by(&self) -> Actor<'_> {
        Actor { principal_id: &self.owner, session_id: "s-1", now_ms: T0 }
    }

    fn begin(&self, source: &TransferSource) -> Result<String, StoreError> {
        let sha256 = matches!(source, TransferSource::Catalog(_)).then_some(SHA);
        let new = NewTransfer { workspace_id: &self.workspace, source, expected: Some(1_000), sha256 };
        self.registry.begin_transfer(&self.by(), &new)
    }

    fn state(&self, id: &str) -> TransferState {
        self.registry.transfer(id).unwrap().state
    }

    /// Satu pemindahan sampai modelnya terpasang.
    fn install(&self, source: &TransferSource, sha256: &str) -> String {
        let id = self.begin(source).unwrap();
        assert_eq!(self.registry.claim_transfer(true, T0).unwrap().unwrap().id, id);
        self.registry.move_transfer(&id, TransferState::Verifying, None, T0).unwrap();
        self.registry.install_model(&id, &model(sha256), T0).unwrap()
    }

    fn events(&self, action: &str) -> Vec<String> {
        let sql = "SELECT details_json FROM security_events WHERE action = ?1 ORDER BY sequence";
        let mut found = self.registry.connection().prepare(sql).unwrap();
        found.query_map([action], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
    }

    fn count(&self, table: &str) -> i64 {
        let sql = format!("SELECT count(*) FROM {table}");
        self.registry.connection().query_row(&sql, [], |row| row.get(0)).unwrap()
    }
}

fn catalog(id: &str) -> TransferSource {
    TransferSource::Catalog(id.into())
}

fn import(name: &str) -> TransferSource {
    TransferSource::Import(name.into())
}

fn model(sha256: &str) -> NewModel<'_> {
    NewModel {
        title: "Qwen3 0.6B",
        architecture: "qwen3",
        quantization: Some("Q8_0"),
        origin: Some(Origin { repo: "Qwen/Qwen3-0.6B-GGUF".into(), revision: "2374".into() }),
        license: Some("Apache-2.0"),
        file_name: "Qwen3-0.6B-Q8_0.gguf",
        sha256,
        size: 1_000,
        needs: Some(NEEDS),
    }
}

#[test]
fn a_download_becomes_an_installed_model() {
    let device = Device::new();
    let registry = &device.registry;
    let id = device.begin(&catalog("qwen3-0.6b")).unwrap();
    let queued = registry.transfer(&id).unwrap();
    assert_eq!((queued.state, queued.received, queued.expected), (TransferState::Queued, 0, Some(1_000)));
    assert_eq!((queued.source, queued.sha256.as_deref()), (catalog("qwen3-0.6b"), Some(SHA)));

    assert_eq!(registry.claim_transfer(true, T0).unwrap().unwrap().state, TransferState::Running);
    assert!(registry.claim_transfer(true, T0).unwrap().is_none(), "satu per satu");
    registry.note_progress(&id, 400, T0 + 1).unwrap();
    assert_eq!(registry.transfer(&id).unwrap().received, 400);
    registry.move_transfer(&id, TransferState::Verifying, None, T0 + 2).unwrap();
    let model_id = registry.install_model(&id, &model(SHA), T0 + 3).unwrap();

    assert_eq!(device.state(&id), TransferState::Ready);
    assert!(registry.transfers().unwrap().is_empty(), "yang selesai tidak lagi di antrean");
    let installed = registry.models().unwrap().remove(0);
    assert_eq!((installed.id.as_str(), installed.sha256.as_str(), installed.size), (&*model_id, SHA, 1_000));
    assert_eq!(installed.needs, Some(NEEDS));
    assert_eq!(installed.origin.unwrap().repo, "Qwen/Qwen3-0.6B-GGUF");
    assert!(installed.check.is_none(), "belum pernah diuji load");
    assert!(device.events("model.installed")[0].contains(SHA));
}

/// Dua klik pada tombol yang sama tidak mengunduh dua kali, juga bila kodenya dilewati.
#[test]
fn one_source_has_one_live_transfer() {
    let device = Device::new();
    let first = device.begin(&catalog("qwen3-0.6b")).unwrap();
    assert!(matches!(device.begin(&catalog("qwen3-0.6b")), Err(StoreError::AlreadyExists)));
    let copied = device.registry.connection().execute(
        "INSERT INTO model_transfers SELECT 'x', initiated_workspace_id, source_kind, source_locator_json, 'paused', \
         0, NULL, NULL, NULL, NULL, 1 FROM model_transfers",
        [],
    );
    assert!(copied.unwrap_err().to_string().contains("UNIQUE"));
    device.begin(&catalog("qwen3-1.7b")).unwrap();
    device.registry.move_transfer(&first, TransferState::Cancelled, None, T0).unwrap();
    device.begin(&catalog("qwen3-0.6b")).unwrap();
}

#[test]
fn a_transfer_only_moves_in_ways_that_make_sense() {
    use TransferState::{Cancelled, Failed, Paused, Queued, Ready, Running, Verifying};
    let device = Device::new();
    let id = device.begin(&catalog("qwen3-0.6b")).unwrap();
    let go = |to, code| device.registry.move_transfer(&id, to, code, T0);
    let refused = |to| assert!(matches!(go(to, None), Err(StoreError::InvalidState)), "{to:?}");
    // Mulai berjalan hanya lewat antrean, dan selesai hanya lewat pemasangan.
    for to in [Running, Ready, Verifying, Queued] {
        refused(to);
    }
    go(Paused, None).unwrap();
    assert!(device.registry.claim_transfer(true, T0).unwrap().is_none(), "yang dijeda tidak berjalan");
    for to in [Verifying, Failed, Ready, Running] {
        refused(to);
    }
    go(Queued, None).unwrap();
    device.registry.claim_transfer(true, T0).unwrap().unwrap();
    go(Paused, None).unwrap();
    assert!(matches!(device.registry.note_progress(&id, 9, T0), Err(StoreError::InvalidState)));
    go(Queued, None).unwrap();
    device.registry.claim_transfer(true, T0).unwrap().unwrap();
    go(Failed, Some("INSUFFICIENT_DISK")).unwrap();
    let failed = device.registry.transfers().unwrap().remove(0);
    assert_eq!((failed.state, failed.error.as_deref()), (Failed, Some("INSUFFICIENT_DISK")));
    go(Queued, None).unwrap();
    assert_eq!(device.registry.transfer(&id).unwrap().error, None, "percobaan baru mulai tanpa error lama");
    go(Cancelled, None).unwrap();
    for to in [Queued, Running, Paused, Verifying, Failed, Ready] {
        refused(to);
    }
    assert!(matches!(device.registry.install_model(&id, &model(SHA), T0), Err(StoreError::InvalidState)));
    assert_eq!(device.count("model_files"), 0);
}

/// Sesi yang belum segar tidak boleh memakai jaringan, tetapi impor tetap berjalan.
#[test]
fn an_import_does_not_wait_for_a_download_that_may_not_start() {
    let device = Device::new();
    let download = device.begin(&catalog("qwen3-0.6b")).unwrap();
    let imported = device.begin(&import("model.gguf")).unwrap();
    let claimed = || device.registry.claim_transfer(false, T0).unwrap().map(|transfer| transfer.id);
    assert_eq!((claimed(), claimed()), (Some(imported), None));
    assert_eq!(device.registry.claim_transfer(true, T0).unwrap().unwrap().id, download);
}

/// Letak file impor tidak disimpan, jadi impor yang gagal harus dipilih ulang.
#[test]
fn a_failed_import_cannot_be_repeated() {
    let device = Device::new();
    let id = device.begin(&import("model.gguf")).unwrap();
    device.registry.move_transfer(&id, TransferState::Failed, Some("FILE_DAMAGED"), T0).unwrap();
    let again = device.registry.move_transfer(&id, TransferState::Queued, None, T0);
    assert!(matches!(again, Err(StoreError::InvalidState)));
    device.registry.move_transfer(&id, TransferState::Cancelled, None, T0).unwrap();
}

#[test]
fn the_same_file_is_one_model() {
    let device = Device::new();
    let first = device.install(&catalog("qwen3-0.6b"), SHA);
    let again = device.install(&import("salinan.gguf"), SHA);
    assert_eq!(first, again);
    assert_eq!(device.registry.models().unwrap().len(), 1);
    assert_ne!(device.install(&import("lain.gguf"), OTHER), first);
}

/// Aplikasi mati di tengah jalan. Unduhan bisa dilanjutkan, sedangkan impor tidak.
#[test]
fn interrupted_transfers_are_settled_when_the_app_starts() {
    let device = Device::new();
    let download = device.begin(&catalog("qwen3-0.6b")).unwrap();
    device.registry.claim_transfer(true, T0).unwrap().unwrap();
    device.registry.note_progress(&download, 700, T0).unwrap();
    let waiting = device.begin(&catalog("qwen3-1.7b")).unwrap();
    let imported = device.begin(&import("model.gguf")).unwrap();
    let broken = device.begin(&import("lain.gguf")).unwrap();
    device.registry.move_transfer(&broken, TransferState::Failed, Some("FILE_DAMAGED"), T0).unwrap();

    let registry = Registry::open(device.dir.path(), &device.vault).unwrap();
    assert_eq!(registry.recover_transfers(T0 + 1).unwrap(), std::slice::from_ref(&imported));
    let state = |id: &str| registry.transfer(id).unwrap();
    assert_eq!((state(&download).state, state(&download).received), (TransferState::Paused, 700));
    assert_eq!(state(&waiting).state, TransferState::Paused);
    assert_eq!(state(&imported).error.as_deref(), Some("INTERRUPTED"));
    assert_eq!(state(&broken).error.as_deref(), Some("FILE_DAMAGED"));
    assert_eq!(registry.recover_transfers(T0 + 2).unwrap(), Vec::<String>::new());
}

#[test]
fn the_latest_load_check_counts() {
    let device = Device::new();
    let id = device.install(&catalog("qwen3-0.6b"), SHA);
    let check =
        |context, result| LoadCheck { runtime_build: "b13706".into(), context, result, checked_at_ms: T0 };
    let failed = check(8_192, Err("MEMORY_LIMIT".into()));
    device.registry.record_load_check(&id, &failed).unwrap();
    assert_eq!(device.registry.model(&id).unwrap().check, Some(failed));
    let passed = check(4_096, Ok(10_900));
    device.registry.record_load_check(&id, &passed).unwrap();
    assert_eq!(device.registry.model(&id).unwrap().check, Some(passed.clone()));
    for context in [0, 255, 32_769] {
        assert!(device.registry.record_load_check(&id, &check(context, Ok(1))).is_err(), "{context}");
    }
    assert!(device.registry.record_load_check("tidak-ada", &passed).is_err());
    assert_eq!(device.registry.model(&id).unwrap().check, Some(passed));
}

#[test]
fn removing_a_model_leaves_the_others() {
    let device = Device::new();
    let gone = device.install(&catalog("qwen3-0.6b"), SHA);
    let kept = device.install(&import("lain.gguf"), OTHER);
    let check =
        LoadCheck { runtime_build: "b13706".into(), context: 4_096, result: Ok(1), checked_at_ms: T0 };
    device.registry.record_load_check(&gone, &check).unwrap();
    assert_eq!(device.registry.remove_model(&device.by(), &gone).unwrap(), SHA);
    let left: Vec<String> = device.registry.models().unwrap().into_iter().map(|model| model.id).collect();
    assert_eq!(left, [kept]);
    let rows = ["model_files", "model_file_parts", "model_load_checks", "model_transfers"];
    assert_eq!(rows.map(|table| device.count(table)), [1, 1, 0, 1]);
    assert!(matches!(device.registry.remove_model(&device.by(), &gone), Err(StoreError::Missing)));
    assert!(device.events("model.removed")[0].contains(SHA));
    device.begin(&catalog("qwen3-0.6b")).unwrap();
}

/// Nama file bisa memuat nama orang atau proyek, jadi catatan keamanan hanya menyebut hash-nya.
#[test]
fn file_names_stay_out_of_the_security_record() {
    let device = Device::new();
    let id = device.install(&import("rahasia-klien-Budi.gguf"), SHA);
    device.registry.remove_model(&device.by(), &id).unwrap();
    let all: String = ["model.requested", "model.installed", "model.removed"]
        .into_iter()
        .flat_map(|action| {
            let found = device.events(action);
            assert_eq!(found.len(), 1, "{action}");
            found
        })
        .collect();
    assert!(!all.contains("Budi") && !all.contains("Qwen3 0.6B"), "{all}");
    assert!(device.registry.events_intact().unwrap());
}

#[test]
fn a_model_leaves_memory_after_one_to_sixty_minutes() {
    let device = Device::new();
    assert_eq!(device.registry.device_settings().unwrap().unload_model_after_minutes, 5);
    let wanted = |minutes| DeviceSettings {
        lock_after_minutes: 5,
        theme: Theme::Dark,
        unload_model_after_minutes: minutes,
        keep_running: false,
    };
    let save = |minutes| device.registry.save_device_settings(&device.owner, "s-1", &wanted(minutes), T0);
    for minutes in [0, 61] {
        assert!(matches!(save(minutes), Err(StoreError::InvalidSetting)), "{minutes}");
    }
    save(60).unwrap();
    assert_eq!(device.registry.device_settings().unwrap(), wanted(60));
}

fn schema(conn: &Connection) -> Vec<(String, Option<String>)> {
    let mut found = conn.prepare("SELECT name, sql FROM sqlite_master ORDER BY name").unwrap();
    found.query_map([], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect()
}

/// Registry dari M4 yang sudah berisi akun dan pengaturan.
#[test]
fn a_registry_from_the_second_version_is_upgraded_in_place() {
    let Device { dir, vault, registry: old, owner, .. } = Device::new();
    let settings = DeviceSettings { lock_after_minutes: 7, theme: Theme::Dark, ..DeviceSettings::default() };
    old.save_device_settings(&owner, "s-1", &settings, T0).unwrap();
    registry_as_of(old.connection(), 2);
    drop(old);

    let new = Registry::open(dir.path(), &vault).unwrap();
    assert_eq!(new.device_settings().unwrap(), settings);
    assert_eq!(new.current_session().unwrap().unwrap().principal.id, owner);
    let fresh = Registry::open(tempfile::tempdir().unwrap().path(), &MemoryVault::default()).unwrap();
    assert_eq!(schema(new.connection()), schema(fresh.connection()));
}

/// Registry dari M7: menutup jendela tetap berarti keluar sampai orangnya memilih lain.
#[test]
fn a_registry_from_the_third_version_still_quits_with_its_window() {
    let Device { dir, vault, registry: old, owner, .. } = Device::new();
    let settings = DeviceSettings { lock_after_minutes: 7, ..DeviceSettings::default() };
    old.save_device_settings(&owner, "s-1", &settings, T0).unwrap();
    registry_as_of(old.connection(), 3);
    drop(old);
    let new = Registry::open(dir.path(), &vault).unwrap();
    assert_eq!(new.device_settings().unwrap(), settings);
    let staying = DeviceSettings { keep_running: true, ..settings };
    new.save_device_settings(&owner, "s-1", &staying, T0).unwrap();
    assert_eq!(new.device_settings().unwrap(), staying);
    let fresh = Registry::open(tempfile::tempdir().unwrap().path(), &MemoryVault::default()).unwrap();
    assert_eq!(schema(new.connection()), schema(fresh.connection()));
}
