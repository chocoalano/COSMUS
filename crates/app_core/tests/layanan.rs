//! Sesi, organisasi, dan workspace bersama-sama. AC-12, AC-24, AC-27, AC-30, AC-31.

mod alat;

use std::{
    path::Path,
    sync::{Arc, atomic::Ordering::SeqCst},
};

use alat::{
    Device, code,
    common::{
        Esas,
        perangkat::{DAY, MINUTE},
    },
    open, tenants,
};
use cosmus_ai_gateway::{InferenceGateway, NoModel};
use cosmus_app_core::{DeviceSettings, OfficeView, Theme, sync_service};
use cosmus_domain::{SessionState, new_id};
use cosmus_storage_sqlite::{Binding, Workspace};

#[tokio::test]
async fn a_workspace_is_created_opened_and_owned_by_the_account() {
    let device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let id = device.create("t-1", "Rencana Kuartal");
    let entry = &device.app.workspaces().unwrap()[0];
    assert_eq!(
        (entry.id.as_str(), entry.tenant_name.as_str(), entry.is_ready),
        (id.as_str(), "PT t-1", true)
    );
    let opened = device.app.open_workspace(&id).unwrap();
    assert_eq!((opened.title.as_str(), opened.role.as_str()), ("Rencana Kuartal", "owner"));
    assert_eq!(device.app.opened().unwrap().unwrap().id, id);
}

#[tokio::test]
async fn the_same_request_creates_one_workspace() {
    let device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let key = new_id();
    let first = device.app.create_workspace("t-1", "Satu", &key).unwrap();
    assert_eq!(device.app.create_workspace("t-1", "Satu", &key).unwrap(), first);
    assert_eq!(code(device.app.create_workspace("t-1", "Lain", &key)), "IDEMPOTENCY_CONFLICT");
    assert_eq!(code(device.app.create_workspace("t-1", "  ", &new_id())), "INVALID_INPUT");
    assert_eq!(code(device.app.create_workspace("t-9", "Lain", &new_id())), "TENANT_ACCESS_LOST");
    assert_eq!(device.titles(), ["Satu"]);
}

/// AC-30: dua akun pada satu profil OS.
#[tokio::test]
async fn two_accounts_do_not_see_each_other() {
    let device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let first = device.create("t-1", "Milik akun satu");
    device.app.open_workspace(&first).unwrap();

    device.sign_in("akun-2", &["t-1"]).await;
    assert!(device.app.opened().unwrap().is_none(), "berganti akun menutup workspace");
    assert!(device.titles().is_empty());
    assert_eq!(code(device.app.open_workspace(&first)), "NOT_FOUND");
    device.create("t-1", "Milik akun dua");

    device.sign_in("akun-1", &["t-1"]).await;
    assert_eq!(device.titles(), ["Milik akun satu"]);
    device.app.open_workspace(&first).unwrap();
}

/// AC-30: kehilangan satu organisasi hanya mengunci workspace organisasi itu.
#[tokio::test]
async fn losing_one_organisation_closes_only_its_workspaces() {
    let device = Device::new().await;
    device.sign_in("akun-1", &["t-1", "t-2"]).await;
    let (first, second) = (device.create("t-1", "Satu"), device.create("t-2", "Dua"));
    device.app.open_workspace(&first).unwrap();

    device.esas.answers().userinfo["tenants"] = tenants(&["t-2"]);
    assert_eq!(device.verify_after(MINUTE).await, SessionState::Online);
    assert!(!device.app.holds_open_workspace());
    assert_eq!(code(device.app.open_workspace(&first)), "TENANT_ACCESS_LOST");
    let locked: Vec<_> =
        device.app.workspaces().unwrap().into_iter().map(|w| (w.title, w.has_access)).collect();
    assert_eq!(locked, [("Satu".into(), false), ("Dua".into(), true)]);
    device.app.open_workspace(&second).unwrap();

    device.esas.answers().userinfo["tenants"] = tenants(&["t-1", "t-2"]);
    device.verify_after(MINUTE).await;
    assert_eq!(device.app.opened().unwrap().unwrap().id, second, "workspace lain tidak terganggu");
    device.app.open_workspace(&first).unwrap();
}

/// AC-27: pencabutan mengunci, dan data kembali setelah akses dipulihkan.
#[tokio::test]
async fn a_revoked_session_closes_everything_without_deleting_data() {
    let device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let id = device.create("t-1", "Tetap ada");
    device.app.open_workspace(&id).unwrap();
    device.esas.answers().log_out();
    assert_eq!(device.verify_after(MINUTE).await, SessionState::Revoked);
    assert_eq!(code(device.app.opened()), "SESSION_REVOKED");
    assert_eq!(code(device.app.workspaces()), "SESSION_REVOKED");
    assert!(!device.app.holds_open_workspace(), "kunci workspace harus hilang dari memori");

    device.sign_in("akun-1", &["t-1"]).await;
    assert_eq!(device.app.open_workspace(&id).unwrap().title, "Tetap ada");
}

#[tokio::test]
async fn an_expired_session_closes_the_workspace_on_the_next_tick() {
    let device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let id = device.create("t-1", "Satu");
    device.app.open_workspace(&id).unwrap();
    device.clock.step(8 * DAY);
    device.app.tick(false);
    assert!(!device.app.holds_open_workspace());
    assert_eq!(code(device.app.open_workspace(&id)), "SESSION_EXPIRED");
}

#[tokio::test]
async fn a_locked_app_shows_nothing_about_workspaces() {
    let mut device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let id = device.create("t-1", "Rahasia judul");
    device.restart();
    for refused in [
        code(device.app.workspaces()),
        code(device.app.tenants()),
        code(device.app.open_workspace(&id)),
        code(device.app.opened()),
        code(device.app.create_workspace("t-1", "Baru", &new_id())),
    ] {
        assert_eq!(refused, "APP_LOCKED");
    }
    device.unlock();
    assert_eq!(device.titles(), ["Rahasia judul"]);
}

/// AC-01, AC-28: pekerjaan lokal tetap terbuka tanpa internet selama masa tenggang.
#[tokio::test]
async fn local_workspaces_open_without_internet() {
    let mut device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let id = device.create("t-1", "Satu");
    Arc::get_mut(&mut device.esas).unwrap().addr.set_port(1);
    device.restart();
    device.unlock();
    assert_eq!(device.verify_after(MINUTE).await, SessionState::OfflineGrace);
    device.app.open_workspace(&id).unwrap();
}

#[tokio::test]
async fn creation_that_stopped_halfway_is_finished_when_opened() {
    let mut device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    device.vault.down.store(true, SeqCst);
    assert_eq!(code(device.app.create_workspace("t-1", "Terhenti", &new_id())), "VAULT_UNAVAILABLE");
    device.vault.down.store(false, SeqCst);
    device.restart();
    device.unlock();
    let entry = device.app.workspaces().unwrap().remove(0);
    assert!(!entry.is_ready);
    assert_eq!(device.app.open_workspace(&entry.id).unwrap().role, "owner");
    assert!(device.app.workspaces().unwrap()[0].is_ready);
}

#[tokio::test]
async fn signing_out_closes_the_workspace() {
    let device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let id = device.create("t-1", "Satu");
    device.app.open_workspace(&id).unwrap();
    device.app.sign_out().await.unwrap();
    assert!(!device.app.holds_open_workspace());
    assert_eq!(code(device.app.workspaces()), "UNAUTHENTICATED");
}

/// AC-24 dan AC-31: token, judul, dan nama akun tidak terbaca dari berkas mana pun.
#[tokio::test]
async fn nothing_on_disk_is_readable() {
    let device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let id = device.create("t-1", "PENANDA-JUDUL");
    device.app.open_workspace(&id).unwrap();
    device.verify_after(MINUTE).await;

    let mut files = Vec::new();
    let mut folders = vec![device.dir.path().to_owned()];
    while let Some(folder) = folders.pop() {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() { folders.push(path) } else { files.push(path) }
        }
    }
    assert!(files.iter().any(|path| path.extension().is_some_and(|e| e == "db-wal")), "WAL ikut diperiksa");
    for path in files {
        let bytes = std::fs::read(&path).unwrap();
        for marker in
            ["PENANDA-JUDUL", "segar-rahasia", "akses-rahasia", "ani@contoh.id", "akun-1", "SQLite format"]
        {
            let found = bytes.windows(marker.len()).any(|window| window == marker.as_bytes());
            assert!(!found, "{marker} terbaca di {}", path.display());
        }
    }
}

#[tokio::test]
async fn the_login_screen_knows_whether_the_server_answers() {
    let device = Device::new().await;
    assert!(device.app.is_server_reachable().await);
    device.esas.answers().userinfo_status = 503;
    assert!(!device.app.is_server_reachable().await);
    assert!(device.esas.answers().userinfo_bearer.is_none(), "pemeriksaan ini tidak membawa token");

    let closed = Esas::start_closed().await;
    let gateway: Arc<dyn InferenceGateway> = Arc::new(NoModel);
    let app = open(&closed, tempfile::tempdir().unwrap().path(), &Arc::default(), &Arc::default(), &gateway);
    assert!(!app.is_server_reachable().await);
}

#[tokio::test]
async fn device_settings_need_an_open_session_but_can_be_read_by_the_login_screen() {
    let mut device = Device::new().await;
    let wanted = DeviceSettings { lock_after_minutes: 30, theme: Theme::Dark, ..DeviceSettings::default() };
    assert_eq!(device.app.device_settings().unwrap(), DeviceSettings::default());
    assert_eq!(code(device.app.change_device_settings(&wanted)), "UNAUTHENTICATED");
    device.sign_in("akun-1", &["t-1"]).await;
    let never = DeviceSettings { lock_after_minutes: 0, theme: Theme::Dark, ..DeviceSettings::default() };
    assert_eq!(code(device.app.change_device_settings(&never)), "INVALID_INPUT");
    device.app.change_device_settings(&wanted).unwrap();
    device.restart();
    assert_eq!(code(device.app.change_device_settings(&never)), "APP_LOCKED");
    assert_eq!(device.app.device_settings().unwrap(), wanted);
}

/// AC-02: sepuluh agen tercatat, dan pilihan tampilan bertahan.
#[tokio::test]
async fn a_new_workspace_has_ten_agents_and_remembers_how_it_is_shown() {
    let mut device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let id = device.create("t-1", "Satu");
    let office = device.app.open_workspace(&id).unwrap().office;
    assert_eq!(office.agents.len(), 10);
    let ids: std::collections::HashSet<_> = office.agents.iter().map(|agent| agent.id.clone()).collect();
    assert_eq!(ids.len(), 10);
    assert_eq!((office.preferences.view, office.preferences.reduce_motion), (OfficeView::Map, false));

    let changed = device.app.show_office_as(OfficeView::List, true).unwrap();
    assert_eq!((changed.view, changed.reduce_motion), (OfficeView::List, true));
    assert_eq!(device.app.opened().unwrap().unwrap().office.preferences, changed);
    device.restart();
    assert_eq!(code(device.app.show_office_as(OfficeView::Map, false)), "APP_LOCKED");
    device.unlock();
    assert_eq!(code(device.app.show_office_as(OfficeView::Map, false)), "NOT_FOUND");
    let again = device.app.open_workspace(&id).unwrap().office;
    assert_eq!((again.agents, again.preferences), (office.agents, changed));
}

/// Anggota yang dinonaktifkan tidak lagi mengubah apa pun, juga selama workspace-nya masih terbuka.
#[tokio::test]
async fn a_deactivated_member_cannot_change_the_office() {
    let device = Device::new().await;
    device.sign_in("akun-1", &["t-1"]).await;
    let id = device.create("t-1", "Satu");
    device.app.open_workspace(&id).unwrap();
    let binding = Binding { workspace_id: id, issuer: device.esas.issuer(), tenant_id: "t-1".into() };
    Workspace::open(device.dir.path(), &*device.vault, &binding)
        .unwrap()
        .connection()
        .execute_batch(
            "INSERT INTO workspace_members VALUES ('lain', 'i', 's', 'Budi', 'owner', 1, 0);
             UPDATE workspace_members SET active = 0 WHERE principal_id <> 'lain';",
        )
        .unwrap();
    assert_eq!(code(device.app.show_office_as(OfficeView::List, false)), "NOT_FOUND");
}

#[test]
fn a_folder_that_leaves_the_device_is_named() {
    for (path, service) in [
        ("/Users/ani/Library/Mobile Documents/com~apple~CloudDocs/COSMUS", Some("iCloud Drive")),
        ("/Users/ani/Library/CloudStorage/GoogleDrive-ani@contoh.id/COSMUS", Some("Google Drive")),
        ("/Users/ani/Library/CloudStorage/Box-Box/COSMUS", Some("penyimpanan cloud")),
        ("/Users/ani/Dropbox/COSMUS", Some("Dropbox")),
        ("/Users/ani/Dropbox (Kantor)/COSMUS", Some("Dropbox")),
        ("/home/ani/OneDrive - PT Satu/COSMUS", Some("OneDrive")),
        ("/home/ani/Google Drive/COSMUS", Some("Google Drive")),
        ("/home/ani/Nextcloud/COSMUS", Some("Nextcloud")),
        ("/Users/ani/Library/Application Support/COSMUS", None),
        ("/home/ani/.local/share/COSMUS", None),
        ("/home/ani/proyek-dropbox-lama/COSMUS", None),
    ] {
        assert_eq!(sync_service(Path::new(path)), service, "{path}");
    }
}

/// Tautan ke folder yang disinkronkan sama bahayanya dengan folder itu sendiri.
#[cfg(unix)]
#[tokio::test]
async fn a_link_into_a_synced_folder_is_followed() {
    let esas = Esas::start_closed().await;
    let home = tempfile::tempdir().unwrap();
    let synced = home.path().join("Dropbox/data");
    std::fs::create_dir_all(&synced).unwrap();
    let link = home.path().join("biasa");
    std::os::unix::fs::symlink(&synced, &link).unwrap();
    let gateway: Arc<dyn InferenceGateway> = Arc::new(NoModel);
    let service = |dir| open(&esas, dir, &Arc::default(), &Arc::default(), &gateway).sync_service();
    assert_eq!(service(&link), Some("Dropbox"));
    let plain = home.path().join("lokal");
    assert_eq!(service(&plain), None);
}

/// Jalur masuk uji coba tidak ada di build SSO. Sisa datanya di perangkat yang sama juga tidak membuka apa pun.
#[cfg(not(feature = "pilot"))]
#[tokio::test]
async fn the_sso_build_never_opens_without_sso_auth() {
    use cosmus_app_core::Part;
    use cosmus_presence::{Proof, Purpose};
    use cosmus_secure_store::Vault;

    let mut device = Device::new().await;
    std::fs::write(device.dir.path().join("pilot.db"), b"sisa uji coba").unwrap();
    device.vault.write("pilot/lisensi", b"COSMUS1.sisa").unwrap();
    device.vault.write("pilot/penanda", b"{}").unwrap();
    for _ in 0..2 {
        device.app.tick(false);
        device.app.verify().await.unwrap();
        assert_eq!(device.app.status().unwrap().state, SessionState::SignedOut);
        assert_eq!(code(device.app.workspaces()), "UNAUTHENTICATED");
        assert_eq!(code(device.app.tenants()), "UNAUTHENTICATED");
        assert_eq!(code(device.app.create_workspace("t-1", "Tanpa akun", &new_id())), "UNAUTHENTICATED");
        assert!(device.app.unlock(Proof::for_test(Purpose::UnlockApp, std::time::Duration::ZERO)).is_err());
        assert!(device.app.opened().is_err());
        device.restart();
    }
    // Tidak ada yang ditahan di build ini: yang sudah masuk lewat SSO mendapat semuanya.
    assert!(Part::ALL.into_iter().all(|part| device.app.offers(part)));
}
