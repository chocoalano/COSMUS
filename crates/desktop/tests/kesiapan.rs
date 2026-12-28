//! Sakelar tenang, frasa singkat, dan pemeriksaan kesiapan dari sudut pengguna. AC-58, AC-59, T169, T178.

mod common;

use common::{Backstage, lokal::has_runtime, until, window::Window};
use cosmus_desktop::Screen;
use gpui::{ClipboardItem, TestAppContext};

const LONG: &str = "Rangkum penjualan minggu ini.\nSebut yang perlu diputuskan.";

fn settings(cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::open(Backstage::new(), cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window
}

fn phrases(window: &Window) -> Vec<(String, String)> {
    let board = window.back.app.opened().unwrap().unwrap().board;
    board.phrases.iter().map(|phrase| (phrase.phrase.clone(), phrase.meaning.clone())).collect()
}

fn save(window: &mut Window, phrase: &str, meaning: &str) {
    window.click("tambah-frasa");
    window.fill("nama-frasa", phrase);
    window.fill("arti-frasa", meaning);
    window.click("simpan-frasa");
    window.settle();
}

#[gpui::test]
fn the_calm_switch_is_off_until_the_person_turns_it_on(cx: &mut TestAppContext) {
    let mut window = settings(cx);
    let is_calm = |window: &Window| window.back.app.device_settings().unwrap().is_calm;
    assert!(!is_calm(&window));
    window.wait_for("Tenang sebelum bertindak");
    window.click("tenang");
    window.settle();
    assert!(is_calm(&window));
    window.click("tenang");
    window.settle();
    assert!(!is_calm(&window));
}

/// Frasa hanya mengganti tulisan di kolomnya. Tidak ada tugas yang dibuat dan tidak ada yang dimulai.
#[gpui::test]
fn a_phrase_fills_the_field_and_starts_nothing(cx: &mut TestAppContext) {
    let mut window = settings(cx);
    window.wait_for("Belum ada frasa.");
    save(&mut window, "Laporan mingguan", LONG);
    window.wait_for("Frasanya disimpan.");
    assert_eq!(phrases(&window), [("Laporan mingguan".to_owned(), LONG.to_owned())]);

    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.fill("nama-proyek", "Kampanye");
    window.click("buat-proyek");
    window.wait_for("Belum ada tugas");
    window.click("tugas-baru");
    window.fill("instruksi", "laporan");
    window.settle();
    assert!(!window.has("frasa-instruksi"), "sebagian frasa bukan frasa");
    window.fill("instruksi", " MINGGUAN.");
    window.settle();
    window.wait_for("Diganti dengan: Rangkum penjualan minggu ini. Sebut yang perlu diputuskan.");
    window.click("frasa-instruksi");
    window.wait_for("Sebut yang perlu diputuskan.");
    window.settle();
    assert!(!window.has("frasa-instruksi"));
    assert!(window.back.app.opened().unwrap().unwrap().board.tasks.is_empty());
    window.fill("judul-tugas", "Mingguan");
    window.click("agen-0");
    window.click("simpan-tugas");
    window.wait_for("Tugas terpilih");
    assert_eq!(window.back.app.opened().unwrap().unwrap().board.tasks[0].instructions, LONG);
}

#[gpui::test]
fn phrases_are_changed_and_removed_in_the_settings(cx: &mut TestAppContext) {
    let mut window = settings(cx);
    // Yang bisa menjadi perintah chat tidak pernah tersimpan.
    save(&mut window, "/run", "apa saja");
    window.wait_for("tidak diawali garis miring");
    assert!(phrases(&window).is_empty());
    window.click("batal-frasa");
    window.click("tambah-frasa");
    window.fill("nama-frasa", " laporan");
    window.click("simpan-frasa");
    window.wait_for("tidak diawali garis miring");
    window.click("batal-frasa");
    assert!(phrases(&window).is_empty());

    // Membatalkan mengosongkan isiannya, jadi yang berikutnya tidak menyambung yang tadi.
    save(&mut window, "laporan mingguan", LONG);
    window.wait_for("Frasanya disimpan.");
    window.click("ubah-frasa-0");
    window.wait_for("Sebut yang perlu diputuskan.");
    window.click("arti-frasa");
    window.cx.simulate_keystrokes("secondary-a");
    window.cx.simulate_input("Rangkum stok.");
    window.click("simpan-frasa");
    until("isinya berganti", || {
        window.cx.run_until_parked();
        phrases(&window) == [("laporan mingguan".to_owned(), "Rangkum stok.".to_owned())]
    });
    window.settle();

    window.click("hapus-frasa-0");
    window.settle();
    assert_eq!(phrases(&window).len(), 1, "klik pertama hanya bertanya");
    window.wait_for("Ya, hapus");
    window.click("hapus-frasa-0");
    window.wait_for("Belum ada frasa.");
    assert!(phrases(&window).is_empty());
}

/// Laporannya bisa diserahkan ke orang lain, jadi tidak membawa nama, ID, atau letak apa pun.
#[gpui::test]
fn the_readiness_report_names_no_one(cx: &mut TestAppContext) {
    let mut window = settings(cx);
    window.wait_for("Kesiapan");
    assert!(!window.has("salin-kesiapan"), "belum ada yang diperiksa");
    window.cx.write_to_clipboard(ClipboardItem::new_string("semula".into()));
    window.click("periksa-kesiapan");
    window.wait_for("Terbaca, dan riwayat keamanannya utuh.");
    // Runtime model lokalnya belum ada untuk Windows.
    let model =
        if has_runtime() { "Belum ada model yang dipasang." } else { "Belum didukung di perangkat ini." };
    window.wait_for(model);
    window.click("salin-kesiapan");
    window.wait_for("Laporannya tersalin.");
    let copied = window.cx.read_from_clipboard().and_then(|item| item.text()).unwrap();
    assert!(copied.starts_with("Kesiapan COSMUS "), "{copied}");
    for line in ["Data ruang kerja: Siap.", "Ruang disk: ", "Pembaca layar: ", "Agen coding: Tidak dipakai."]
    {
        assert!(copied.contains(line), "{line}: {copied}");
    }
    let opened = window.back.app.opened().unwrap().unwrap();
    let agent = opened.office.agents[0].name.clone();
    for hidden in ["Studio", "@", "://", "/Users", &*opened.id, &*agent] {
        assert!(!copied.contains(hidden), "{hidden}: {copied}");
    }

    // Halaman lain membuang hasilnya, jadi yang tampil selalu baru diperiksa.
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window.settle();
    window.assert_hidden("Terbaca, dan riwayat keamanannya utuh.");
}
