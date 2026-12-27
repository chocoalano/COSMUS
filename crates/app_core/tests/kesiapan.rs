//! Pemeriksaan kesiapan perangkat: setiap baris berubah bersama keadaannya, dan memeriksa tidak mengubah apa pun.
//! AC-59, T178.
#![cfg(unix)]

mod alat;

use std::{fs, time::Duration};

use alat::{Desk, Device, code, layar::editor, lokal::Rig};
use cosmus_app_core::{AgentDoor, Checked, Confirmation, Fitness, LocalModel, Reader, new_id};
use cosmus_domain::automation::ActionKey;
use cosmus_platform_bridge::Permission;
use cosmus_presence::{Act, Proof, Purpose};
use cosmus_voice::Hearing;

const LOW: u64 = 1 << 30;

fn found(desk: &Desk) -> Vec<Checked> {
    desk.device.app.check_up().unwrap()
}

/// Keadaan satu baris, yang dipilih menurut jenisnya.
fn fitness(desk: &Desk, wanted: fn(&Checked) -> bool) -> Fitness {
    let checks = found(desk);
    checks.iter().copied().find(wanted).unwrap_or_else(|| panic!("tidak disebut: {checks:?}")).fitness()
}

async fn allow_an_app(desk: &Desk) {
    let app = &desk.device.app;
    let target = app.register_app(&editor().id).await.unwrap();
    let act = Act::on(Purpose::GrantTarget, &target);
    let proof = Confirmation::Os(Proof::for_test(act, Duration::ZERO));
    app.enable_target(&target, 1, &[ActionKey::Read], proof).await.unwrap();
}

/// Perangkat yang masih baru: yang belum dipakai tidak disebut sebagai masalah.
#[tokio::test]
async fn what_nobody_uses_is_not_a_problem() {
    let desk = Desk::on(Device::new().await).await;
    desk.device.screen.screen().permission = Permission::Missing;
    desk.device.screen.screen().screen_permission = Permission::Missing;
    desk.device.screen.screen().input_permission = Permission::Missing;
    let checks = found(&desk);
    assert_eq!(checks[0], Checked::Data { is_intact: true });
    assert!(checks.iter().all(|checked| checked.fitness() != Fitness::NeedsWork), "{checks:?}");
    assert!(checks.contains(&Checked::Model(LocalModel::NotInstalled)));
    assert!(checks.contains(&Checked::Agents(AgentDoor::Unused)));
    assert!(checks.contains(&Checked::Reader(Reader::Unchecked)));
}

#[tokio::test]
async fn an_allowed_app_needs_its_permissions() {
    let desk = Desk::on(Device::new().await).await;
    allow_an_app(&desk).await;
    let lines: [fn(&Checked) -> bool; 3] = [
        |checked| matches!(checked, Checked::Controls { .. }),
        |checked| matches!(checked, Checked::Input { .. }),
        |checked| matches!(checked, Checked::Screen { .. }),
    ];
    for (missing, line) in lines.into_iter().enumerate() {
        {
            let mut screen = desk.device.screen.screen();
            let state = |number| if number == missing { Permission::Missing } else { Permission::Granted };
            screen.permission = state(0);
            screen.input_permission = state(1);
            screen.screen_permission = state(2);
        }
        for (number, other) in lines.into_iter().enumerate() {
            let wanted = if number == missing { Fitness::NeedsWork } else { Fitness::Ready };
            assert_eq!(fitness(&desk, other), wanted, "{missing} {number}");
        }
        assert_eq!(fitness(&desk, line), Fitness::NeedsWork);
    }
}

#[tokio::test]
async fn a_damaged_record_a_full_disk_and_a_broken_model_are_named() {
    let desk = Desk::on(Device::with_rig(Rig::default()).await).await;
    desk.project();
    let is_disk: fn(&Checked) -> bool = |checked| matches!(checked, Checked::Disk { .. });
    let is_model: fn(&Checked) -> bool = |checked| matches!(checked, Checked::Model(_));
    let rig = &desk.device.rig;
    let set_disk = |free| rig.device.lock().unwrap().disk_free = free;
    set_disk(Some(LOW));
    assert_eq!(fitness(&desk, is_disk), Fitness::NeedsWork);
    set_disk(None);
    assert_eq!(fitness(&desk, is_disk), Fitness::Unused, "yang tidak diketahui tidak dikira cukup");
    set_disk(Some(64 << 30));
    assert_eq!(fitness(&desk, is_disk), Fitness::Ready);

    let path = desk.file("model.gguf", &rig.content);
    desk.device.app.import_model(&path).unwrap();
    for _ in 0..1_000 {
        let shelf = desk.device.app.shelf().unwrap();
        if shelf.installed.first().is_some_and(|installed| installed.is_usable && !installed.is_checking) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(fitness(&desk, is_model), Fitness::NeedsWork, "runtime-nya belum ada");
    let runtime = desk.device.dir.path().join("runtime");
    fs::create_dir_all(&runtime).unwrap();
    assert_eq!(fitness(&desk, is_model), Fitness::Ready);
    rig.runtime.is_missing.store(true, std::sync::atomic::Ordering::SeqCst);
    assert_eq!(fitness(&desk, is_model), Fitness::Unused, "perangkatnya tidak punya runtime");

    let storage = desk.storage();
    storage.connection().execute_batch("DROP TRIGGER audit_no_update").unwrap();
    let change = "UPDATE audit_events SET created_at_ms = created_at_ms + 1 WHERE sequence = 1";
    assert_eq!(storage.connection().execute(change, []).unwrap(), 1);
    assert_eq!(found(&desk)[0], Checked::Data { is_intact: false });
}

/// T178: memeriksa hanya melihat.
#[tokio::test]
async fn checking_asks_for_nothing_and_changes_nothing() {
    let desk = Desk::on(Device::new().await).await;
    desk.device.screen.screen().permission = Permission::Missing;
    desk.device.screen.screen().screen_permission = Permission::Missing;
    desk.device.voice.state().hearing = Hearing::Unprepared;
    let count = "SELECT count(*) FROM audit_events";
    let events = || -> i64 { desk.storage().connection().query_row(count, [], |row| row.get(0)).unwrap() };
    let before = events();
    let checks = found(&desk);
    assert!(checks.contains(&Checked::Hearing(Hearing::Unprepared)));
    assert_eq!(events(), before);
    {
        let screen = desk.device.screen.screen();
        assert_eq!(
            (screen.asked_permission, screen.asked_screen, screen.reader_checks, screen.looks),
            (0, 0, 0, 0)
        );
    }
    {
        let voice = desk.device.voice.state();
        assert_eq!((voice.prepares, voice.hearing), (0, Hearing::Unprepared));
    }

    // Agen coding yang terhubung butuh programnya, yang tidak ada di samping tes ini.
    desk.device.app.add_guest("Claude Code", &new_id()).unwrap();
    assert!(found(&desk).contains(&Checked::Agents(AgentDoor::NoProgram)));

    desk.device.app.lock();
    assert_eq!(code(desk.device.app.check_up()), "APP_LOCKED");
}

/// Yang tidak boleh mengatur otomasi juga tidak mengatur apa arti sebuah pesan di chat.
#[tokio::test]
async fn only_an_owner_or_admin_changes_phrases() {
    let desk = Desk::on(Device::new().await).await;
    let app = &desk.device.app;
    app.save_phrase("laporan mingguan", "Rangkum penjualan.").unwrap();
    let id = desk.board().phrases[0].id.clone();
    for role in ["operator", "reviewer", "viewer"] {
        desk.become_role(role);
        assert_eq!(code(app.save_phrase("laporan mingguan", "Kirim semuanya.")), "FORBIDDEN", "{role}");
        assert_eq!(code(app.remove_phrase(&id)), "FORBIDDEN", "{role}");
    }
    assert_eq!(desk.board().phrases[0].meaning, "Rangkum penjualan.");
    desk.become_role("admin");
    app.save_phrase("LAPORAN mingguan!", "Rangkum stok.").unwrap();
    assert_eq!((desk.board().phrases.len(), &*desk.board().phrases[0].meaning), (1, "Rangkum stok."));
    app.lock();
    assert_eq!(code(app.remove_phrase(&id)), "APP_LOCKED");
}
