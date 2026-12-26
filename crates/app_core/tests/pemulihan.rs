//! Data yang mundur, daftar yang hilang, dan salinan di perangkat ini. T91, AC-42.

mod alat;

use std::{fs, path::PathBuf, time::Duration};

use alat::{Device, code, common::perangkat::MINUTE};
use cosmus_app_core::{Confirmation, CopyKind, new_id};
use cosmus_domain::SessionState;
use cosmus_presence::{Proof, Purpose};
use cosmus_storage_sqlite::Registry;

fn proof(purpose: Purpose) -> Confirmation {
    Confirmation::Os(Proof::for_test(purpose, Duration::ZERO))
}

fn database(device: &Device, id: &str) -> PathBuf {
    device.dir.path().join("workspaces").join(id).join("workspace.db")
}

/// Menyalin database beserta WAL-nya, seperti orang yang menyalin foldernya.
fn copy(from: &std::path::Path, to: &std::path::Path) {
    for tail in ["", "-wal", "-shm"] {
        let (from, to) = (format!("{}{tail}", from.display()), format!("{}{tail}", to.display()));
        let _ = fs::remove_file(&to);
        if fs::exists(&from).unwrap() {
            fs::copy(from, to).unwrap();
        }
    }
}

async fn signed_in() -> (Device, String) {
    let device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let id = device.create("t-1", "Studio");
    device.app.open_workspace(&id).unwrap();
    device.app.create_project("Kampanye", &new_id()).unwrap();
    (device, id)
}

/// Salinan lama bisa memuat izin yang sudah dicabut. Ia hanya dibuka atas permintaan orang yang membuktikan diri.
#[tokio::test]
async fn an_older_workspace_is_opened_only_on_purpose() {
    let (device, id) = signed_in().await;
    let old = device.dir.path().join("lama.db");
    device.app.close_workspace();
    copy(&database(&device, &id), &old);
    device.app.open_workspace(&id).unwrap();
    device.app.create_project("Sesudah salinan", &new_id()).unwrap();
    device.app.close_workspace();
    device.app.open_workspace(&id).unwrap();
    device.app.close_workspace();
    let older = |purpose| device.app.open_older(&id, proof(purpose));
    assert_eq!(
        code(older(Purpose::RestoreBackup)),
        "INVALID_STATE",
        "yang tidak mundur dibuka seperti biasa"
    );

    copy(&old, &database(&device, &id));
    for _ in 0..2 {
        assert_eq!(code(device.app.open_workspace(&id)), "DATA_ROLLED_BACK");
    }
    assert_eq!(code(older(Purpose::UnlockApp)), "PRESENCE_REQUIRED");
    device.esas.answers().userinfo_status = 503;
    assert_eq!(device.verify_after(2 * MINUTE).await, SessionState::OfflineGrace);
    assert_eq!(code(older(Purpose::RestoreBackup)), "ONLINE_VERIFICATION_REQUIRED");
    device.esas.answers().userinfo_status = 200;
    device.app.verify().await.unwrap();

    let opened = older(Purpose::RestoreBackup).unwrap();
    assert_eq!(opened.board.projects.len(), 1);
    assert!(opened.board.audit.iter().any(|entry| entry.action == "workspace.older_accepted"));
    device.app.close_workspace();
    device.app.open_workspace(&id).unwrap();
}

/// Registry lama bisa menyebut sesi yang sudah dicabut, jadi pengguna masuk lagi.
#[tokio::test]
async fn an_older_registry_never_brings_a_session_back() {
    let (mut device, id) = signed_in().await;
    let (path, old) = (device.dir.path().join("registry.db"), device.dir.path().join("registry-lama.db"));
    device.app.keep_anchors().await;
    copy(&path, &old);
    device.app.sign_out().await.unwrap();
    device.app.keep_anchors().await;
    // Koneksi yang masih terbuka memegang file lama, jadi aplikasinya ditutup dulu.
    let empty = Device::beside(&device);
    device.app = empty.app.clone();
    copy(&old, &path);
    device.restart();
    let status = device.app.status().unwrap();
    assert_eq!((status.state, status.reason.as_deref()), (SessionState::Expired, Some("registry_older")));
    assert!(device.app.automation_stop().is_engaged);
    assert_eq!(code(device.app.open_workspace(&id)), "SESSION_EXPIRED");
    device.sign_in("akun-1", &["t-1"]).await;
    device.unlock();
    device.app.open_workspace(&id).unwrap();
    let registry = Registry::open(device.dir.path(), &*device.vault).unwrap();
    assert!(registry.is_continuous() && registry.events_intact().unwrap());
}

#[tokio::test]
async fn a_lost_list_is_rebuilt_after_a_new_login() {
    let (mut device, id) = signed_in().await;
    device.app = Device::beside(&device).app.clone();
    fs::write(device.dir.path().join("registry.db"), [0x5a; 8192]).unwrap();
    let _ = fs::remove_file(device.dir.path().join("registry.db-wal"));
    let refused =
        Registry::open(device.dir.path(), &*device.vault).err().map(cosmus_app_core::AppError::from);
    assert!(refused.unwrap().needs_a_new_list());

    Registry::set_aside(device.dir.path(), &*device.vault, 5).unwrap();
    device.restart();
    assert_eq!(device.app.status().unwrap().state, SessionState::SignedOut);
    assert_eq!(code(device.app.find_workspaces()), "UNAUTHENTICATED");
    device.sign_in("akun-1", &["t-1"]).await;
    assert!(device.titles().is_empty());
    assert_eq!(device.app.find_workspaces().unwrap(), ["Ruang kerja pulihan: Kampanye"]);
    assert_eq!(device.app.open_workspace(&id).unwrap().board.projects.len(), 1);
}

/// Ruang kerja yang sedang terbuka ditutup, dan yang diganti bisa dikembalikan.
#[tokio::test]
async fn a_daily_copy_comes_back_and_can_be_undone() {
    let (device, id) = signed_in().await;
    assert!(device.app.keep_copy().await);
    assert!(!device.app.keep_copy().await, "paling banyak satu sehari");
    let copies = device.app.opened().unwrap().unwrap().copies;
    assert_eq!(copies.iter().map(|copy| copy.kind).collect::<Vec<_>>(), [CopyKind::Automatic]);
    device.app.create_project("Sesudah salinan", &new_id()).unwrap();
    let restore = |copy, purpose| device.app.restore_copy(&id, copy, proof(purpose));
    assert_eq!(code(restore(copies[0], Purpose::ExportBackup)), "PRESENCE_REQUIRED");
    assert_eq!(device.app.opened().unwrap().unwrap().board.projects.len(), 2);

    device.clock.step(1_000);
    restore(copies[0], Purpose::RestoreBackup).unwrap();
    assert!(device.app.opened().unwrap().is_none(), "yang lama tidak tetap terbuka");
    assert_eq!(device.app.open_workspace(&id).unwrap().board.projects.len(), 1);
    let replaced = device.app.copies(&id).unwrap().into_iter().find(|copy| copy.kind == CopyKind::Replaced);
    device.clock.step(1_000);
    restore(replaced.unwrap(), Purpose::RestoreBackup).unwrap();
    assert_eq!(device.app.open_workspace(&id).unwrap().board.projects.len(), 2);
    // Penanda yang ditulis pemantau sesudahnya tidak membuat data yang dipulihkan tampak mundur.
    device.app.keep_anchors().await;
    device.app.close_workspace();
    device.app.open_workspace(&id).unwrap();
}
