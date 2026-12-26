//! Artefak hanya terbaca oleh workspace-nya, di tempatnya, dan tanpa perubahan. AC-31.

mod common;

use std::{fs, path::PathBuf};

use common::MemoryVault;
use cosmus_storage_sqlite::{Binding, StoreError, Workspace};

const WORKSPACE: &str = "0194f000-0000-7000-8000-000000000001";
const OTHER: &str = "0194f000-0000-7000-8000-000000000002";
const FILE: &str = "0194f000-0000-7000-8000-00000000000a";
const FILE_2: &str = "0194f000-0000-7000-8000-00000000000b";
const TEXT: &[u8] = b"PENANDA-ISI-DOKUMEN";

struct Disk {
    dir: tempfile::TempDir,
    vault: MemoryVault,
}

impl Disk {
    fn new() -> Self {
        Self { dir: tempfile::tempdir().unwrap(), vault: MemoryVault::default() }
    }

    fn workspace(&self, id: &str) -> Workspace {
        let binding =
            Binding { workspace_id: id.into(), issuer: "https://esas".into(), tenant_id: "t-1".into() };
        Workspace::create(self.dir.path(), &self.vault, &binding, 1).unwrap()
    }

    fn path(&self, workspace: &str, artifact: &str) -> PathBuf {
        self.dir.path().join("workspaces").join(workspace).join("artifacts").join(artifact)
    }
}

fn is_refused(workspace: &Workspace, artifact: &str) -> bool {
    matches!(workspace.read_artifact(artifact), Err(StoreError::ArtifactDamaged))
}

#[test]
fn an_artifact_comes_back_whole_and_is_unreadable_on_disk() {
    let disk = Disk::new();
    let workspace = disk.workspace(WORKSPACE);
    workspace.write_artifact(FILE, TEXT).unwrap();
    assert_eq!(workspace.read_artifact(FILE).unwrap().as_slice(), TEXT);
    workspace.write_artifact(FILE_2, b"").unwrap();
    assert!(workspace.read_artifact(FILE_2).unwrap().is_empty());

    let stored = fs::read(disk.path(WORKSPACE, FILE)).unwrap();
    assert!(!stored.windows(TEXT.len()).any(|part| part == TEXT));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(disk.path(WORKSPACE, FILE)).unwrap().permissions().mode() & 0o777, 0o600);
    }
    let names = fs::read_dir(disk.path(WORKSPACE, FILE).parent().unwrap()).unwrap().count();
    assert_eq!(names, 2, "tidak ada berkas sementara yang tertinggal");
}

/// Isi yang sama tidak menghasilkan berkas yang sama, sehingga persamaannya tidak terlihat.
#[test]
fn the_same_content_looks_different_every_time() {
    let disk = Disk::new();
    let workspace = disk.workspace(WORKSPACE);
    workspace.write_artifact(FILE, TEXT).unwrap();
    let first = fs::read(disk.path(WORKSPACE, FILE)).unwrap();
    fs::remove_file(disk.path(WORKSPACE, FILE)).unwrap();
    workspace.write_artifact(FILE, TEXT).unwrap();
    assert_ne!(fs::read(disk.path(WORKSPACE, FILE)).unwrap(), first);
}

#[test]
fn a_changed_moved_or_foreign_artifact_is_refused() {
    let disk = Disk::new();
    let workspace = disk.workspace(WORKSPACE);
    let other = disk.workspace(OTHER);
    workspace.write_artifact(FILE, TEXT).unwrap();
    other.write_artifact(FILE_2, b"lain").unwrap();
    let path = disk.path(WORKSPACE, FILE);
    let stored = fs::read(&path).unwrap();

    for index in 0..stored.len() {
        let mut changed = stored.clone();
        changed[index] ^= 1;
        fs::write(&path, changed).unwrap();
        assert!(is_refused(&workspace, FILE), "byte ke-{index} boleh berubah");
    }
    for length in [0, 7, 31, stored.len() - 1] {
        fs::write(&path, &stored[..length]).unwrap();
        assert!(is_refused(&workspace, FILE), "terpotong menjadi {length} byte");
    }
    fs::write(&path, &stored).unwrap();

    fs::write(disk.path(WORKSPACE, FILE_2), &stored).unwrap();
    assert!(is_refused(&workspace, FILE_2), "berkas yang dipindah ke ID lain");
    fs::write(disk.path(OTHER, FILE), &stored).unwrap();
    assert!(is_refused(&other, FILE), "berkas dari workspace lain");
    assert_eq!(workspace.read_artifact(FILE).unwrap().as_slice(), TEXT);
}

#[test]
fn an_artifact_is_never_overwritten() {
    let disk = Disk::new();
    let workspace = disk.workspace(WORKSPACE);
    workspace.write_artifact(FILE, TEXT).unwrap();
    assert!(matches!(workspace.write_artifact(FILE, b"baru"), Err(StoreError::AlreadyExists)));
    assert_eq!(workspace.read_artifact(FILE).unwrap().as_slice(), TEXT);
    assert!(matches!(workspace.read_artifact(FILE_2), Err(StoreError::Missing)));
}

/// Proses yang mati saat menulis meninggalkan berkas sementara. Penulisan ulang harus tetap bisa.
#[test]
fn a_write_that_died_halfway_does_not_block_the_next() {
    let disk = Disk::new();
    let workspace = disk.workspace(WORKSPACE);
    let part = disk.path(WORKSPACE, FILE).with_extension("part");
    fs::create_dir_all(part.parent().unwrap()).unwrap();
    fs::write(&part, b"setengah").unwrap();
    assert!(matches!(workspace.read_artifact(FILE), Err(StoreError::Missing)));
    workspace.write_artifact(FILE, TEXT).unwrap();
    assert_eq!(workspace.read_artifact(FILE).unwrap().as_slice(), TEXT);
    assert!(!part.exists());
}

#[test]
fn an_artifact_id_cannot_leave_its_folder() {
    let disk = Disk::new();
    let workspace = disk.workspace(WORKSPACE);
    for id in ["", "../workspace.db", "/tmp/x", "0194F000-0000-7000-8000-00000000000A", &format!("{FILE}/x")]
    {
        assert!(matches!(workspace.write_artifact(id, TEXT), Err(StoreError::InvalidWorkspaceId)), "{id}");
        assert!(matches!(workspace.read_artifact(id), Err(StoreError::InvalidWorkspaceId)), "{id}");
    }
}
