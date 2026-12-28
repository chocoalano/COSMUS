//! Pantau layar dari sudut pengguna: satu persetujuan yang terbaca seluruhnya, lalu kabar begitu tulisannya muncul.
//! Desktopnya tiruan. AC-47.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::{Backstage, until, window::Window};
use cosmus_app_core::{VigilRun, is_watching};
use cosmus_approval::Action;
use cosmus_desktop::Screen;
use cosmus_domain::automation::{Purpose, VigilStatus};
use cosmus_presence::Act;
use gpui::TestAppContext;

const LINE: &str = "Membangun selesai dalam 40 detik";
const HEADLINE: &str = "Pantau Editor kerja?";
const EVERY_MS: i64 = 15_000;

/// Halaman aplikasi yang baru boleh dibaca.
fn permitted(cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::open(Backstage::new(), cx);
    window.cx.update(|_, cx| cx.set_app_identity("id.cosmus.uji", "COSMUS"));
    window.sign_in(|_| {});
    window.create("Studio");
    window.back.screen.screen().marks = vec!["Membangun paket 1".into()];
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.click("ke-workflow");
    window.wait(Screen::Workflows);
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    window.click("cari-aplikasi");
    window.click("daftarkan-0");
    window.click("izinkan-aplikasi");
    window.wait_for("Editor kerja diizinkan");
    window
}

/// Persetujuannya sedang terbuka.
fn reviewing(cx: &mut TestAppContext) -> Window<'_> {
    let mut window = permitted(cx);
    window.assert_hidden("Kabari saya bila");
    window.click("bagian-pantau");
    window.click("pantau-lihat");
    window.wait_for("Jendela yang sedang terbuka");
    window.wait_for("Tulis dulu tulisan yang ditunggu");
    window.fill("tulisan-pantauan", "selesai\ngagal");
    window.click("tinjau-pantauan");
    window.wait_for(HEADLINE);
    window
}

/// Membaca sampai akhir, menunggu jedanya, lalu menekan tombol setujunya.
fn accept(window: &mut Window) {
    window.cx.executor().advance_clock(Duration::from_millis(800));
    window.cx.run_until_parked();
    for _ in 0..40 {
        if window.seen().contains("Semua isi sudah terlihat") {
            break;
        }
        window.click("lanjut-baca");
    }
    window.click("mulai-pantauan");
    window.settle();
}

/// Yang dibuktikan sesudah otomasinya dilepas dan aplikasinya diizinkan.
fn asked(window: &Window) -> Vec<Act> {
    window.back.os.asked.lock().unwrap()[2..].to_vec()
}

fn vigil(window: &Window) -> Option<VigilRun> {
    window.back.app.opened().unwrap().unwrap().board.vigils.first().cloned()
}

#[track_caller]
fn wait_until(window: &mut Window, what: &str, done: impl Fn(&VigilRun) -> bool) -> VigilRun {
    until(what, || {
        window.cx.run_until_parked();
        vigil(window).is_some_and(|vigil| done(&vigil))
    });
    window.settle();
    vigil(window).unwrap()
}

/// AC-47: yang disetujui terbaca seluruhnya, tempatnya hanya dibaca, dan kabarnya tidak memuat isinya.
#[gpui::test]
fn one_approval_watches_and_tells(cx: &mut TestAppContext) {
    let mut window = reviewing(cx);
    for text in [
        "com.contoh.editor",
        "Tim pengembang",
        "Jendela yang sedang terbuka",
        "Muncul tulisan “selesai” atau “gagal”",
        "2 jam",
        "tidak dikirim ke model mana pun",
        "Pantauannya tetap berjalan saat COSMUS terkunci",
    ] {
        window.wait_for(text);
    }
    window.click("mulai-pantauan");
    window.settle();
    assert!(asked(&window).is_empty() && vigil(&window).is_none(), "belum dibaca seluruhnya");
    assert!(window.back.screen.effects().is_empty());

    accept(&mut window);
    let id = wait_until(&mut window, "dilihat pertama kali", |vigil| vigil.looks == 1).id;
    assert_eq!(asked(&window), [Act::on(Purpose::AutomationRun, &id)]);
    window.wait_for("Pantauan di Editor kerja");
    window.wait_for("Sedang dipantau");

    window.cx.deactivate_window();
    window.back.screen.screen().marks.push(LINE.into());
    window.back.pass(EVERY_MS);
    let met = wait_until(&mut window, "terpenuhi", |vigil| !is_watching(vigil));
    assert_eq!(met.status, VigilStatus::Met);
    window.wait_for("Terpenuhi");
    window.wait_for(LINE);
    let look = Action::ScreenRead { window: None };
    assert_eq!(window.back.screen.effects(), [look.clone(), look]);
    until("pemberitahuannya", || {
        window.cx.run_until_parked();
        window.cx.delivered_system_notifications().iter().any(|one| one.tag == "pantauan")
    });
    for one in window.cx.shown_system_notifications() {
        let text = format!("{one:?}");
        assert!(one.actions.is_empty() && !text.contains("selesai") && !text.contains("Editor"), "{text}");
    }
    assert_eq!(asked(&window).len(), 1);
}

/// Membatalkan persetujuannya tidak memulai apa pun, dan yang sudah ditulis tetap ada.
#[gpui::test]
fn closing_the_review_starts_nothing(cx: &mut TestAppContext) {
    let mut window = reviewing(cx);
    window.click("batal-pantauan");
    window.assert_hidden(HEADLINE);
    window.wait_for("gagal");
    window.click("tinjau-pantauan");
    window.wait_for(HEADLINE);
    window.press("escape");
    window.assert_hidden(HEADLINE);
    window.click("tinjau-pantauan");
    window.wait_for(HEADLINE);
    window.back.os.refuses.store(true, SeqCst);
    accept(&mut window);
    assert_eq!(asked(&window).len(), 1, "dialog macOS dibatalkan");
    window.wait_for(HEADLINE);
    assert!(vigil(&window).is_none() && window.back.screen.effects().is_empty());
}

/// Dihentikan dari halamannya tanpa bukti baru, dan penghentian otomasi menutup persetujuan yang terbuka.
#[gpui::test]
fn it_can_be_stopped_from_its_page(cx: &mut TestAppContext) {
    let mut window = reviewing(cx);
    accept(&mut window);
    wait_until(&mut window, "dilihat pertama kali", |vigil| vigil.looks == 1);
    window.click("hentikan-pantauan");
    let ended = wait_until(&mut window, "berhenti", |vigil| !is_watching(vigil));
    assert_eq!((ended.status, ended.code.as_deref()), (VigilStatus::Stopped, Some("cancelled")));
    window.wait_for("Anda menghentikannya");
    assert!(!window.has("hentikan-pantauan"));
    assert_eq!(asked(&window).len(), 1);
}

#[gpui::test]
fn stopping_automation_takes_the_review_away(cx: &mut TestAppContext) {
    let mut window = reviewing(cx);
    window.back.app.stop_automation().unwrap();
    until("persetujuannya ditutup", || {
        window.cx.run_until_parked();
        !window.seen().contains(HEADLINE)
    });
    window.wait_for("Tekan Aktifkan otomasi dulu di atas");
    window.click("tinjau-pantauan");
    window.assert_hidden(HEADLINE);
    assert!(vigil(&window).is_none());
}

/// Syarat yang tidak jelas dijelaskan, dan syarat lain tidak meminta tulisan.
#[gpui::test]
fn the_card_explains_what_is_missing(cx: &mut TestAppContext) {
    let mut window = permitted(cx);
    window.click("bagian-pantau");
    window.click("pantau-lihat");
    window.wait_for("Jendela yang sedang terbuka");
    window.fill("tulisan-pantauan", "a");
    window.click("tinjau-pantauan");
    window.wait_for("masing-masing paling sedikit dua huruf");
    window.click("tunggu-2");
    window.wait_for("Tidak berubah selama");
    window.assert_hidden("Satu tulisan tiap baris");
    window.click("diam-0");
    window.click("lama-0");
    window.click("tempat-1");
    window.click("tinjau-pantauan");
    window.wait_for("Isinya tidak berubah selama 2 menit");
    window.wait_for("30 menit");
    window.click("batal-pantauan");
    // Tanpa izin membaca, tidak ada yang bisa dipantau.
    window.click("bagian-izin");
    window.click("aksi-ui.read");
    window.click("aksi-screen.read");
    window.click("izinkan-aplikasi");
    window.settle();
    until("bagiannya hilang", || !window.has("bagian-pantau"));
}
