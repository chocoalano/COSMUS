//! Halaman Model AI dan tugas yang dikerjakan model lokal, dari sudut pengguna. Runtime dan Hugging Face-nya palsu.
//! AC-08, AC-09, AC-11, AC-39.
#![cfg(unix)]

mod common;

use std::{fs, path::PathBuf, sync::Arc, sync::atomic::Ordering::SeqCst, time::Duration};

use common::{
    Backstage,
    lokal::{Rig, gguf, penyedia::Script},
    sso::perangkat::MINUTE,
    until,
    window::Window,
};
use cosmus_app_core::{Board, TransferState, rules::TaskStatus};
use cosmus_desktop::Screen;
use cosmus_local_runtime::guard::Ending;
use cosmus_storage_sqlite::{Binding, Workspace};
use gpui::TestAppContext;

/// Halaman Model AI di ruang kerja baru, dengan model lain dan rincian teknisnya terbuka.
fn models(rig: Rig, cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::open(Backstage::with_rig(rig), cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window.click("menu-model");
    window.wait(Screen::Models);
    window.click("cara-perangkat");
    window.click("model-lain");
    window.click("rincian-model");
    window.wait_for("Model lain");
    window
}

/// Model pertama di katalog sudah diunduh dan diuji.
fn with_model(cx: &mut TestAppContext) -> Window<'_> {
    let rig = Rig::default();
    rig.hub.then(rig.serves(0));
    let mut window = models(rig, cx);
    window.click("unduh-kecil");
    window.wait_for("Siap dipakai.");
    window
}

fn import(window: &mut Window, name: &str, content: &str) {
    let path: PathBuf = window.back.data.join(name);
    fs::write(&path, content).unwrap();
    window.click("impor-model");
    until("dialog berkas", || {
        window.cx.run_until_parked();
        window.cx.did_prompt_for_paths()
    });
    window.cx.simulate_path_prompt_response(|options| {
        assert!(options.files && !options.directories && !options.multiple);
        Some(vec![path])
    });
    window.settle();
}

fn board(window: &Window) -> Arc<Board> {
    window.back.app.opened().unwrap().unwrap().board
}

fn write_task(window: &mut Window) {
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
}

fn task_is(window: &mut Window, status: TaskStatus) {
    until(&format!("tugas menjadi {status:?}"), || {
        window.cx.run_until_parked();
        board(window).tasks[0].status == status
    });
    window.settle();
}

/// Keluhan 28 Desember 2026: halamannya penuh istilah dan tidak mengatakan harus mulai dari mana. Yang tampil dulu hanya
/// keadaannya dan dua cara, lalu satu model yang disarankan.
#[gpui::test]
fn the_page_opens_with_what_is_missing_and_one_next_step(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::with_rig(Rig::default()), cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window.click("menu-model");
    window.wait(Screen::Models);
    window.wait_for("Agen belum punya model AI");
    assert!(window.has("cara-cloud") && window.has("cara-perangkat"));
    let downloads = |window: &mut Window| {
        ["unduh-kecil", "unduh-kedua", "unduh-besar"].into_iter().filter(|id| window.has(id)).count()
    };
    assert_eq!(downloads(&mut window), 0, "belum ada cara yang dipilih");

    window.click("cara-perangkat");
    window.wait_for("Model yang disarankan untuk komputer ini");
    assert_eq!(downloads(&mut window), 1, "hanya satu yang disarankan");
    for hidden in ["Chip Uji", "@ 0123456789ab", "Tidak ada model di memori"] {
        window.assert_hidden(hidden);
    }
    window.click("model-lain");
    assert_eq!(downloads(&mut window), 3);
    window.click("model-lain");
    assert_eq!(downloads(&mut window), 1);
    window.click("rincian-model");
    window.wait_for("Chip Uji");
    window.click("cara-cloud");
    window.wait_for("1. Pilih layanan AI");
    window.assert_hidden("Chip Uji");
}

/// Tanda lulus M5 lewat layar: memilih, mengunduh, menguji, lalu bekerja dengan angka dari runtime.
#[gpui::test]
fn a_model_is_downloaded_checked_and_used_from_the_screen(cx: &mut TestAppContext) {
    let rig = Rig::default();
    rig.hub.then(rig.serves(0));
    let mut window = models(rig, cx);
    for shown in [
        "16 GB, dipakai bersama GPU",
        "Chip Uji",
        "Agen belum punya model AI",
        "Tidak ada model di memori",
        "lisensi Apache-2.0",
        "Uji/Model-GGUF @ 0123456789ab",
        "Terlalu besar",
    ] {
        window.wait_for(shown);
    }
    window.click("unduh-besar");
    window.assert_hidden("Model ini terlalu besar untuk memori perangkat ini");
    assert_eq!(window.back.rig.hub.connections(), 0, "tidak ada unduhan tanpa klik yang sah");

    window.click("unduh-kecil");
    window.wait_for("Siap dipakai. Dimuat dalam");
    window.wait_for("Sesuai katalog");
    window.wait_for("Model Kecil, dengan konteks 4.096 token.");
    assert!(!window.has("unduh-kecil"), "yang sudah terpasang tidak ditawarkan lagi");

    write_task(&mut window);
    window.wait_for("Model Kecil · di perangkat ini");
    window.click("jalankan");
    task_is(&mut window, TaskStatus::Review);
    window.wait_for("Kopi Susu Pagi");
    window.click("menu-pemakaian");
    window.wait_for("41 masuk + 16 keluar");
    window.wait_for("Model Kecil");
    window.assert_hidden("gguf:");

    window.click("menu-model");
    window.click("lepas-memori");
    window.wait_for("Tidak ada model di memori");
    assert_eq!(window.back.rig.runtime.alive(), 0);
}

#[gpui::test]
fn a_download_is_paused_resumed_and_cancelled(cx: &mut TestAppContext) {
    let rig = Rig::default();
    rig.hub.then(rig.serves(0).slow(Duration::from_millis(700)));
    let mut window = models(rig, cx);
    window.click("unduh-kecil");
    window.wait_for("Mengunduh");
    until("separuhnya sudah ada", || window.back.app.shelf().unwrap().transfers[0].received > 0);
    window.click("jeda-0");
    window.wait_for("Dijeda");
    assert!(!window.has("unduh-kecil") && !window.has("jeda-0"));

    let kept = window.back.app.shelf().unwrap().transfers[0].received;
    let rest = window.back.rig.serves(usize::try_from(kept).unwrap()).slow(Duration::from_millis(700));
    window.back.rig.hub.then(rest);
    window.click("lanjut-0");
    window.wait_for("Mengunduh");
    window.click("batal-pasang-0");
    window.wait_for("Ya, batalkan");
    assert_eq!(window.back.app.shelf().unwrap().transfers.len(), 1, "klik pertama hanya bertanya");
    window.click("batal-pasang-0");
    window.assert_hidden("Pemasangan");
    window.wait_for("Agen belum punya model AI");
    assert!(window.has("unduh-kecil"));
}

/// Kegagalan menyebut penyebabnya, dan bisa diulang atau dibuang.
#[gpui::test]
fn a_failed_download_says_why_and_can_be_tried_again(cx: &mut TestAppContext) {
    let rig = Rig::default();
    rig.hub.then(Script::json(401, "{}"));
    let mut window = models(rig, cx);
    window.click("unduh-kecil");
    window.wait_for("Hugging Face meminta persetujuan untuk model ini");
    let again = window.back.rig.serves(0);
    window.back.rig.hub.then(again);
    window.click("lanjut-0");
    window.wait_for("Siap dipakai.");
}

#[gpui::test]
fn an_imported_file_is_marked_and_a_broken_one_is_refused(cx: &mut TestAppContext) {
    let mut window = models(Rig::default(), cx);
    import(&mut window, "catatan.gguf", "bukan model");
    window.wait_for("File ini bukan model GGUF yang utuh");
    assert!(!window.has("lanjut-0"), "impor yang gagal harus dipilih lagi");
    window.click("batal-pasang-0");
    window.click("batal-pasang-0");
    window.assert_hidden("Pemasangan");

    import(&mut window, "model-saya.gguf", &gguf("lain", 200));
    window.wait_for("model-saya");
    window.wait_for("Belum diverifikasi");
    window.assert_hidden("Sesuai katalog");
    window.wait_for("Siap dipakai.");
    assert_eq!(window.back.rig.hub.connections(), 0);

    window.click("hapus-model-0");
    window.wait_for("Ya, hapus dari perangkat");
    assert_eq!(window.back.app.shelf().unwrap().installed.len(), 1, "klik pertama hanya bertanya");
    window.click("hapus-model-0");
    window.wait_for("Agen belum punya model AI");
    let left = fs::read_dir(window.back.data.join("cache/gguf")).unwrap().count();
    assert_eq!(left, 0, "filenya ikut terhapus");
}

/// Pertanyaan yang ditinggalkan tidak menunggu di halaman itu.
#[gpui::test]
fn leaving_the_page_forgets_the_question(cx: &mut TestAppContext) {
    let mut window = with_model(cx);
    window.click("hapus-model-0");
    window.wait_for("Ya, hapus dari perangkat");
    window.click("menu-kantor");
    window.wait(Screen::Workspace);
    window.click("menu-model");
    window.wait_for("Siap dipakai.");
    window.click("hapus-model-0");
    window.wait_for("Ya, hapus dari perangkat");
    assert_eq!(window.back.app.shelf().unwrap().installed.len(), 1);
}

#[gpui::test]
fn a_failed_load_check_is_explained_and_repeated(cx: &mut TestAppContext) {
    let rig = Rig::default();
    *rig.runtime.ends_with.lock().unwrap() = Some(Ending::OverMemory);
    rig.hub.then(rig.serves(0));
    let mut window = models(rig, cx);
    window.click("unduh-kecil");
    window.wait_for("memakai memori melebihi batas amannya");
    assert!(board(&window).local.is_empty());
    window.click("uji-0");
    window.wait_for("Siap dipakai.");
    assert_eq!(board(&window).local.len(), 1);
}

/// Dengan beberapa model, yang dipilih yang mengerjakan.
#[gpui::test]
fn the_chosen_model_does_the_work(cx: &mut TestAppContext) {
    let mut window = with_model(cx);
    import(&mut window, "zebra.gguf", &gguf("lain", 200));
    until("dua model siap", || {
        window.cx.run_until_parked();
        board(&window).local.len() == 2
    });
    write_task(&mut window);
    window.wait_for("Model Kecil · di perangkat ini");
    window.click("model-lokal-1");
    window.wait_for("zebra · di perangkat ini");
    window.click("jalankan");
    task_is(&mut window, TaskStatus::Review);
    window.click("menu-pemakaian");
    window.wait_for("zebra");
    let wanted = window.back.app.shelf().unwrap().installed;
    let wanted = wanted.iter().find(|installed| installed.model.title == "zebra").unwrap();
    let last = window.back.rig.runtime.plans.lock().unwrap().last().unwrap().clone();
    assert!(last.model.to_string_lossy().contains(&wanted.model.sha256));
}

/// Yang bukan pemilik atau admin hanya melihat.
#[gpui::test]
fn members_only_see_the_models(cx: &mut TestAppContext) {
    let mut window = with_model(cx);
    let id = window.back.app.opened().unwrap().unwrap().id;
    let binding = Binding { workspace_id: id, issuer: window.back.esas.issuer(), tenant_id: "t-1".into() };
    let sql = "INSERT INTO workspace_members VALUES ('lain', 'i', 's', 'Budi', 'owner', 1, 0);
               UPDATE workspace_members SET role = 'operator' WHERE principal_id <> 'lain';";
    let storage = Workspace::open(&window.back.data, &*window.back.vault, &binding).unwrap();
    storage.connection().execute_batch(sql).unwrap();
    window.click("menu-kantor");
    window.leave();
    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.click("menu-model");
    window.wait_for("Hanya pemilik dan admin");
    window.wait_for("Siap dipakai.");
    window.click("model-lain");
    window.wait_for("Model Kedua");
    for control in ["unduh-kedua", "impor-model", "uji-0", "hapus-model-0"] {
        assert!(!window.has(control), "{control}");
    }
}

#[gpui::test]
fn a_platform_without_a_runtime_offers_no_download(cx: &mut TestAppContext) {
    let rig = Rig::default();
    rig.runtime.is_missing.store(true, SeqCst);
    let mut window = Window::open(Backstage::with_rig(rig), cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window.click("menu-model");
    window.wait_for("Runtime model belum tersedia untuk platform ini");
    window.wait_for("1. Pilih layanan AI");
    for control in ["cara-perangkat", "model-lain", "unduh-kecil", "unduh-kedua", "impor-model"] {
        assert!(!window.has(control), "{control}");
    }
}

/// Mengunduh butuh sesi yang baru dibenarkan. Model yang sudah ada tetap bekerja.
#[gpui::test]
fn offline_the_page_explains_why_nothing_downloads(cx: &mut TestAppContext) {
    let mut window = with_model(cx);
    window.back.esas.answers().userinfo_status = 503;
    window.back.pass(2 * MINUTE);
    window.wait_for("Mengunduh memerlukan koneksi ke SSO-AUTH");
    window.click("unduh-kedua");
    window.settle();
    assert!(window.back.app.shelf().unwrap().transfers.is_empty());
    window.click("uji-0");
    until("diuji lagi", || window.back.rig.runtime.starts() == 2);
    window.wait_for("Siap dipakai.");
}

#[gpui::test]
fn the_idle_time_is_chosen_on_the_page(cx: &mut TestAppContext) {
    let mut window = models(Rig::default(), cx);
    let minutes = |window: &Window| window.back.app.device_settings().unwrap().unload_model_after_minutes;
    assert_eq!(minutes(&window), 5);
    window.click("menganggur-1");
    window.settle();
    assert_eq!(minutes(&window), 1);
}

/// Memori yang tersedia berubah terus. Selisih yang tidak terbaca tidak menggambar ulang layar.
#[gpui::test]
fn small_memory_changes_do_not_redraw_the_page(cx: &mut TestAppContext) {
    let mut window = models(Rig::default(), cx);
    window.settle();
    let change = |window: &Window, by: u64| {
        let mut device = window.back.rig.device.lock().unwrap();
        device.ram_available = device.ram_available.map(|bytes| bytes - by);
    };
    change(&window, 1 << 20);
    std::thread::sleep(Duration::from_millis(1_200));
    window.cx.run_until_parked();
    window.drawn.borrow_mut().clear();
    for _ in 0..3 {
        change(&window, 1 << 20);
        std::thread::sleep(Duration::from_millis(1_050));
        window.cx.run_until_parked();
    }
    assert_eq!(window.drawn.borrow().len(), 0);
    change(&window, 1 << 30);
    std::thread::sleep(Duration::from_millis(1_200));
    window.cx.run_until_parked();
    assert!(!window.drawn.borrow().is_empty());
}

/// Terkunci di tengah unduhan: unduhannya jalan terus, tetapi layar kunci tidak menyebut modelnya.
#[gpui::test]
fn a_locked_screen_shows_no_models(cx: &mut TestAppContext) {
    let rig = Rig::default();
    rig.hub.then(rig.serves(0).slow(Duration::from_millis(600)));
    let mut window = models(rig, cx);
    window.click("unduh-kecil");
    window.wait_for("Mengunduh");
    window.click("kunci");
    window.wait(Screen::Locked);
    window.assert_hidden("Model Kecil");
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
    let state = |window: &Window| {
        window.back.app.shelf().unwrap().transfers.first().map(|moving| moving.transfer.state)
    };
    until("unduhannya selesai", || {
        state(&window) != Some(TransferState::Running)
            && window.back.app.shelf().unwrap().installed.len() == 1
    });
}
