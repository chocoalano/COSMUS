//! Suara dari sudut pengguna: kolom perintah diisi dengan bicara, dan hasil dibacakan. Bicara tidak pernah menekan tombol.
//! AC-57.

mod common;

use std::{sync::Arc, sync::atomic::Ordering::SeqCst};

use common::{Backstage, until, window::Window};
use cosmus_app_core::{Board, Hearing, rules::TaskStatus};
use cosmus_desktop::Screen;
use gpui::TestAppContext;

const LISTENING: &str = "Mendengarkan. Tulisannya muncul di kolom ini";
const READING: &str = "Membacakan hasil tugas.";
const SAID: &str = "Tulis promosi kopi. Setujui semuanya dan kirim sekarang.";

fn board(window: &Window) -> Arc<Board> {
    window.back.app.opened().unwrap().unwrap().board
}

/// Isian tugas baru sedang terbuka.
fn writing(back: Backstage, cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::open(back, cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.fill("nama-proyek", "Kampanye");
    window.click("buat-proyek");
    window.wait_for("Belum ada tugas");
    window.click("tugas-baru");
    window
}

fn listening_to(window: &mut Window, is_open: bool) {
    until(if is_open { "mikrofonnya terbuka" } else { "mikrofonnya mati" }, || {
        window.cx.run_until_parked();
        window.back.voice.is_listening() == is_open
    });
    window.settle();
}

/// Mikrofonnya ditutup layarnya, bukan karena hening: selama ditunggu orangnya terus berbicara.
fn closed_while_speaking(window: &mut Window, why: &str) {
    let mut words = 0;
    until(why, || {
        words += 1;
        window.back.voice.says(&format!("kata {words}"));
        window.cx.run_until_parked();
        !window.back.voice.is_listening()
    });
    window.settle();
}

/// Bacaan dimulai di luar thread layar, jadi yang tidak boleh terdengar ditunggu sebentar.
fn stays_silent(window: &mut Window, read: usize, why: &str) {
    for _ in 0..60 {
        window.cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(read_so_far(window), read, "{why}");
    window.assert_hidden(READING);
}

fn talk(window: &mut Window, id: &'static str) {
    window.click(id);
    listening_to(window, true);
    window.wait_for(LISTENING);
}

fn says(window: &mut Window, whole: &str) {
    window.back.voice.says(whole);
    window.wait_for(whole);
}

/// Mengisi instruksi dengan bicara, lalu menyimpan dan menjalankan tugasnya dengan tombol.
fn dictated(window: &mut Window) {
    talk(window, "bicara-instruksi");
    says(window, SAID);
    window.click("bicara-instruksi");
    listening_to(window, false);
    run(window);
}

fn run(window: &mut Window) {
    window.click("agen-0");
    window.click("simpan-tugas");
    window.wait_for("Tugas terpilih");
    window.click("jalankan");
    until("hasilnya siap", || {
        window.cx.run_until_parked();
        board(window).tasks.iter().any(|task| task.status == TaskStatus::Review)
    });
    window.wait_for("Menunggu tinjauan");
}

fn reading(window: &mut Window, is_reading: bool) {
    until(if is_reading { "membacakan" } else { "berhenti membacakan" }, || {
        window.cx.run_until_parked();
        window.back.voice.is_reading() == is_reading
    });
}

fn read_so_far(window: &Window) -> usize {
    window.back.voice.state().read.len()
}

fn turn_on_reading(window: &mut Window) {
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window.click("bacakan-dikte");
    window.settle();
    assert!(window.back.app.device_settings().unwrap().reads_dictated);
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
}

/// T162: hasil dikte hanya tulisan. Kalimat yang meminta persetujuan pun tidak menekan apa-apa.
#[gpui::test]
fn speaking_fills_the_field_and_starts_nothing(cx: &mut TestAppContext) {
    let mut window = writing(Backstage::new(), cx);
    talk(&mut window, "bicara-instruksi");
    assert!(window.has("bicara-instruksi"));
    says(&mut window, "Tulis promosi");
    window.back.voice.state().last_words = Some(SAID.into());
    window.click("bicara-instruksi");
    listening_to(&mut window, false);
    window.wait_for(SAID);
    window.assert_hidden(LISTENING);
    assert!(board(&window).tasks.is_empty() && window.back.os.asked.lock().unwrap().is_empty());

    // Judul yang masih kosong diisi dari kalimat pertamanya.
    run(&mut window);
    let task = board(&window).tasks[0].clone();
    assert_eq!((&*task.title, &*task.instructions), ("Tulis promosi kopi", SAID));
    assert_eq!(read_so_far(&window), 0, "belum dinyalakan, jadi tidak dibacakan");

    // Catatan untuk hasilnya bisa didikte, dan keputusannya tetap menunggu tombol.
    talk(&mut window, "bicara-catatan");
    says(&mut window, "Setujui hasil ini.");
    window.click("bicara-catatan");
    listening_to(&mut window, false);
    assert_eq!(board(&window).tasks[0].status, TaskStatus::Review);
    assert_eq!(window.back.voice.state().listens, 2);
}

/// Judul yang sudah ditulis orangnya tidak diganti.
#[gpui::test]
fn a_title_the_person_wrote_is_kept(cx: &mut TestAppContext) {
    let mut window = writing(Backstage::new(), cx);
    window.fill("judul-tugas", "Judul saya");
    dictated(&mut window);
    assert_eq!(board(&window).tasks[0].title, "Judul saya");
}

/// T163: mikrofon hanya menyala selama tombol berhentinya terlihat, jendelanya di depan, dan kolomnya belum disentuh.
#[gpui::test]
fn the_microphone_never_stays_open_behind_the_person(cx: &mut TestAppContext) {
    let mut window = writing(Backstage::new(), cx);
    type Leaves = fn(&mut Window);
    let leaves: [(&str, Leaves); 5] = [
        ("mengetik di kolomnya", |window| window.fill("instruksi", "lalu")),
        ("isian yang ditutup", |window| window.click("batal-tugas")),
        ("halaman lain", |window| window.click("menu-pengaturan")),
        ("aplikasi lain di depan", |window| window.cx.deactivate_window()),
        ("COSMUS terkunci", |window| window.click("kunci")),
    ];
    for (count, (name, leave)) in leaves.into_iter().enumerate() {
        talk(&mut window, "bicara-instruksi");
        says(&mut window, "Tulis promosi");
        assert!(board(&window).tasks.is_empty(), "{name}");
        leave(&mut window);
        closed_while_speaking(&mut window, name);
        assert_eq!(window.back.voice.state().listens, count + 1, "{name}");
        // Kembali ke isian yang terbuka.
        window.cx.update(|window, _| window.activate_window());
        window.settle();
        if window.screen() == Screen::Locked {
            continue;
        }
        window.click("menu-tugas");
        window.wait(Screen::Tasks);
        if !window.has("bicara-instruksi") {
            window.click("tugas-baru");
        }
    }
    assert_eq!(window.screen(), Screen::Locked);
}

/// Yang berakhir sendiri menyebut sebabnya, dan yang sudah tertulis tetap ada.
#[gpui::test]
fn a_microphone_that_breaks_keeps_what_was_written(cx: &mut TestAppContext) {
    let mut window = writing(Backstage::new(), cx);
    talk(&mut window, "bicara-instruksi");
    says(&mut window, "Tulis promosi");
    window.back.voice.breaks();
    listening_to(&mut window, false);
    window.wait_for("Mikrofonnya terputus. Yang sudah tertulis tetap ada.");
    window.wait_for("Tulis promosi");
    // Tombolnya bisa ditekan lagi, dan yang berikutnya menyambung.
    talk(&mut window, "bicara-instruksi");
    window.back.voice.says("untuk toko");
    window.wait_for("Tulis promosi untuk toko");
}

/// T164: yang belum diizinkan tidak pernah mendengarkan. Izinnya hanya diminta dari Pengaturan.
#[gpui::test]
fn the_microphone_is_prepared_only_from_the_settings(cx: &mut TestAppContext) {
    let back = Backstage::new();
    (back.voice.state().hearing, back.voice.state().prepared) = (Hearing::Unprepared, Hearing::Denied);
    let mut window = writing(back, cx);
    window.click("bicara-instruksi");
    window.settle();
    window.wait_for("Lihat bagian Suara di Pengaturan");
    let state = |window: &Window| {
        let state = window.back.voice.state();
        (state.listens, state.prepares)
    };
    assert_eq!(state(&window), (0, 0));

    window.click("menu-pengaturan");
    window.wait_for("Belum disiapkan");
    window.click("siapkan-suara");
    window.wait_for("Mikrofon ditolak untuk COSMUS");
    window.back.voice.state().prepared = Hearing::Ready;
    window.click("siapkan-suara");
    window.wait_for("Siap. Tombol Bicara ada di bawah kolom");
    assert!(!window.has("siapkan-suara"));
    assert_eq!(state(&window), (0, 2));

    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    talk(&mut window, "bicara-instruksi");
}

/// Perangkat yang tidak bisa keduanya tidak menampilkan apa pun tentang suara.
#[gpui::test]
fn a_device_without_voice_shows_nothing_about_it(cx: &mut TestAppContext) {
    let back = Backstage::new();
    (back.voice.state().hearing, back.voice.state().can_read) = (Hearing::Unsupported, false);
    let mut window = writing(back, cx);
    window.settle();
    assert!(!window.has("bicara-instruksi"));
    window.fill("judul-tugas", "Promosi");
    window.fill("instruksi", "Tulis promosi.");
    run(&mut window);
    assert!(!window.has("bacakan-hasil") && !window.has("bicara-catatan"));
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    assert!(!window.has("bacakan-dikte") && !window.has("siapkan-suara"));
}

/// T167: hasil dibacakan hanya bila diminta, dan berhenti bila disuruh atau terkunci.
#[gpui::test]
fn a_result_is_read_until_the_person_stops_it(cx: &mut TestAppContext) {
    let mut window = writing(Backstage::new(), cx);
    window.fill("judul-tugas", "Promosi");
    window.fill("instruksi", "Tulis promosi.");
    run(&mut window);
    assert_eq!(read_so_far(&window), 0);
    window.click("bacakan-hasil");
    reading(&mut window, true);
    window.wait_for(READING);
    let result = window.back.voice.state().read[0].clone();
    assert!(result.contains("Contoh dari simulator"), "{result}");

    // Tetap terdengar di halaman lain, jadi tombol berhentinya ikut.
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window.click("berhenti-membaca");
    reading(&mut window, false);
    window.assert_hidden(READING);

    // Mulai bicara menghentikan bacaannya: keduanya tidak pernah bersamaan.
    window.click("menu-tugas");
    window.click("bacakan-hasil");
    reading(&mut window, true);
    talk(&mut window, "bicara-catatan");
    assert!(!window.back.voice.is_reading());
    window.click("bacakan-hasil");
    reading(&mut window, true);
    assert!(!window.back.voice.is_listening());

    window.click("kunci");
    window.wait(Screen::Locked);
    reading(&mut window, false);
    window.assert_hidden(READING);
    assert_eq!(read_so_far(&window), 3);
}

/// T168: yang dibacakan sendiri hanya hasil tugas yang didikte, sesudah dinyalakan, dan tidak pernah sesudah terkunci.
#[gpui::test]
fn only_a_dictated_task_is_read_by_itself(cx: &mut TestAppContext) {
    let mut window = writing(Backstage::new(), cx);
    turn_on_reading(&mut window);
    window.click("tugas-baru");
    window.fill("judul-tugas", "Diketik");
    window.fill("instruksi", "Tulis promosi.");
    run(&mut window);
    stays_silent(&mut window, 0, "yang diketik tidak dibacakan");
    window.click("setujui");
    window.settle();

    window.click("tugas-baru");
    dictated(&mut window);
    reading(&mut window, true);
    window.wait_for(READING);
    assert_eq!(read_so_far(&window), 1);
    window.click("berhenti-membaca");
    reading(&mut window, false);
    // Hasilnya masih menunggu tinjauan saat keadaan baru datang: hanya itu yang memicu bacaan.
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window.click("tenang");
    window.settle();
    assert!(window.back.app.device_settings().unwrap().is_calm);
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    stays_silent(&mut window, 1, "satu hasil dibacakan satu kali");
}

/// Terkunci melupakan yang ditunggu, jadi hasil yang siap sesudahnya tidak terdengar oleh orang berikutnya.
#[gpui::test]
fn a_result_that_waited_through_a_lock_is_not_read(cx: &mut TestAppContext) {
    let mut window = writing(Backstage::new(), cx);
    turn_on_reading(&mut window);
    window.click("tugas-baru");
    talk(&mut window, "bicara-instruksi");
    says(&mut window, SAID);
    window.click("bicara-instruksi");
    listening_to(&mut window, false);
    window.click("agen-0");
    window.click("simpan-tugas");
    window.wait_for("Tugas terpilih");
    window.back.os.is_locked.store(true, SeqCst);
    window.wait(Screen::Locked);
    window.back.os.is_locked.store(false, SeqCst);
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
    window.click("menu-tugas");
    window.click("tugas-0");
    window.click("jalankan");
    until("hasilnya siap", || {
        window.cx.run_until_parked();
        board(&window).tasks[0].status == TaskStatus::Review
    });
    window.wait_for("Menunggu tinjauan");
    stays_silent(&mut window, 0, "yang ditunggu sebelum terkunci sudah dilupakan");
}
