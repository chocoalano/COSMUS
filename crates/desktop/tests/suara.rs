//! Suara dari sudut pengguna: tugas diberikan dalam percakapan, kolom perintah diisi dengan bicara, dan hasil dibacakan.
//! Bicara tidak pernah menekan tombol. AC-57.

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

/// T164: yang belum diizinkan tidak pernah mendengarkan. Izinnya hanya diminta tombol yang menyebutnya.
#[gpui::test]
fn the_microphone_is_prepared_only_by_its_button(cx: &mut TestAppContext) {
    let back = Backstage::new();
    (back.voice.state().hearing, back.voice.state().prepared) = (Hearing::Unprepared, Hearing::Denied);
    let mut window = writing(back, cx);
    window.click("bicara-instruksi");
    window.wait_for("Suara belum siap");
    let state = |window: &Window| {
        let state = window.back.voice.state();
        (state.listens, state.prepares)
    };
    assert_eq!(state(&window), (0, 0));

    // Tombolnya ada di tempat orangnya berada, dan keterangannya mengikuti jawaban macOS.
    window.wait_for("Belum disiapkan");
    window.click("percakapan-siapkan");
    window.wait_for("Mikrofon ditolak untuk COSMUS");
    window.click("percakapan-tutup");
    window.assert_hidden("Suara belum siap");

    window.click("menu-pengaturan");
    window.back.voice.state().prepared = Hearing::Ready;
    window.click("siapkan-suara");
    window.wait_for("Siap. Tekan Bicara di bagian atas");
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
    assert!(!window.has("bicara-instruksi") && !window.has("percakapan"));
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

// Percakapan

const ORDER: &str = "Tulis promosi kopi";

/// Ruang kerja yang baru dibuat, tanpa proyek dan tanpa halaman tugas.
fn at_the_office(back: Backstage, cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::open(back, cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window
}

/// Mengucapkan satu kalimat, dan mengakhirinya dengan tombol.
fn orders(window: &mut Window, sentence: &str) {
    listening_to(window, true);
    window.back.voice.says(sentence);
    window.wait_for(sentence);
    window.click("percakapan-bicara");
    listening_to(window, false);
}

/// Menunggu kalimat itu terdengar, lalu menyelesaikannya.
fn finishes_reading(window: &mut Window, line: &str) {
    until(line, || {
        window.cx.run_until_parked();
        let is_said = window.back.voice.state().read.last().is_some_and(|read| read.contains(line));
        is_said && window.back.voice.is_reading()
    });
    cosmus_voice::Voice::hush(&*window.back.voice);
    window.settle();
}

/// Dari tombol di kepala jendela sampai jawabannya terdengar, tanpa membuat proyek atau mengisi apa pun.
#[gpui::test]
fn a_task_is_given_and_answered_by_voice(cx: &mut TestAppContext) {
    let mut window = at_the_office(Backstage::new(), cx);
    window.click("percakapan");
    window.wait_for("Silakan bicara");
    orders(&mut window, ORDER);
    window.wait_for("Sebentar lagi dikerjakan");
    assert!(window.has("percakapan-tutup"));
    finishes_reading(&mut window, "Saya kerjakan: Tulis promosi kopi");
    window.wait_for("Dikerjakan");
    finishes_reading(&mut window, "Contoh dari simulator");

    // Tugasnya ada di halaman Tugas dan menunggu keputusan orangnya.
    window.click("percakapan-tugas");
    window.wait(Screen::Tasks);
    window.wait_for("Menunggu tinjauan");
    let board = board(&window);
    assert_eq!(board.projects[0].name, "Dari suara");
    assert_eq!((&*board.tasks[0].title, board.tasks[0].status), (ORDER, TaskStatus::Review));
    assert!(window.back.os.asked.lock().unwrap().is_empty(), "meminta persetujuan");

    // Bilahnya tetap ada di halaman lain, dan menutupnya mematikan mikrofon.
    listening_to(&mut window, true);
    window.click("percakapan-tutup");
    listening_to(&mut window, false);
    assert!(!window.has("percakapan-tutup"));
}

/// Dari aplikasi lain: panelnya tampil selama mikrofonnya menyala, dan bisa menutupnya. T163.
#[gpui::test]
fn the_talk_follows_the_person_to_other_apps(cx: &mut TestAppContext) {
    let mut window = at_the_office(Backstage::new(), cx);
    window.cx.deactivate_window();
    window.settle();
    assert!(window.panel().is_none());
    let from_afar = |window: &mut Window| {
        let shell = window.shell.clone();
        window.cx.update(|window, cx| shell.update(cx, |shell, cx| shell.converse_from_afar(window, cx)));
        window.settle();
    };
    from_afar(&mut window);
    window.wait_in_panel("Silakan bicara");
    listening_to(&mut window, true);
    window.back.voice.says(ORDER);
    window.wait_in_panel(ORDER);
    // Pintasan yang sama mengakhiri kalimatnya.
    from_afar(&mut window);
    listening_to(&mut window, false);
    window.wait_in_panel("Sebentar lagi dikerjakan");
    // Kembali ke COSMUS: bilahnya yang tampil, dan percakapannya sama.
    window.cx.update(|window, _| window.activate_window());
    window.settle();
    assert!(window.panel().is_none());
    window.wait_for("Sebentar lagi dikerjakan");
    window.cx.deactivate_window();
    window.wait_in_panel("Sebentar lagi dikerjakan");
    window.click_in_panel("percakapan-tutup");
    assert!(window.panel().is_none() && !window.back.voice.is_reading());
    assert!(board(&window).tasks.is_empty(), "dikerjakan sesudah dibatalkan");
}

/// T162: terkunci menutup percakapannya di bilah dan di panel, dan pintasannya tidak membuka mikrofon.
#[gpui::test]
fn a_locked_cosmus_does_not_talk(cx: &mut TestAppContext) {
    let mut window = at_the_office(Backstage::new(), cx);
    window.click("percakapan");
    listening_to(&mut window, true);
    window.click("kunci");
    window.wait(Screen::Locked);
    closed_while_speaking(&mut window, "COSMUS terkunci");
    let shell = window.shell.clone();
    window.cx.update(|window, cx| shell.update(cx, |shell, cx| shell.converse_from_afar(window, cx)));
    window.settle();
    assert_eq!(window.back.voice.state().listens, 1);
    assert!(window.panel().is_none() && !window.has("percakapan"));
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
    assert!(window.has("percakapan") && !window.has("percakapan-tutup"), "tidak ada sisa percakapannya");
}

/// Percakapan, dikte, dan bacaan tidak pernah bersamaan.
#[gpui::test]
fn only_one_voice_at_a_time(cx: &mut TestAppContext) {
    let mut window = writing(Backstage::new(), cx);
    talk(&mut window, "bicara-instruksi");
    window.click("percakapan");
    window.wait_for("Silakan bicara");
    window.assert_hidden(LISTENING);
    listening_to(&mut window, true);
    talk(&mut window, "bicara-instruksi");
    window.assert_hidden("Silakan bicara");
    says(&mut window, "Tulis promosi");
    assert!(board(&window).tasks.is_empty());
}
