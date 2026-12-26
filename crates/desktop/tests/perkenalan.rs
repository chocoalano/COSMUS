//! Perkenalan sistem dari sudut pengguna: kapan tampil, cara melewatinya, dan yang tidak boleh terhalang olehnya. AC-13.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::{Backstage, until, window::Window};
use cosmus_desktop::Screen;
use gpui::{TestAppContext, px, size};

fn is_remembered(window: &Window) {
    until("perkenalan tercatat", || window.back.app.has_seen_intro().unwrap());
}

#[gpui::test]
fn a_new_device_is_introduced_once_before_the_login_screen(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::first_time(), cx);
    assert_eq!(window.screen(), Screen::Intro);
    window.wait_for("Bangunkan kantor AI Anda");
    assert!(!window.back.app.has_seen_intro().unwrap(), "belum selesai dilihat");
    window.click("mulai");
    window.wait_for("Agen Anda bekerja di kantor yang hidup");
    window.click("babak-lanjut");
    window.wait_for("Tidak ada aksi tanpa jawaban Anda");
    window.click("babak-lanjut");
    window.wait_for("Data terkunci di perangkat Anda");
    window.wait_for("Masuk ke COSMUS");
    window.click("babak-lanjut");
    window.wait(Screen::SignIn);
    window.wait_for("Terhubung");
    is_remembered(&window);

    // Dibuka lagi di perangkat yang sama.
    window.back.restart();
    let services = window.back.services();
    let again = window.cx.update(|window, cx| {
        use gpui::AppContext;
        cx.new(|cx| cosmus_desktop::Shell::new(services, window, cx))
    });
    assert_eq!(again.read_with(window.cx, |shell, _| shell.screen()), Screen::SignIn);
}

#[gpui::test]
fn escape_or_the_button_skips_it_from_any_chapter(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::first_time(), cx);
    window.press("escape");
    window.wait(Screen::SignIn);
    is_remembered(&window);

    window.click("lihat-perkenalan");
    window.wait(Screen::Intro);
    window.click("mulai");
    window.click("lewati");
    window.wait(Screen::SignIn);
}

/// AC-13: seluruhnya bisa dijalankan dari papan ketik, dan fokusnya selalu di tombol yang melanjutkan.
#[gpui::test]
fn the_keyboard_walks_through_every_chapter(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::first_time(), cx);
    let focused = |window: &mut Window| window.focused().map(|(label, _)| label);
    assert_eq!(focused(&mut window).as_deref(), Some("Initialize System, mulai perkenalan"));
    window.press("enter");
    window.wait_for("babak 1 dari 3");
    assert_eq!(focused(&mut window).as_deref(), Some("Lanjut"));
    window.press("enter");
    window.wait_for("babak 2 dari 3");
    window.press("left");
    window.wait_for("babak 1 dari 3");
    for _ in 0..4 {
        window.press("right");
    }
    window.wait_for("babak 3 dari 3");
    assert_eq!(window.screen(), Screen::Intro, "panah tidak menutup perkenalan");
    window.press("enter");
    window.wait(Screen::SignIn);
}

/// Dari Pengaturan, perkenalannya kembali ke tempat semula dan ditutup begitu aplikasi terkunci.
#[gpui::test]
fn it_can_be_played_again_and_never_covers_the_lock(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window.click("putar-perkenalan");
    window.wait(Screen::Intro);
    window.press("escape");
    window.wait(Screen::Settings);

    window.click("putar-perkenalan");
    window.wait(Screen::Intro);
    window.back.app.lock();
    window.wait(Screen::Locked);
    window.assert_hidden("Bangunkan kantor AI Anda");
}

/// Hujan dan agennya diam bila OS meminta gerakan dikurangi, dan semua isinya langsung terlihat.
#[gpui::test]
fn it_holds_still_when_motion_is_reduced(cx: &mut TestAppContext) {
    let back = Backstage::first_time();
    back.os.reduces_motion.store(true, SeqCst);
    let mut window = Window::open(back, cx);
    window.click("mulai");
    window.wait_for("babak 1 dari 3");
    window.drawn.borrow_mut().clear();
    window.cx.executor().advance_clock(Duration::from_secs(5));
    window.cx.run_until_parked();
    assert_eq!(window.drawn.borrow().len(), 0, "tidak ada yang digambar ulang");
}

#[gpui::test]
fn it_moves_and_rests_at_thirty_frames(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::first_time(), cx);
    window.click("mulai");
    window.wait_for("babak 1 dari 3");
    window.cx.executor().advance_clock(Duration::from_secs(3));
    window.cx.run_until_parked();
    window.drawn.borrow_mut().clear();
    for _ in 0..100 {
        window.cx.executor().advance_clock(Duration::from_millis(10));
        window.cx.run_until_parked();
    }
    let drawn = window.drawn.borrow().len();
    assert!((20..=34).contains(&drawn), "{drawn} gambar dalam satu detik");
}

/// Semua tombolnya terlihat, dari jendela terkecil sampai yang lebar.
#[gpui::test]
fn every_button_fits_in_every_window(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::first_time(), cx);
    for (width, height) in [(1680., 1000.), (1280., 800.), (1000., 600.), (720., 560.)] {
        window.cx.simulate_resize(size(px(width), px(height)));
        let check = |window: &mut Window, ids: &[&'static str]| {
            for id in ids {
                assert!(window.has(id), "{id} tidak ada di {width}x{height}");
                let bounds = window.cx.debug_bounds(id).unwrap();
                let fits = bounds.left() >= px(0.)
                    && bounds.top() >= px(0.)
                    && bounds.right() <= px(width)
                    && bounds.bottom() <= px(height);
                assert!(fits, "{id} di {width}x{height}: {bounds:?}");
            }
        };
        check(&mut window, &["mulai", "lewati"]);
        window.click("mulai");
        for _ in 0..3 {
            check(&mut window, &["babak-kembali", "babak-lanjut", "lewati"]);
            window.press("right");
        }
        for _ in 0..3 {
            window.press("left");
        }
        window.wait_for("Bangunkan kantor AI Anda");
    }
}
