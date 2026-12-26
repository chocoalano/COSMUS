//! AC-28 dan bukti M0: data hanya terbuka dengan kunci dari vault, dan tidak pernah tertulis tanpa enkripsi.

mod common;

use std::{fs, path::Path};

use common::MemoryVault;
use cosmus_storage_sqlite::{Binding, Registry, StoreError, Workspace};

const MARKER: &str = "PENANDA-RAHASIA-7f3a";

fn binding(workspace: &str, tenant: &str) -> Binding {
    Binding { workspace_id: workspace.into(), issuer: "https://esas.contoh".into(), tenant_id: tenant.into() }
}

const WS1: &str = "0198f3a0-0000-7000-8000-000000000001";
const WS2: &str = "0198f3a0-0000-7000-8000-000000000002";

fn all_files(dir: &Path) -> Vec<(String, Vec<u8>)> {
    let mut found = Vec::new();
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            found.extend(all_files(&path));
        } else {
            found.push((path.display().to_string(), fs::read(&path).unwrap()));
        }
    }
    found
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn put_marker(ws: &Workspace) {
    ws.connection()
        .execute_batch(&format!(
            "INSERT INTO projects (id, name, status, version, created_at_ms, updated_at_ms) VALUES ('p1','{MARKER}','active',1,1,1);
             INSERT INTO documents VALUES ('d1','p1','{MARKER}','text',1,NULL);
             INSERT INTO document_versions VALUES ('v1','d1','p1',1,'isi {MARKER} selesai','{}',1,34);",
            "0".repeat(64)
        ))
        .unwrap();
}

#[test]
fn without_a_vault_nothing_opens_and_no_file_appears() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    vault.down.set(true);
    assert!(matches!(Registry::open(dir.path(), &vault), Err(StoreError::VaultUnavailable)));
    assert!(matches!(
        Workspace::create(dir.path(), &vault, &binding(WS1, "t1"), 1),
        Err(StoreError::VaultUnavailable)
    ));
    assert_eq!(all_files(dir.path()), []);
}

#[test]
fn no_file_shows_its_content_including_wal_and_snapshot() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    let _registry = Registry::open(dir.path(), &vault).unwrap();
    let ws = Workspace::create(dir.path(), &vault, &binding(WS1, "t1"), 1).unwrap();
    put_marker(&ws);
    ws.snapshot_to(&dir.path().join("cadangan.db")).unwrap();

    let files = all_files(dir.path());
    assert!(
        files.iter().any(|(name, bytes)| name.ends_with("-wal") && !bytes.is_empty()),
        "WAL ikut diperiksa"
    );
    assert!(files.iter().any(|(name, _)| name.ends_with("cadangan.db")));
    for (name, bytes) in &files {
        assert!(!contains(bytes, MARKER.as_bytes()), "{name} memuat isi");
        assert!(!contains(bytes, b"SQLite format 3"), "{name} adalah SQLite biasa");
        assert!(!contains(bytes, b"CREATE TABLE"), "{name} memuat skema");
    }
}

#[test]
fn data_survives_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    put_marker(&Workspace::create(dir.path(), &vault, &binding(WS1, "t1"), 1).unwrap());
    let ws = Workspace::open(dir.path(), &vault, &binding(WS1, "t1")).unwrap();
    let name: String = ws.connection().query_row("SELECT name FROM projects", [], |r| r.get(0)).unwrap();
    assert_eq!(name, MARKER);
}

#[test]
fn a_lost_or_changed_key_refuses_to_open_and_leaves_the_data_alone() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    drop(Registry::open(dir.path(), &vault).unwrap());
    let before = all_files(dir.path());

    let kept = vault.entries.take();
    assert!(matches!(Registry::open(dir.path(), &vault), Err(StoreError::KeyLost)));
    vault.entries.replace(kept.keys().map(|name| (name.clone(), vec![9; 32])).collect());
    assert!(matches!(Registry::open(dir.path(), &vault), Err(StoreError::WrongKey)));
    assert_eq!(all_files(dir.path()), before);

    vault.entries.replace(kept);
    Registry::open(dir.path(), &vault).unwrap();
}

#[test]
fn a_plain_database_put_in_place_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    drop(Registry::open(dir.path(), &vault).unwrap());
    let path = dir.path().join("registry.db");
    fs::remove_file(&path).unwrap();
    rusqlite::Connection::open(&path).unwrap().execute_batch("CREATE TABLE principals(id)").unwrap();
    assert!(matches!(Registry::open(dir.path(), &vault), Err(StoreError::NotEncrypted)));
}

#[test]
fn a_workspace_opens_only_for_the_tenant_it_belongs_to() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    drop(Workspace::create(dir.path(), &vault, &binding(WS1, "t1"), 1).unwrap());
    let other_issuer = Binding { issuer: "https://palsu.contoh".into(), ..binding(WS1, "t1") };
    for wrong in [binding(WS1, "t2"), other_issuer] {
        assert!(matches!(Workspace::open(dir.path(), &vault, &wrong), Err(StoreError::BindingMismatch)));
    }
}

#[test]
fn swapping_two_workspace_files_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    drop(Workspace::create(dir.path(), &vault, &binding(WS1, "t1"), 1).unwrap());
    drop(Workspace::create(dir.path(), &vault, &binding(WS2, "t1"), 1).unwrap());
    let file = |id: &str| dir.path().join("workspaces").join(id).join("workspace.db");
    fs::copy(file(WS1), file(WS2)).unwrap();
    assert!(matches!(Workspace::open(dir.path(), &vault, &binding(WS2, "t1")), Err(StoreError::WrongKey)));
}

#[test]
fn a_workspace_id_that_is_not_a_uuid_never_becomes_a_path() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    for id in [
        "../luar",
        "",
        "/etc",
        "0198F3A0-0000-7000-8000-000000000001",
        "0198f3a0-0000-7000-8000-00000000000/",
    ] {
        assert!(
            matches!(
                Workspace::create(dir.path(), &vault, &binding(id, "t1"), 1),
                Err(StoreError::InvalidWorkspaceId)
            ),
            "{id:?}"
        );
    }
    assert_eq!(all_files(dir.path()), []);
    assert!(vault.entries.borrow().is_empty());
}

#[test]
fn opening_a_missing_workspace_fails_and_makes_no_key() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    assert!(matches!(Workspace::open(dir.path(), &vault, &binding(WS1, "t1")), Err(StoreError::Missing)));
    assert!(vault.entries.borrow().is_empty(), "membuka tidak boleh membuat kunci");
}

/// Pembuatan yang terhenti dilanjutkan dengan memanggil langkah yang sama. Datanya tidak ditimpa, dan workspace
/// organisasi lain tidak bisa diambil alih dengan cara ini.
#[test]
fn creating_again_keeps_the_data_and_the_binding() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    put_marker(&Workspace::create(dir.path(), &vault, &binding(WS1, "t1"), 1).unwrap());
    let again = Workspace::create(dir.path(), &vault, &binding(WS1, "t1"), 2).unwrap();
    let name: String = again.connection().query_row("SELECT name FROM projects", [], |r| r.get(0)).unwrap();
    assert_eq!(name, MARKER);
    assert!(matches!(
        Workspace::create(dir.path(), &vault, &binding(WS1, "t2"), 2),
        Err(StoreError::BindingMismatch)
    ));
}

#[test]
fn a_workspace_with_a_lost_key_stays_closed_and_gets_no_new_key() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    drop(Workspace::create(dir.path(), &vault, &binding(WS1, "t1"), 1).unwrap());
    vault.entries.borrow_mut().clear();
    assert!(matches!(Workspace::open(dir.path(), &vault, &binding(WS1, "t1")), Err(StoreError::KeyLost)));
    assert!(vault.entries.borrow().is_empty());
}

#[test]
fn a_newer_schema_is_not_opened_by_an_older_app() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    let registry = Registry::open(dir.path(), &vault).unwrap();
    registry.connection().pragma_update(None, "user_version", 999).unwrap();
    drop(registry);
    assert!(matches!(Registry::open(dir.path(), &vault), Err(StoreError::SchemaTooNew)));
}

#[test]
fn every_connection_has_the_settings_the_triggers_depend_on() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    drop(Registry::open(dir.path(), &vault).unwrap());
    let registry = Registry::open(dir.path(), &vault).unwrap();
    let ws = Workspace::create(dir.path(), &vault, &binding(WS1, "t1"), 1).unwrap();
    for conn in [registry.connection(), ws.connection()] {
        let get = |name: &str| {
            conn.pragma_query_value(None, name, |r| r.get::<_, rusqlite::types::Value>(0)).unwrap()
        };
        assert_eq!(get("foreign_keys"), 1.into());
        assert_eq!(get("recursive_triggers"), 1.into());
        assert_eq!(get("trusted_schema"), 0.into());
        assert_eq!(get("temp_store"), 2.into());
        assert_eq!(get("synchronous"), 2.into());
        // Tanpa ini macOS menyebut commit selesai saat datanya masih di cache disk.
        assert_eq!(get("fullfsync"), 1.into());
        assert_eq!(get("journal_mode"), "wal".to_string().into());
    }
}

#[test]
fn the_bundled_engine_has_json_fts5_strict_and_backup() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    let ws = Workspace::create(dir.path(), &vault, &binding(WS1, "t1"), 1).unwrap();
    put_marker(&ws);
    let conn = ws.connection();
    let hits: i64 = conn
        .query_row("SELECT count(*) FROM document_fts WHERE document_fts MATCH 'selesai'", [], |r| r.get(0))
        .unwrap();
    assert_eq!(hits, 1);
    let json: i64 =
        conn.query_row("SELECT json_extract('{\"a\":[1,2]}','$.a[1]')", [], |r| r.get(0)).unwrap();
    assert_eq!(json, 2);
    conn.execute("INSERT INTO projects (id, name, status, version, created_at_ms, updated_at_ms) VALUES ('p2','x','active','bukan angka',1,1)", []).unwrap_err();

    let copy = dir.path().join("workspaces").join(WS2);
    fs::create_dir(&copy).unwrap();
    ws.snapshot_to(&copy.join("workspace.db")).unwrap();
    // Salinan memakai DEK yang sama, tetapi tetap terikat pada workspace asalnya.
    let dek = vault.entries.borrow()[&format!("workspace/{WS1}")].clone();
    vault.entries.borrow_mut().insert(format!("workspace/{WS2}"), dek);
    assert!(matches!(
        Workspace::open(dir.path(), &vault, &binding(WS2, "t1")),
        Err(StoreError::BindingMismatch)
    ));
}

#[test]
fn a_snapshot_never_overwrites_an_existing_file() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    let ws = Workspace::create(dir.path(), &vault, &binding(WS1, "t1"), 1).unwrap();
    let target = dir.path().join("penting.txt");
    fs::write(&target, "jangan ditimpa").unwrap();
    assert!(matches!(ws.snapshot_to(&target), Err(StoreError::AlreadyExists)));
    assert_eq!(fs::read_to_string(&target).unwrap(), "jangan ditimpa");
}

#[cfg(unix)]
#[test]
fn only_the_os_user_can_read_the_files_and_symlinks_are_refused() {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let root = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    let data = root.path().join("data");
    fs::create_dir(&data).unwrap();
    fs::set_permissions(&data, fs::Permissions::from_mode(0o755)).unwrap();

    drop(Registry::open(&data, &vault).unwrap());
    let ws = Workspace::create(&data, &vault, &binding(WS1, "t1"), 1).unwrap();
    ws.snapshot_to(&data.join("cadangan.db")).unwrap();
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    let workspace_dir = data.join("workspaces").join(WS1);
    for dir in [&data, &data.join("workspaces"), &workspace_dir] {
        assert_eq!(mode(dir), 0o700, "{}", dir.display());
    }
    for (name, _) in all_files(&data) {
        assert_eq!(mode(Path::new(&name)), 0o600, "{name}");
    }

    let path = data.join("registry.db");
    let elsewhere = root.path().join("registry-asli.db");
    fs::rename(&path, &elsewhere).unwrap();
    symlink(&elsewhere, &path).unwrap();
    assert!(Registry::open(&data, &vault).is_err());
}

#[test]
fn errors_never_carry_key_material() {
    let dir = tempfile::tempdir().unwrap();
    let vault = MemoryVault::default();
    drop(Registry::open(dir.path(), &vault).unwrap());
    vault.entries.borrow_mut().values_mut().for_each(|key| *key = vec![0xAB; 32]);
    let error = Registry::open(dir.path(), &vault).err().unwrap();
    let shown = format!("{error} {error:?}").to_lowercase();
    assert!(!shown.contains("abab"), "{shown}");
}
