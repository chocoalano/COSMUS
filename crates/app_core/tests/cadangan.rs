//! Cadangan dan pemulihan lewat layanan. AC-16, AC-42.

mod alat;

use std::{path::PathBuf, sync::Arc, time::Duration};

use alat::{
    Desk, Device, code,
    common::{browse, perangkat::MINUTE, sent},
};
use cosmus_ai_gateway::Simulator;
use cosmus_app_core::{AppError, BackupState, Confirmation, new_id};
use cosmus_domain::{
    SessionState,
    work::{TaskStatus, Template},
};
use cosmus_presence::{Act, Proof, Purpose};
use cosmus_storage_sqlite::Registry;
use secrecy::SecretString;
use serde_json::json;

fn passphrase() -> SecretString {
    "kopi hujan lampu 27 sepeda".into()
}

fn proof(purpose: Purpose) -> Confirmation {
    Confirmation::Os(Proof::for_test(purpose, Duration::ZERO))
}

async fn desk() -> (Device, String, PathBuf) {
    let device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let id = device.create("t-1", "Studio");
    device.app.open_workspace(&id).unwrap();
    device.app.create_project("Kampanye", &new_id()).unwrap();
    let file = device.dir.path().join("cadangan.cosmus");
    (device, id, file)
}

fn state(device: &Device) -> BackupState {
    device.app.opened().unwrap().unwrap().board.backup
}

#[tokio::test]
async fn an_export_needs_a_fresh_session_and_a_proof_for_exactly_that() {
    let (device, _, file) = desk().await;
    let export = |proof| device.app.export_backup(&passphrase(), &file, proof);
    let old = Confirmation::Os(Proof::for_test(Purpose::ExportBackup, Duration::from_secs(301)));
    for wrong in [proof(Purpose::UnlockApp), proof(Purpose::RestoreBackup), old] {
        assert_eq!(code(export(wrong)), "PRESENCE_REQUIRED");
    }
    let weak = device.app.export_backup(&"pendek".into(), &file, proof(Purpose::ExportBackup));
    assert_eq!(code(weak), "INVALID_INPUT");
    device.esas.answers().userinfo_status = 503;
    assert_eq!(device.verify_after(2 * MINUTE).await, SessionState::OfflineGrace);
    assert_eq!(code(export(proof(Purpose::ExportBackup))), "ONLINE_VERIFICATION_REQUIRED");
    device.app.lock();
    assert_eq!(code(export(proof(Purpose::ExportBackup))), "APP_LOCKED");
    device.unlock();
    assert!(!file.exists());
    assert_eq!(state(&device), BackupState::None);

    device.esas.answers().userinfo_status = 200;
    assert_eq!(device.app.verify().await.unwrap().state, SessionState::Online);
    export(proof(Purpose::ExportBackup)).unwrap();
    assert!(matches!(state(&device), BackupState::Made { .. }));
}

#[tokio::test]
async fn a_backup_moves_to_another_device_of_the_same_account() {
    let (device, id, file) = desk().await;
    device.app.export_backup(&passphrase(), &file, proof(Purpose::ExportBackup)).unwrap();
    let new = Device::beside(&device);
    let restore = |proof| new.app.restore_backup(&file, &passphrase(), proof, false);
    assert_eq!(code(restore(proof(Purpose::RestoreBackup))), "UNAUTHENTICATED");
    new.sign_in("akun-1", &["t-1"]).await;
    assert_eq!(code(restore(proof(Purpose::ExportBackup))), "PRESENCE_REQUIRED");
    let wrong =
        new.app.restore_backup(&file, &"kopi hujan lampu 28".into(), proof(Purpose::RestoreBackup), false);
    assert_eq!(code(wrong), "BACKUP_REFUSED");
    assert!(new.titles().is_empty());

    assert_eq!(restore(proof(Purpose::RestoreBackup)).unwrap().workspace_id, id);
    assert_eq!(new.titles(), ["Studio"]);
    let opened = new.app.open_workspace(&id).unwrap();
    assert_eq!((opened.role.as_str(), opened.board.projects.len()), ("owner", 1));
    assert_eq!(code(restore(proof(Purpose::RestoreBackup))), "INVALID_STATE", "yang masih ada tidak diganti");
    assert!(Registry::open(new.dir.path(), &*new.vault).unwrap().events_intact().unwrap());
}

#[tokio::test]
async fn another_account_or_organization_cannot_restore_it() {
    let (device, _, file) = desk().await;
    device.app.export_backup(&passphrase(), &file, proof(Purpose::ExportBackup)).unwrap();
    for (account, tenant, refusal) in
        [("akun-2", "t-1", "FORBIDDEN"), ("akun-1", "t-2", "TENANT_ACCESS_LOST")]
    {
        let new = Device::beside(&device);
        new.sign_in(account, &[tenant]).await;
        let refused = new.app.restore_backup(&file, &passphrase(), proof(Purpose::RestoreBackup), false);
        assert_eq!(code(refused), refusal);
        assert!(new.titles().is_empty());
    }
}

/// Untuk perangkat tanpa verifikasi OS, misalnya Linux.
#[tokio::test]
async fn a_new_login_by_the_same_person_counts_as_a_proof() {
    let (device, _, file) = desk().await;
    let relogin = async |subject: &str, asked: Purpose, used: Purpose| -> Result<Confirmation, AppError> {
        let attempt = device.app.begin_relogin(asked).await?;
        let sent = sent(attempt.url());
        {
            let mut answers = device.esas.answers();
            answers.claims["nonce"] = json!(sent["nonce"]);
            answers.claims["sub"] = json!(subject);
            answers.userinfo["sub"] = json!(subject);
        }
        let issuer = device.esas.issuer();
        let query = [("code", "kode-1"), ("iss", &issuer), ("state", &sent["state"])];
        tokio::join!(browse(&sent["redirect_uri"], &query), device.app.confirm_with_login(attempt, used)).1
    };
    assert_eq!(code(relogin("akun-2", Purpose::ExportBackup, Purpose::ExportBackup).await), "SIGN_IN_FAILED");
    assert_eq!(code(relogin("akun-1", Purpose::UnlockApp, Purpose::ExportBackup).await), "PRESENCE_REQUIRED");
    let other = relogin("akun-1", Purpose::RestoreBackup, Purpose::RestoreBackup).await.unwrap();
    assert_eq!(code(device.app.export_backup(&passphrase(), &file, other)), "PRESENCE_REQUIRED");
    let proof = relogin("akun-1", Purpose::ExportBackup, Purpose::ExportBackup).await.unwrap();
    device.app.export_backup(&passphrase(), &file, proof).unwrap();
    assert!(file.exists());
}

/// Tiap keputusan tentang cadangan diingat, dan yang sudah dibuat tidak bisa berubah menjadi "ditolak".
#[tokio::test]
async fn declining_is_remembered_until_a_backup_is_made() {
    let (device, _, file) = desk().await;
    let app = &device.app;
    app.decline_backup().unwrap();
    assert_eq!(state(&device), BackupState::Declined);
    app.export_backup(&passphrase(), &file, proof(Purpose::ExportBackup)).unwrap();
    app.decline_backup().unwrap();
    assert!(matches!(state(&device), BackupState::Made { .. }));
}

/// Nama kunci di vault yang menyebut ruang kerja ini.
fn keys(device: &Device, id: &str) -> Vec<String> {
    device.vault.entries.lock().unwrap().keys().filter(|name| name.contains(id)).cloned().collect()
}

/// Folder data dan salinan ruang kerja ini yang masih ada di disk.
fn folders(device: &Device, id: &str) -> Vec<PathBuf> {
    let mut left = vec![device.dir.path().to_owned()];
    let mut found = Vec::new();
    while let Some(folder) = left.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.file_name().unwrap().to_string_lossy().contains(id) {
                found.push(path);
            } else if path.is_dir() {
                left.push(path);
            }
        }
    }
    found
}

fn deletion(id: &str) -> Confirmation {
    Confirmation::Os(Proof::for_test(Act::on(Purpose::DeleteWorkspace, id), Duration::ZERO))
}

#[tokio::test]
async fn deleting_a_workspace_takes_its_owner_a_proof_for_it_and_its_name() {
    let (device, id, file) = desk().await;
    let app = &device.app;
    app.export_backup(&passphrase(), &file, proof(Purpose::ExportBackup)).unwrap();
    let other = device.create("t-1", "Studio dua");
    app.open_workspace(&id).unwrap();
    for wrong in [proof(Purpose::DeleteWorkspace), proof(Purpose::RestoreBackup), deletion(&other)] {
        assert_eq!(code(app.delete_workspace(&id, "Studio", wrong)), "PRESENCE_REQUIRED");
    }
    assert_eq!(
        code(app.delete_workspace(&other, "Studio dua", deletion(&other))),
        "NOT_FOUND",
        "tidak terbuka"
    );
    assert_eq!(code(app.delete_workspace(&id, "Studio dua", deletion(&id))), "INVALID_INPUT");
    device.esas.answers().userinfo_status = 503;
    assert_eq!(device.verify_after(2 * MINUTE).await, SessionState::OfflineGrace);
    assert_eq!(code(app.delete_workspace(&id, "Studio", deletion(&id))), "ONLINE_VERIFICATION_REQUIRED");
    device.esas.answers().userinfo_status = 200;
    device.unlock();
    app.verify().await.unwrap();
    app.open_workspace(&id).unwrap();
    assert_eq!((keys(&device, &id).is_empty(), folders(&device, &id).is_empty()), (false, false));

    app.delete_workspace(&id, "Studio", deletion(&id)).unwrap();
    assert!(app.opened().unwrap().is_none());
    assert_eq!(device.titles(), ["Studio dua"]);
    assert_eq!((keys(&device, &id), folders(&device, &id)), (vec![], vec![]));
    assert_eq!(code(app.open_workspace(&id)), "NOT_FOUND");
    assert!(app.find_workspaces().unwrap().is_empty());
    app.open_workspace(&other).unwrap();

    // Cadangan yang pernah diekspor tetap bisa mengembalikannya.
    app.restore_backup(&file, &passphrase(), proof(Purpose::RestoreBackup), false).unwrap();
    assert_eq!(app.open_workspace(&id).unwrap().board.projects.len(), 1);
}

#[tokio::test]
async fn an_interrupted_deletion_is_finished_at_the_next_start() {
    let (mut device, id, _) = desk().await;
    let down = &device.vault.down;
    let proof = deletion(&id);
    let by_name = device.app.delete_workspace(&id, "Studi", deletion(&id));
    assert_eq!(code(by_name), "INVALID_INPUT");
    down.store(true, std::sync::atomic::Ordering::SeqCst);
    device.app.delete_workspace(&id, "Studio", proof).unwrap();
    down.store(false, std::sync::atomic::Ordering::SeqCst);
    assert!(device.titles().is_empty(), "sudah tidak bisa dibuka walau kuncinya belum terhapus");
    assert_ne!(keys(&device, &id), Vec::<String>::new());
    device.restart();
    assert_eq!((keys(&device, &id), folders(&device, &id)), (vec![], vec![]));
}

#[tokio::test]
async fn a_workspace_with_running_work_or_another_owner_stays() {
    let desk = Desk::with(Arc::new(Simulator::new(Duration::from_secs(60)))).await;
    let app = &desk.device.app;
    desk.project();
    desk.become_role("admin");
    assert_eq!(code(app.delete_workspace(&desk.id, "Studio", deletion(&desk.id))), "FORBIDDEN");
    desk.become_role("owner");
    let task = desk.task(Template::Brief, "Satu.", &[]);
    let run = desk.start(&task, &[]).unwrap();
    desk.until(|_| desk.status(&task) == TaskStatus::Running).await;
    assert_eq!(code(app.delete_workspace(&desk.id, "Studio", deletion(&desk.id))), "INVALID_STATE");
    app.cancel_run(&run).unwrap();
    desk.until(|_| desk.status(&task) != TaskStatus::Running).await;
    app.delete_workspace(&desk.id, "Studio", deletion(&desk.id)).unwrap();
}
