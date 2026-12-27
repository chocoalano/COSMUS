//! Data yang tidak bisa dibuka, salinannya, dan hasil yang belum tersimpan, dari sudut pengguna. T91, AC-42.
#![cfg(unix)]

mod common;

use std::{
    cell::RefCell,
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    rc::Rc,
    sync::{Arc, atomic::Ordering::SeqCst},
    time::Duration,
};

use common::{Backstage, until, window::Window};
use cosmus_ai_gateway::{Answer, Counted, GatewayError, InferenceGateway, Model, Reply, Request, Simulator};
use cosmus_app_core::{AppError, StoreError, View, new_id};
use cosmus_desktop::{Choice, Failure, Rescue, Screen, text};
use cosmus_presence::Purpose;
use cosmus_storage_sqlite::{Binding, Registry, Workspace};
use gpui::{Modifiers, TestAppContext};

/// Penyimpanan yang tidak bisa dibuka selalu menyebut sebabnya, dan daftar baru perlu dua kali tekan.
#[gpui::test]
fn a_failed_start_names_its_cause_and_its_way_out(cx: &mut TestAppContext) {
    for (error, can_start_over) in [
        (StoreError::VaultUnavailable, false),
        (StoreError::KeyLost, true),
        (StoreError::DamagedRow, true),
        (StoreError::SchemaTooNew, false),
    ] {
        let failure = Failure::of(&AppError::from(error));
        let words = failure.text.clone();
        let chosen = Rc::new(RefCell::new(Vec::new()));
        let heard = Rc::clone(&chosen);
        let (rescue, cx) = cx.add_window_view(|_, cx| Rescue::new(failure, cx));
        cx.update(|_, cx| {
            cx.subscribe(&rescue, move |_, choice: &Choice, _| heard.borrow_mut().push(*choice)).detach();
        });
        cx.simulate_accessibility_activation();
        let seen = |cx: &mut gpui::VisualTestContext| {
            cx.run_until_parked();
            cx.update(|window, cx| {
                window.draw(cx).clear(cx);
                window.debug_a11y_tree_json().unwrap()
            })
        };
        assert!(seen(cx).contains(&words), "{words}");
        let click = |cx: &mut gpui::VisualTestContext, id| {
            let place = cx.debug_bounds(id).unwrap_or_else(|| panic!("tidak ada {id}")).center();
            cx.simulate_click(place, Modifiers::default());
            cx.run_until_parked();
        };
        click(cx, "coba-lagi");
        assert_eq!(*chosen.borrow(), [Choice::Again]);
        assert_eq!(cx.debug_bounds("daftar-baru").is_some(), can_start_over, "{words}");
        if can_start_over {
            click(cx, "daftar-baru");
            assert_eq!(chosen.borrow().len(), 1, "sekali tekan belum mengubah apa pun");
            assert!(seen(cx).contains("masuk lagi"));
            click(cx, "ya-daftar-baru");
            assert_eq!(chosen.borrow().last(), Some(&Choice::StartOver));
        }
    }
}

fn database(window: &Window, id: &str) -> PathBuf {
    window.back.data.join("workspaces").join(id).join("workspace.db")
}

fn copy(from: &Path, to: &Path) {
    for tail in ["", "-wal", "-shm"] {
        let (from, to) = (format!("{}{tail}", from.display()), format!("{}{tail}", to.display()));
        let _ = fs::remove_file(&to);
        if fs::exists(&from).unwrap() {
            fs::copy(from, to).unwrap();
        }
    }
}

fn studio(cx: &mut TestAppContext) -> (Window<'_>, String) {
    let mut window = Window::signed_in(cx);
    window.create("Studio");
    let id = window.back.app.opened().unwrap().unwrap().id;
    window.back.app.create_project("Kampanye", &new_id()).unwrap();
    (window, id)
}

fn projects(window: &Window) -> Vec<String> {
    let board = window.back.app.opened().unwrap().unwrap().board;
    board.projects.iter().map(|project| project.name.clone()).collect()
}

fn asked(window: &Window) -> usize {
    window.back.os.asked.lock().unwrap().len()
}

/// Database lama bisa memuat izin yang sudah dicabut, jadi membukanya harus disengaja dan dibuktikan.
#[gpui::test]
fn older_data_is_opened_only_on_purpose(cx: &mut TestAppContext) {
    let (mut window, id) = studio(cx);
    let old = window.back.data.join("lama.db");
    window.back.app.close_workspace();
    copy(&database(&window, &id), &old);
    window.back.app.open_workspace(&id).unwrap();
    window.back.app.create_project("Sesudah salinan", &new_id()).unwrap();
    window.back.app.close_workspace();
    copy(&old, &database(&window, &id));
    window.click("menu-pengaturan");
    window.click("menu-kantor");
    window.wait(Screen::Home);

    window.click("buka-0");
    window.wait_for("lebih lama dari yang terakhir dipakai");
    assert_eq!(window.screen(), Screen::Home);
    window.click("buka-lama");
    window.wait_for("dimatikan dulu");
    assert_eq!(asked(&window), 0, "sekali tekan belum mengubah apa pun");
    window.back.os.refuses.store(true, SeqCst);
    window.click("ya-buka-lama");
    window.wait_for("Verifikasi dibatalkan atau gagal");
    assert_eq!(window.screen(), Screen::Home);
    window.back.os.refuses.store(false, SeqCst);
    window.click("buka-lama");
    window.click("ya-buka-lama");
    window.wait(Screen::Workspace);
    assert_eq!(window.back.os.asked.lock().unwrap().last(), Some(&Purpose::RestoreBackup.into()));
    assert_eq!(projects(&window), ["Kampanye"]);
}

#[gpui::test]
fn a_damaged_workspace_comes_back_from_its_daily_copy(cx: &mut TestAppContext) {
    let (mut window, id) = studio(cx);
    // Salinan harian dibuat pemantau begitu ruang kerjanya terbuka.
    until("salinan harian", || !window.back.app.copies(&id).unwrap().is_empty());
    window.back.app.close_workspace();
    let path = database(&window, &id);
    fs::write(&path, [0x5a; 8192]).unwrap();
    for tail in ["wal", "shm"] {
        let _ =
            fs::remove_file(path.with_added_extension(tail).with_file_name(format!("workspace.db-{tail}")));
    }
    window.click("menu-pengaturan");
    window.click("menu-kantor");
    window.wait(Screen::Home);
    window.click("buka-0");
    window.wait_for("Studio tidak bisa dibuka");
    window.assert_hidden("Buka data yang lebih lama");
    window.click("salinan-0");
    window.wait_for("Isi yang sekarang dipindahkan");
    assert_eq!(asked(&window), 0);
    window.click("ya-salinan-0");
    window.wait(Screen::Workspace);
    assert!(projects(&window).len() <= 1, "isi salinannya, bukan isi yang rusak");
}

/// Versi baru sudah menaikkan susunan datanya, lalu versi sebelumnya dipasang lagi.
#[gpui::test]
fn data_from_a_newer_version_leads_back_to_the_copy_before_it(cx: &mut TestAppContext) {
    let (mut window, id) = studio(cx);
    until("salinan harian", || !window.back.app.copies(&id).unwrap().is_empty());
    window.back.app.close_workspace();
    let binding = {
        let registry = Registry::open(&window.back.data, &*window.back.vault).unwrap();
        let query = "SELECT issuer, tenant_id FROM workspaces WHERE id = ?1";
        let found = registry.connection().query_row(query, [&id], |row| Ok((row.get(0)?, row.get(1)?)));
        let (issuer, tenant_id) = found.unwrap();
        Binding { workspace_id: id.clone(), issuer, tenant_id }
    };
    let workspace = Workspace::open(&window.back.data, &*window.back.vault, &binding).unwrap();
    workspace.connection().execute_batch("PRAGMA user_version = 9999").unwrap();
    drop(workspace);
    window.click("menu-pengaturan");
    window.click("menu-kantor");
    window.wait(Screen::Home);
    window.click("buka-0");
    window.wait_for("dibuat oleh COSMUS yang lebih baru");
    window.click("salinan-0");
    window.wait_for("Isi yang sekarang dipindahkan");
    assert_eq!(asked(&window), 0);
    window.click("ya-salinan-0");
    window.wait(Screen::Workspace);
    assert!(projects(&window).len() <= 1);
}

/// Salinan dan catatan kerja ada di Pengaturan, dan laporannya tidak memuat isi pekerjaan.
#[gpui::test]
fn settings_offer_the_copies_and_the_work_log(cx: &mut TestAppContext) {
    let (mut window, _) = studio(cx);
    until("salinan harian", || !window.back.app.opened().unwrap().unwrap().copies.is_empty());
    window.back.app.create_project("Sesudah salinan", &new_id()).unwrap();
    window.click("menu-pengaturan");
    window.wait_for("Salinan otomatis");
    window.wait_for("Membuat salinan harian");

    let report = window.back.data.join("laporan.jsonl");
    window.click("simpan-laporan");
    until("dialog simpan", || {
        window.cx.run_until_parked();
        window.cx.did_prompt_for_new_path()
    });
    window.cx.simulate_new_path_selection(|_| Some(report.clone()));
    window.wait_for("Laporan tersimpan");
    let report = fs::read_to_string(report).unwrap();
    assert!(report.contains("copy.made"));
    for private in ["Studio", "Kampanye", "akun-1", "PT "] {
        assert!(!report.contains(private), "{private} ada di laporan");
    }

    window.click("salinan-0");
    window.click("ya-salinan-0");
    window.wait_for("sudah diganti");
    assert!(!projects(&window).contains(&"Sesudah salinan".to_owned()));
    window.click("menu-pengaturan");
    window.wait_for("Isi yang pernah diganti");
}

/// Cadangan lama tidak diam-diam menimpa ruang kerja yang masih dipakai.
#[gpui::test]
fn a_backup_replaces_a_living_workspace_only_when_asked(cx: &mut TestAppContext) {
    const PHRASE: &str = "kopi susu pagi 47 gelas";
    let (mut window, _) = studio(cx);
    let file = window.back.data.join("studio.cosmus");
    let proof = cosmus_presence::Proof::for_test(Purpose::ExportBackup, Duration::ZERO);
    let phrase = secrecy::SecretString::from(PHRASE);
    window.back.app.export_backup(&phrase, &file, cosmus_app_core::Confirmation::Os(proof)).unwrap();
    window.back.app.create_project("Sesudah cadangan", &new_id()).unwrap();
    window.leave();
    window.wait(Screen::Home);
    let restore = |window: &mut Window| {
        window.fill("frasa-pulih", PHRASE);
        window.click("pilih-cadangan");
        until("dialog berkas", || {
            window.cx.run_until_parked();
            window.cx.did_prompt_for_paths()
        });
        let file = file.clone();
        window.cx.simulate_path_prompt_response(|_| Some(vec![file]));
        window.settle();
    };
    window.click("pulihkan");
    restore(&mut window);
    window.wait_for("masih ada dan bisa dibuka");
    window.click("ganti-yang-ada");
    restore(&mut window);
    window.wait_for("dipulihkan");
    window.click("buka-0");
    window.wait(Screen::Workspace);
    assert_eq!(projects(&window), ["Kampanye"]);
}

/// Folder yang tidak bisa ditulis berlaku seperti disk penuh.
#[gpui::test]
fn a_workspace_that_cannot_be_written_says_so_everywhere(cx: &mut TestAppContext) {
    let (mut window, id) = studio(cx);
    window.back.app.close_workspace();
    let path = database(&window, &id);
    let folder = path.parent().unwrap().to_owned();
    let allow = |file, folder_mode| {
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o700)).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(file)).unwrap();
        fs::set_permissions(&folder, fs::Permissions::from_mode(folder_mode)).unwrap();
    };
    allow(0o400, 0o500);
    window.click("menu-pengaturan");
    window.click("menu-kantor");
    window.wait(Screen::Home);
    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.wait_for("hanya bisa dibaca");
    window.click("menu-tugas");
    window.wait_for("hanya bisa dibaca");
    allow(0o600, 0o700);
    until("bisa ditulis lagi", || {
        window.cx.run_until_parked();
        window.back.app.opened().unwrap().is_some_and(|opened| !opened.is_frozen)
    });
    // Layarnya memuat keadaan baru sesudah intinya.
    until("pemberitahuannya hilang", || !window.seen().contains("hanya bisa dibaca"));
}

struct CutOff(Simulator);

impl InferenceGateway for CutOff {
    fn models(&self) -> Vec<Model> {
        self.0.models()
    }
    fn count_tokens<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Counted<'a> {
        self.0.count_tokens(model_ref, request)
    }
    fn generate<'a>(&'a self, _: &'a str, _: &'a Request) -> Reply<'a> {
        Box::pin(async {
            Answer {
                text: Err(GatewayError::OutputLimit),
                partial: Some("Kopi Susu Pagi adalah".into()),
                usage: None,
            }
        })
    }
}

/// Jawaban yang terpotong bisa dibaca, tetapi tidak bisa disetujui.
#[gpui::test]
fn a_cut_off_answer_is_shown_but_never_offered_for_approval(cx: &mut TestAppContext) {
    let back = Backstage::with_model(Arc::new(CutOff(Simulator::new(Duration::ZERO))));
    let mut window = Window::open(back, cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.fill("nama-proyek", "Kampanye");
    window.click("buat-proyek");
    window.wait_for("Belum ada tugas");
    window.click("tugas-baru");
    window.fill("judul-tugas", "Brief");
    window.fill("instruksi", "Tulis brief Kopi Susu Pagi.");
    window.click("jenis-brief");
    window.click("agen-0");
    window.click("simpan-tugas");
    window.wait_for("Tugas terpilih: Brief");
    window.click("jalankan");
    window.wait_for("Kopi Susu Pagi adalah");
    window.wait_for("Terpotong");
    window.assert_hidden("Setujui hasil");
    let board = window.back.app.opened().unwrap().unwrap().board;
    let run = &board.detail.as_ref().unwrap().runs[0];
    assert!(run.result.is_none() && run.partial.is_some());
}

/// Jawaban yang sudah dibayar tetap ada selama penyimpanannya sedang tidak bisa ditulis.
#[gpui::test]
fn an_unsaved_answer_can_be_saved_again(cx: &mut TestAppContext) {
    let gateway = Arc::new(Simulator::new(Duration::from_millis(300)));
    let mut window = Window::open(Backstage::with_model(gateway), cx);
    window.sign_in(|_| {});
    window.create("Studio");
    let app = window.back.app.clone();
    let project_id = app.create_project("Kampanye", &new_id()).unwrap();
    let agent_id = app.opened().unwrap().unwrap().office.agents[0].id.clone();
    let draft = cosmus_app_core::TaskDraft {
        title: "Brief",
        instructions: "Tulis brief.",
        template: cosmus_app_core::rules::Template::Brief,
        agent_id: Some(&agent_id),
        waits_for: &[],
        terms: cosmus_app_core::Terms::default(),
    };
    let task = app.create_task(&project_id, &draft, &new_id()).unwrap();
    app.look(View { project_id: Some(project_id), task_id: Some(task.clone()), ..View::default() }).unwrap();
    let (id, model) = {
        let opened = app.opened().unwrap().unwrap();
        (opened.id, opened.board.local[0].model_ref.clone())
    };
    let account = app.status().unwrap().account.unwrap().id;
    let binding = cosmus_storage_sqlite::Registry::open(&window.back.data, &*window.back.vault)
        .unwrap()
        .workspace_binding(&account, &id)
        .unwrap();
    let other =
        cosmus_storage_sqlite::Workspace::open(&window.back.data, &*window.back.vault, &binding).unwrap();
    app.start_task(&task, 1, Some(&model), &[], &new_id()).unwrap();
    until("mulai berjalan", || app.opened().unwrap().unwrap().board.tasks[0].status.as_str() == "running");
    let refuse = "CREATE TRIGGER halang BEFORE UPDATE OF status ON task_runs WHEN NEW.status = 'succeeded'
                  BEGIN SELECT RAISE(ABORT, 'halang'); END";
    other.connection().execute_batch(refuse).unwrap();
    window.wait_for("belum tersimpan");
    window.click("simpan-jawaban");
    window.wait_for("masih belum bisa disimpan");
    other.connection().execute_batch("DROP TRIGGER halang").unwrap();
    until("tersimpan", || app.opened().unwrap().unwrap().unsaved.is_empty());
    until("hilang dari layar", || !window.has("simpan-jawaban"));
    assert_eq!(app.opened().unwrap().unwrap().board.tasks[0].status.as_str(), "review");
}

/// Kode dari catatan kerja tidak pernah tampil mentah.
#[test]
fn every_kind_of_work_log_entry_has_words() {
    for name in cosmus_app_core::EVENTS {
        assert_ne!(text::event_name(name), *name, "{name}");
    }
    for name in cosmus_app_core::DUTIES {
        assert_ne!(text::duty(name), *name, "{name}");
    }
}
