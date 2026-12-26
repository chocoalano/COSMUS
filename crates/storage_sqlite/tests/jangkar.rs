//! Database yang diganti dengan salinannya yang lebih lama ketahuan, dan tidak dibuka diam-diam. T91.

mod common;

use std::fs;

use common::{DAY, MemoryVault, Studio, T0};
use cosmus_domain::work::Template;
use cosmus_storage_sqlite::{Continuity, Registry, StoreError, Workspace};
use rusqlite::params;

fn anchor(studio: &Studio) -> String {
    format!("anchor/{}", studio.binding.workspace_id)
}

/// Mengganti file database dengan `copy`, seperti orang yang menyalin folder lama ke tempatnya.
fn swap(studio: &mut Studio, copy: &std::path::Path) {
    let path = studio.dir.path().join("workspaces").join(&studio.binding.workspace_id).join("workspace.db");
    // Koneksinya ditutup dulu, seperti ketika aplikasinya mati.
    studio.ws = Studio::new().ws;
    for extra in ["workspace.db-wal", "workspace.db-shm"] {
        let _ = fs::remove_file(path.with_file_name(extra));
    }
    fs::copy(copy, &path).unwrap();
    studio.reopen();
}

#[test]
fn an_older_copy_of_the_workspace_is_noticed() {
    let mut studio = Studio::new();
    assert_eq!(studio.ws.continuity(&studio.vault).unwrap(), Continuity::New);
    studio.ws.anchor(&studio.vault, T0).unwrap();
    assert_eq!(studio.ws.continuity(&studio.vault).unwrap(), Continuity::Held);

    let old = studio.dir.path().join("lama.db");
    studio.ws.snapshot_to(&old).unwrap();
    studio.task("Sesudah salinan", Template::Brief, &[]);
    // Proses yang mati sebelum menulis penandanya hanya meninggalkan database yang lebih maju.
    assert_eq!(studio.ws.continuity(&studio.vault).unwrap(), Continuity::Held);
    studio.ws.anchor(&studio.vault, T0).unwrap();
    assert_eq!(studio.ws.continuity(&studio.vault).unwrap(), Continuity::Held);

    swap(&mut studio, &old);
    assert!(studio.ws.audit_intact().unwrap(), "rantainya sendiri tidak bisa melihatnya");
    assert_eq!(studio.ws.continuity(&studio.vault).unwrap(), Continuity::Broken);
    // Menulis lebih banyak baris tidak menyusulnya, karena isinya lain.
    for title in ["Satu", "Dua", "Tiga"] {
        studio.task(title, Template::Brief, &[]);
    }
    assert_eq!(studio.ws.continuity(&studio.vault).unwrap(), Continuity::Broken);
}

#[test]
fn a_lost_or_strange_marker_is_not_taken_for_a_new_workspace() {
    let studio = Studio::new();
    studio.ws.anchor(&studio.vault, T0).unwrap();
    let kept = studio.vault.entries.borrow()[&anchor(&studio)].clone();
    studio.vault.entries.borrow_mut().remove(&anchor(&studio));
    assert_eq!(studio.ws.continuity(&studio.vault).unwrap(), Continuity::Broken);
    for odd in [b"".to_vec(), b"v1 x y".to_vec(), [kept.clone(), b"0".to_vec()].concat()] {
        studio.vault.entries.borrow_mut().insert(anchor(&studio), odd);
        assert_eq!(studio.ws.continuity(&studio.vault).unwrap(), Continuity::Broken);
    }
    studio.vault.entries.borrow_mut().insert(anchor(&studio), kept);
    assert_eq!(studio.ws.continuity(&studio.vault).unwrap(), Continuity::Held);
    studio.vault.down.set(true);
    assert!(matches!(studio.ws.continuity(&studio.vault), Err(StoreError::VaultUnavailable)));
}

/// Audit lama dibuang setelah 90 hari. Penandanya bisa menunjuk baris yang sudah dibuang.
#[test]
fn pruning_does_not_look_like_a_rollback() {
    let studio = Studio::new();
    studio.ws.anchor(&studio.vault, T0).unwrap();
    studio.ws.prune_audit(T0 + 200 * DAY).unwrap();
    assert!(studio.ws.audit_intact().unwrap());
    assert_eq!(studio.ws.continuity(&studio.vault).unwrap(), Continuity::Held);
}

/// Menerima data lama adalah peralihan yang tercatat, dan tidak menghidupkan wewenang lama.
#[test]
fn accepting_older_data_is_recorded_and_keeps_no_authority() {
    let mut studio = Studio::new();
    let allow = "INSERT INTO presence_proofs (id, principal_id, session_id, method, purpose, subject_id, \
                 verified_at_ms, expires_at_ms) VALUES ('p', ?1, 's-1', 'os_local_auth', 'enable_cloud', 'workspace', ?2, ?3)";
    studio.ws.connection().execute(allow, params![studio.owner.id, T0, T0 + 300_000]).unwrap();
    let cloud = "UPDATE workspace_preferences SET egress_mode = 'cloud_allowed', cloud_proof_id = 'p'";
    studio.ws.connection().execute(cloud, []).unwrap();
    let old = studio.dir.path().join("lama.db");
    studio.ws.snapshot_to(&old).unwrap();
    studio.task("Sesudah salinan", Template::Brief, &[]);
    studio.ws.anchor(&studio.vault, T0).unwrap();
    swap(&mut studio, &old);

    studio.ws.accept_older(&studio.at(9), "os_local_auth").unwrap();
    studio.ws.anchor(&studio.vault, T0 + 9).unwrap();
    assert_eq!(studio.ws.continuity(&studio.vault).unwrap(), Continuity::Held);
    assert_eq!(studio.ws.audit_events(1).unwrap()[0].action, "workspace.older_accepted");
    let mode: String = studio
        .ws
        .connection()
        .query_row("SELECT egress_mode FROM workspace_preferences", [], |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "local_only");
}

#[test]
fn an_older_or_missing_registry_is_noticed() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let path = dir.path().join("registry.db");
    let registry = Registry::open(dir.path(), &vault).unwrap();
    assert!(registry.is_continuous());
    registry.stop_automation("user", T0).unwrap();
    registry.anchor(&vault, T0).unwrap();
    let old = dir.path().join("lama.db");
    let snapshot = |registry: &Registry| {
        registry.connection().execute_batch("PRAGMA wal_checkpoint(TRUNCATE)").unwrap();
        fs::copy(&path, &old).unwrap();
    };
    snapshot(&registry);
    registry.stop_automation("user", T0 + 1).unwrap();
    registry.anchor(&vault, T0 + 1).unwrap();
    drop(registry);
    assert!(Registry::open(dir.path(), &vault).unwrap().is_continuous());

    fs::copy(&old, &path).unwrap();
    let older = Registry::open(dir.path(), &vault).unwrap();
    assert!(!older.is_continuous());
    assert!(older.events_intact().unwrap());
    older.accept_older(T0 + 2).unwrap();
    older.anchor(&vault, T0 + 2).unwrap();
    drop(older);
    assert!(Registry::open(dir.path(), &vault).unwrap().is_continuous());

    fs::remove_file(&path).unwrap();
    assert!(!Registry::open(dir.path(), &vault).unwrap().is_continuous(), "registry yang hilang");
}

/// Dibuat COSMUS sebelum penanda ini ada.
#[test]
fn a_workspace_without_a_marker_yet_gets_one() {
    let mut studio = Studio::new();
    studio.reopen();
    assert_eq!(studio.ws.continuity(&studio.vault).unwrap(), Continuity::New);
    let _ = Workspace::open(studio.dir.path(), &studio.vault, &studio.binding).unwrap();
}
