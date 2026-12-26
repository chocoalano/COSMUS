//! Layar M1 dari sudut pengguna: yang tampil, yang bisa ditekan, dan yang terjadi sesudahnya.
//! AC-01, AC-24, AC-25, AC-27, AC-28, AC-30.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::{Backstage, sso::perangkat::MINUTE, sso::sent, tenants, window::Window};
use cosmus_desktop::Screen;
use cosmus_presence::Purpose;
use gpui::{ClipboardItem, Modifiers, TestAppContext};
use serde_json::json;
use url::Url;

/// AC-01: kondisi baru tanpa internet.
#[gpui::test]
fn first_start_without_a_connection_explains_itself(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::without_server(), cx);
    assert_eq!(window.screen(), Screen::SignIn);
    window.wait_for("Tidak bisa dihubungi");
    window.wait_for("Login pertama di perangkat ini memerlukan koneksi");
    window.wait_for("Pengembangan");
    let server = window.back.esas.issuer();
    window.wait_for(&server);
}

/// AC-24: satu pintu masuk, dan tidak ada tempat mengetik kredensial.
#[gpui::test]
fn the_login_screen_never_asks_for_credentials(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    window.wait_for("Terhubung");
    window.wait_for("Masuk dengan akun SSO");
    let seen = window.seen();
    assert!(!seen.contains("TextInput") && !seen.contains("PasswordInput"), "{seen}");
    window.assert_hidden("Login pertama di perangkat ini");
}

#[gpui::test]
fn signing_in_goes_through_the_browser_to_the_only_organisation(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    window.click("masuk");
    let url = window.finish_login(|a| a.userinfo["tenants"] = tenants(&["satu"]));
    assert!(url.as_str().starts_with(&format!("{}/oauth/authorize?", window.back.esas.issuer())));
    window.wait(Screen::Home);
    window.wait_for("Terverifikasi");
    window.wait_for("Milik PT satu");
    window.wait_for("Belum ada ruang kerja");
}

#[gpui::test]
fn cancelling_closes_the_listener_and_reopening_keeps_the_attempt(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    window.click("masuk");
    window.wait(Screen::Browser);
    let first = window.cx.opened_url().unwrap();
    window.click("buka-lagi");
    assert_eq!(window.cx.opened_url().unwrap(), first);

    window.click("batal");
    assert_eq!(window.screen(), Screen::SignIn);
    let redirect = sent(&first.parse().unwrap())["redirect_uri"].clone();
    let port = Url::parse(&redirect).unwrap().port().unwrap();
    // Percobaan yang tidak dibatalkan baru menutup listener setelah lima detik.
    std::thread::sleep(Duration::from_secs(1));
    assert!(std::net::TcpListener::bind(("127.0.0.1", port)).is_ok(), "listener masih terbuka");
}

#[gpui::test]
fn waiting_shows_the_time_left_and_later_a_two_factor_hint(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    window.click("masuk");
    window.wait(Screen::Browser);
    window.wait_for("5:00");
    window.assert_hidden("verifikasi dua langkah");
    window.cx.executor().advance_clock(Duration::from_secs(61));
    window.wait_for("3:59");
    window.wait_for("verifikasi dua langkah");
}

#[gpui::test]
fn an_account_without_access_is_told_what_to_do(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    window.click("masuk");
    window.finish_login(|a| a.userinfo["tenants"] = json!([]));
    window.wait(Screen::SignIn);
    window.wait_for("Minta admin organisasi mengaktifkan COSMUS");
}

#[gpui::test]
fn the_lock_screen_says_nothing_about_the_work(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window.create("PENANDA-JUDUL");
    window.wait_for("PENANDA-JUDUL");
    window.click("tutup");
    window.wait(Screen::Home);
    window.fill("nama-ruang", "PENANDA-KETIKAN");
    window.wait_for("PENANDA-KETIKAN");

    window.click("kunci");
    assert_eq!(window.screen(), Screen::Locked);
    window.wait_for("Anda mengunci COSMUS");
    window.wait_for("Ani");
    window.wait_for("Berhenti");
    for marker in ["PENANDA-JUDUL", "PENANDA-KETIKAN", "Satu", "ani@contoh.id"] {
        window.assert_hidden(marker);
    }
    window.click("buka-kunci");
    window.wait(Screen::Home);
    window.wait_for("PENANDA-JUDUL");
    window.assert_hidden("PENANDA-KETIKAN");
}

#[gpui::test]
fn unlocking_asks_the_operating_system(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window.create("Rencana");
    window.click("kunci");
    window.back.os.refuses.store(true, SeqCst);
    window.click("buka-kunci");
    window.wait_for("Verifikasi dibatalkan atau gagal");
    assert_eq!(window.screen(), Screen::Locked);
    assert!(!window.has("pin"), "PIN hanya muncul bila verifikasi OS tidak ada");

    window.back.os.refuses.store(false, SeqCst);
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
    assert_eq!(*window.back.os.asked.lock().unwrap(), [Purpose::UnlockApp.into(), Purpose::UnlockApp.into()]);
}

/// AC-28: perangkat tanpa verifikasi OS.
#[gpui::test]
fn a_pin_unlocks_where_the_system_cannot(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    window.back.os.can_confirm.store(false, SeqCst);
    window.sign_in(|_| {});
    window.click("akun");
    window.fill("pin", "12ab3");
    window.click("simpan-pin");
    window.wait_for("PIN harus 6 sampai 64 angka");
    // Huruf tidak ikut masuk ke kolom PIN.
    window.fill("pin", "91a82b73");
    window.assert_hidden("918273");
    window.click("simpan-pin");
    let url = window.finish_login(|_| {});
    assert_eq!(sent(&url)["prompt"], "login", "menyimpan PIN memerlukan login ulang");
    window.wait_for("PIN tersimpan");

    window.click("kunci");
    window.wait_for("Sisa 5 percobaan");
    // Kolomnya sudah terfokus, dan Enter mengirim.
    window.cx.simulate_input("000000");
    window.cx.simulate_keystrokes("enter");
    window.wait_for("PIN salah. Sisa 4 percobaan");
    window.fill("pin", "918273");
    window.click("buka-pin");
    window.wait(Screen::Home);
    assert!(window.back.os.asked.lock().unwrap().is_empty());
}

#[gpui::test]
fn without_a_pin_the_browser_unlocks(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window.back.os.can_confirm.store(false, SeqCst);
    window.click("kunci");
    assert!(!window.has("pin") && !window.has("buka-kunci"));
    window.click("buka-browser");
    let url = window.finish_login(|_| {});
    assert_eq!(sent(&url)["prompt"], "login");
    window.wait(Screen::Home);
}

/// AC-30. Akun lama tetap ada sampai login yang baru berhasil.
#[gpui::test]
fn switching_accounts_shows_only_the_new_account(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window.create("PENANDA-AKUN-SATU");
    window.click("kunci");
    window.click("ganti-akun");
    window.wait(Screen::Browser);
    window.cx.simulate_keystrokes("escape");
    assert_eq!(window.screen(), Screen::Locked);
    window.wait_for("Ani");

    window.click("ganti-akun");
    let url = window.finish_login(|a| {
        a.claims["sub"] = json!("akun-2");
        a.userinfo["sub"] = json!("akun-2");
        a.userinfo["name"] = json!("Budi");
    });
    assert_eq!(sent(&url)["prompt"], "login");
    window.wait(Screen::Home);
    window.wait_for("Budi");
    window.assert_hidden("PENANDA-AKUN-SATU");
}

/// AC-27.
#[gpui::test]
fn revoked_access_closes_the_work_and_says_why(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window.create("PENANDA-JUDUL");
    window.back.esas.answers().log_out();
    window.back.pass(MINUTE);
    window.wait(Screen::SignIn);
    window.wait_for("SSO-AUTH mengakhiri sesi ini");
    window.assert_hidden("PENANDA-JUDUL");
    assert!(!window.back.app.holds_open_workspace());
}

#[gpui::test]
fn offline_work_stays_open_and_shows_the_time_left(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window.create("Rencana");
    window.back.esas.answers().userinfo_status = 503;
    window.back.pass(2 * MINUTE);
    window.wait_for("Offline · sisa 6 hari");
    assert_eq!(window.screen(), Screen::Workspace);
    window.click("akun");
    window.wait_for("Pekerjaan lokal tetap terbuka");

    window.click("keluar");
    window.wait(Screen::SignIn);
    window.wait_for("Anda sudah keluar");
}

#[gpui::test]
fn the_app_locks_with_the_device_and_when_left_alone(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    for _ in 0..2 {
        window.back.pass(14 * MINUTE);
        window.cx.executor().advance_clock(Duration::from_secs(6));
        window.cx.simulate_keystrokes("tab");
    }
    assert_eq!(window.back.app.status().unwrap().lock, None, "input menunda kunci");
    window.back.pass(15 * MINUTE);
    window.wait(Screen::Locked);
    window.wait_for("tidak dipakai selama 15 menit");
    window.click("buka-kunci");
    window.wait(Screen::Home);

    window.back.os.is_locked.store(true, SeqCst);
    window.wait(Screen::Locked);
    window.wait_for("bersama layar perangkat");
}

/// AC-30: dua organisasi, lalu satu mencabut akses.
#[gpui::test]
fn each_organisation_has_its_own_workspaces(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    window.sign_in(|a| a.userinfo["tenants"] = tenants(&["alfa", "beta"]));
    window.create("Rencana Alfa");
    window.click("tutup");
    window.wait(Screen::Home);
    window.click("organisasi-1");
    window.wait_for("Milik PT beta");
    window.assert_hidden("Rencana Alfa");
    window.create("Rencana Beta");

    window.back.esas.answers().userinfo["tenants"] = tenants(&["alfa"]);
    window.back.pass(MINUTE);
    window.wait(Screen::Home);
    window.wait_for("Milik PT alfa");
    window.wait_for("Akses dicabut");
    assert!(window.has("buka-0") && !window.has("buka-1"), "yang dicabut tidak bisa dibuka");
}

#[gpui::test]
fn a_double_click_creates_one_workspace(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window.fill("nama-ruang", "Satu saja");
    let button = window.cx.debug_bounds("buat").unwrap().center();
    window.cx.simulate_click(button, Modifiers::default());
    window.cx.simulate_click(button, Modifiers::default());
    window.wait(Screen::Workspace);
    assert_eq!(window.back.app.workspaces().unwrap().len(), 1);
}

#[gpui::test]
fn a_second_action_waits_for_the_first(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window.back.esas.answers().userinfo_delay = Duration::from_millis(500);
    // Verifikasi yang baru saja berhasil tidak diulang dalam sepuluh detik.
    window.back.pass(11_000);
    window.fill("nama-ruang", "Terlalu cepat");
    window.click("akun");
    window.click("verifikasi");
    let field = window.cx.debug_bounds("nama-ruang").unwrap().origin;
    window.cx.simulate_click(field + gpui::point(gpui::px(9.), gpui::px(9.)), Modifiers::default());
    window.cx.simulate_keystrokes("enter");
    window.settle();
    assert!(window.back.app.workspaces().unwrap().is_empty());
    window.cx.simulate_keystrokes("enter");
    window.wait(Screen::Workspace);
}

#[gpui::test]
fn a_failed_creation_can_be_corrected_and_repeated(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window.click("buat");
    window.wait_for("Nama atau judul harus diisi");
    window.back.vault.down.store(true, SeqCst);
    window.fill("nama-ruang", "Rencana");
    window.click("buat");
    window.wait_for("Lanjutkan pembuatan");
    window.back.vault.down.store(false, SeqCst);
    window.click("buat");
    window.wait(Screen::Workspace);
    assert_eq!(window.back.app.workspaces().unwrap().len(), 1, "permintaan yang sama tidak membuat dua");
}

/// Seluruh alur masuk bisa dilakukan tanpa tetikus.
#[gpui::test]
fn the_keyboard_reaches_everything(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    window.wait_for("Terhubung");
    window.cx.simulate_keystrokes("tab");
    window.press("enter");
    window.finish_login(|_| {});
    window.wait(Screen::Home);
    window.click("nama-ruang");
    window.cx.simulate_input("Rencana kerja");
    window.cx.simulate_keystrokes("enter");
    window.wait(Screen::Workspace);
    window.wait_for("Rencana kerja");
}

#[gpui::test]
fn the_text_field_edits_like_any_other(cx: &mut TestAppContext) {
    let mut window = Window::signed_in(cx);
    window.fill("nama-ruang", "Rencanaa é");
    window.cx.simulate_keystrokes("backspace backspace backspace home delete right shift-right shift-right");
    window.cx.simulate_keystrokes("secondary-x end secondary-v");
    let text = |window: &mut Window| window.shell.read_with(window.cx, |shell, cx| shell.draft_title(cx));
    assert_eq!(text(&mut window), "eananc");

    window.cx.write_to_clipboard(ClipboardItem::new_string("dua\nbaris\t".into()));
    window.cx.simulate_keystrokes("secondary-a secondary-v");
    assert_eq!(text(&mut window), "duabaris");
    window.cx.write_to_clipboard(ClipboardItem::new_string("x".repeat(500)));
    window.cx.simulate_keystrokes("secondary-a secondary-v");
    assert_eq!(text(&mut window).len(), 160);
}

#[gpui::test]
fn a_pin_cannot_be_copied_out_of_its_field(cx: &mut TestAppContext) {
    let mut window = Window::open(Backstage::new(), cx);
    window.back.os.can_confirm.store(false, SeqCst);
    window.sign_in(|_| {});
    window.click("akun");
    window.cx.write_to_clipboard(ClipboardItem::new_string("semula".into()));
    window.fill("pin", "918273");
    window.cx.simulate_keystrokes("secondary-a secondary-c secondary-x");
    let copied = window.cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("semula"));
    window.assert_hidden("918273");
}
