//! Menghapus dokumen, tugas, proyek, dan ruang kerja dari sudut pengguna.

mod common;

use std::{fs, sync::Arc, sync::atomic::Ordering::SeqCst};

use common::{Backstage, until, window::Window};
use cosmus_app_core::{Board, new_id};
use cosmus_desktop::Screen;
use cosmus_presence::{Act, Purpose};
use gpui::TestAppContext;

fn board(window: &Window) -> Arc<Board> {
    window.back.app.opened().unwrap().unwrap().board
}

/// Ruang kerja dengan satu proyek, terbuka di halaman Tugas.
fn tasks(cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::open(Backstage::new(), cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.fill("nama-proyek", "Kampanye");
    window.click("buat-proyek");
    window.wait_for("Belum ada tugas");
    window
}

fn task(window: &mut Window, title: &str, waits_for_first: bool) {
    window.click("tugas-baru");
    window.fill("judul-tugas", title);
    window.fill("instruksi", "Tulis.");
    window.click("agen-0");
    if waits_for_first {
        window.click("prasyarat-0");
    }
    window.click("simpan-tugas");
    window.wait_for(&format!("Tugas terpilih: {title}"));
}

fn becomes(window: &mut Window, what: &str, is_done: impl Fn(&Board) -> bool) {
    until(what, || {
        window.cx.run_until_parked();
        is_done(&board(window))
    });
    window.settle();
}

#[gpui::test]
fn a_document_is_deleted_only_after_its_effect_is_shown(cx: &mut TestAppContext) {
    let mut window = tasks(cx);
    let project = board(&window).view.project_id.clone().unwrap();
    let path = window.back.data.join("catatan.md");
    fs::write(&path, "Harga kopi Rp18.000.").unwrap();
    window.back.app.import_file(&project, &path, &new_id()).unwrap();
    window.click("menu-pengetahuan");
    window.click("dokumen-0");
    window.click("hapus-dokumen");
    window.wait_for("Hapus dokumen catatan?");
    window.wait_for("Semua versinya hilang");
    window.wait_for("paling lama 30 hari");
    window.click("batal-hapus");
    window.assert_hidden("Semua versinya hilang");
    assert_eq!(board(&window).documents.len(), 1);

    window.click("hapus-dokumen");
    window.click("ya-hapus");
    window.wait_for("Dokumen dihapus.");
    window.wait_for("Belum ada dokumen");
    window.assert_hidden("Harga kopi");
}

#[gpui::test]
fn a_task_that_others_wait_for_names_them_first(cx: &mut TestAppContext) {
    let mut window = tasks(cx);
    task(&mut window, "Brief", false);
    task(&mut window, "Naskah", true);
    window.click("tugas-0");
    window.wait_for("Tugas terpilih: Brief");
    window.click("arsip-tugas");
    window.wait_for("Arsipkan Brief selagi ada yang menunggunya?");
    window.wait_for("Naskah · Siap dijalankan");
    assert_eq!(board(&window).tasks.len(), 2);
    window.click("ya-hapus");
    becomes(&mut window, "diarsipkan", |board| board.tasks.len() == 1);
    assert!(board(&window).tasks[0].waits_for.is_empty());
    window.click("tugas-0");
    window.wait_for("Berhenti menunggu tugas yang diarsipkan atau dihapus.");

    window.click("lihat-arsip");
    window.wait_for("Brief, Tugas di Kampanye · belum selesai");
    window.click("hapus-arsip-tugas-0");
    window.wait_for("Hapus tugas Brief?");
    window.click("ya-hapus");
    becomes(&mut window, "terhapus", |board| board.archive.tasks.is_empty());
    window.click("hapus-tugas");
    window.wait_for("Hapus tugas Naskah?");
    window.click("ya-hapus");
    becomes(&mut window, "terhapus", |board| board.tasks.is_empty());
}

/// Yang ikut hilang disebut sebelum tugasnya dihapus, juga pengetahuan yang berasal dari hasilnya.
#[gpui::test]
fn deleting_a_task_names_the_knowledge_that_goes_with_it(cx: &mut TestAppContext) {
    let mut window = tasks(cx);
    task(&mut window, "Brief", false);
    window.click("tugas-0");
    window.click("hapus-tugas");
    window.wait_for("Hapus tugas Brief?");
    window.assert_hidden("Pengetahuan dari hasilnya");
    window.click("batal-hapus");
    window.click("jalankan");
    window.click("setujui");
    window.wait_for("Hasilnya disetujui.");
    assert_eq!(board(&window).documents.len(), 1);
    window.click("hapus-tugas");
    window.wait_for("Pengetahuan dari hasilnya juga ikut hilang.");
    window.click("ya-hapus");
    becomes(&mut window, "terhapus", |board| board.tasks.is_empty() && board.documents.is_empty());
}

/// Prasyarat yang sudah diarsipkan tetap terlihat di isian, jadi menyimpan ulang tidak melepasnya diam-diam.
#[gpui::test]
fn an_archived_prerequisite_stays_in_the_form(cx: &mut TestAppContext) {
    let mut window = tasks(cx);
    task(&mut window, "Brief", false);
    task(&mut window, "Naskah", true);
    window.click("tugas-0");
    window.click("jalankan");
    window.click("setujui");
    window.wait_for("Hasilnya disetujui.");
    window.click("arsip-tugas");
    window.wait_for("Ya, arsipkan");
    window.click("arsip-tugas");
    becomes(&mut window, "diarsipkan", |board| board.tasks.len() == 1);
    window.click("tugas-0");
    window.click("ubah-tugas");
    window.wait_for("Brief (diarsipkan)");
    window.click("simpan-tugas");
    window.wait_for("Tugas terpilih: Naskah");
    assert_eq!(board(&window).tasks[0].waits_for.len(), 1);
    window.click("jalankan");
    becomes(&mut window, "selesai", |board| board.detail.as_ref().is_some_and(|task| !task.runs.is_empty()));
}

#[gpui::test]
fn a_project_is_deleted_from_the_archive_by_its_name(cx: &mut TestAppContext) {
    let mut window = tasks(cx);
    task(&mut window, "Brief", false);
    let archive = |window: &mut Window| {
        window.click("arsip-proyek");
        window.wait_for("Ya, arsipkan proyek");
        window.click("arsip-proyek");
        becomes(window, "diarsipkan", |board| board.projects.is_empty());
    };
    archive(&mut window);
    window.click("lihat-arsip");
    window.click("buka-arsip-0");
    becomes(&mut window, "dibuka lagi", |board| board.projects.len() == 1);
    archive(&mut window);
    window.click("hapus-arsip-proyek-0");
    window.wait_for("1 tugas (1 belum selesai), 0 hasil, 0 dokumen, dan 0 workflow");
    window.fill("nama-hapus", "Kampanya");
    window.click("ya-hapus");
    window.wait_for("Nama yang diketik tidak sama");
    assert_eq!(board(&window).archive.projects.len(), 1);
    window.click("batal-hapus");
    window.click("hapus-arsip-proyek-0");
    window.fill("nama-hapus", "Kampanye");
    window.click("ya-hapus");
    becomes(&mut window, "terhapus", |board| board.archive.projects.is_empty());
    window.wait_for("Proyek dihapus.");
}

#[gpui::test]
fn a_workspace_is_deleted_by_its_name_and_its_owner(cx: &mut TestAppContext) {
    let mut window = tasks(cx);
    let id = window.back.app.opened().unwrap().unwrap().id;
    window.click("menu-pengaturan");
    window.click("hapus-ruang");
    window.wait_for("Ketik Studio untuk menghapusnya.");
    window.click("ya-hapus-ruang");
    window.wait_for("Nama yang diketik tidak sama");
    assert!(window.back.os.asked.lock().unwrap().iter().all(|act| *act != removal(&id)));
    window.fill("nama-hapus", "Studio");
    window.back.os.refuses.store(true, SeqCst);
    window.click("ya-hapus-ruang");
    window.settle();
    assert!(window.back.app.opened().unwrap().is_some());
    window.back.os.refuses.store(false, SeqCst);
    window.click("ya-hapus-ruang");
    window.wait(Screen::Home);
    window.wait_for("Ruang kerja dihapus dari perangkat ini.");
    assert_eq!(window.back.os.asked.lock().unwrap().last(), Some(&removal(&id)));
    assert!(window.back.app.workspaces().unwrap().is_empty());
    window.create("Studio");
}

#[gpui::test]
fn without_os_verification_the_browser_confirms_the_deletion(cx: &mut TestAppContext) {
    let mut window = tasks(cx);
    window.click("menu-pengaturan");
    window.back.os.can_confirm.store(false, SeqCst);
    window.click("hapus-ruang");
    window.fill("nama-hapus", "Studio");
    window.click("ya-hapus-ruang");
    window.wait(Screen::Browser);
    assert_eq!(window.back.app.workspaces().unwrap().len(), 1);
    window.finish_login(|_| {});
    window.wait(Screen::Home);
    assert!(window.back.app.workspaces().unwrap().is_empty());
}

fn removal(id: &str) -> Act {
    Act::on(Purpose::DeleteWorkspace, id)
}
