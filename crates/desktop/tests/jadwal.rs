//! Jadwal, tenggat, dan prioritas dari sudut pengguna. AC-43.

mod common;

use std::sync::Arc;

use common::{layar::control, until, window::Window};
use cosmus_app_core::{
    Board, Definition, FireOutcome, Planned, Repeat, ScheduleState, StepDraft, new_id,
    rules::{Priority, TaskStatus, Template},
};
use cosmus_approval::{Action, ControlKind};
use cosmus_desktop::Screen;
use cosmus_domain::automation::{ActionKey, FlowStatus};
use gpui::TestAppContext;

const MINUTE: i64 = 60_000;

fn board(window: &Window) -> Arc<Board> {
    window.back.app.opened().unwrap().unwrap().board
}

/// Halaman Tugas di ruang kerja baru dengan satu proyek.
fn project(cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::signed_in(cx);
    window.create("Studio");
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.fill("nama-proyek", "Kampanye");
    window.click("buat-proyek");
    window.wait_for("Belum ada tugas");
    window
}

/// Checklist untuk Raka, yang dikerjakan tanpa model.
fn task(window: &mut Window, title: &str) {
    window.click("tugas-baru");
    window.fill("judul-tugas", title);
    window.fill("instruksi", "cari: harga");
    window.click("jenis-checklist");
    window.click("agen-0");
}

fn save_task(window: &mut Window, title: &str) {
    window.click("simpan-tugas");
    window.wait_for(&format!("Tugas terpilih: {title}"));
}

fn replace(window: &mut Window, id: &'static str, text: &str) {
    window.click(id);
    window.press("secondary-a");
    window.cx.simulate_input(text);
}

/// `09.05` di UTC, `minutes` menit dari sekarang.
fn in_minutes(window: &Window, minutes: i64) -> String {
    let at = (window.back.app.now_ms() / MINUTE + minutes) % 1_440;
    format!("{:02}.{:02}", at / 60, at % 60)
}

fn save(window: &mut Window) {
    window.click("simpan-jadwal");
    until("jadwal tersimpan", || {
        window.cx.run_until_parked();
        !window.has("simpan-jadwal")
    });
    window.settle();
}

/// Yang dijadwalkan adalah salinan tugasnya. Hasilnya bisa dibuka dari jadwal, juga alasan bila tidak dikerjakan.
#[gpui::test]
fn a_task_is_scheduled_and_its_result_is_found_from_the_schedule(cx: &mut TestAppContext) {
    let mut window = project(cx);
    task(&mut window, "Cek harga");
    save_task(&mut window, "Cek harga");
    window.click("jadwalkan-tugas");
    window.wait(Screen::Workflows);
    window.wait_for("Jadwal hanya menyiapkan pekerjaan");
    replace(&mut window, "jadwal-judul", "Cek harga harian");
    let clock = in_minutes(&window, 3);
    replace(&mut window, "jadwal-jam", &clock);
    replace(&mut window, "jadwal-zona", "UTC");
    window.wait_for("Berikutnya: ");
    save(&mut window);

    window.wait_for(&format!("Setiap hari pukul {clock} (UTC)"));
    let schedule = board(&window).schedules[0].clone();
    assert_eq!((schedule.title.as_str(), schedule.catches_up), ("Cek harga harian", true));
    let Planned::Task(planned) = &schedule.work else { panic!("{schedule:?}") };
    assert_eq!((planned.instructions.as_str(), planned.template), ("cari: harga", Template::Checklist));
    window.wait_for("Belum pernah berjalan");

    window.back.pass(4 * MINUTE);
    window.wait_for("Dikerjakan di perangkat ini");
    window.click("hasil-jadwal-0");
    window.wait(Screen::Tasks);
    window.wait_for("Tugas terpilih: Cek harga harian");
    until("hasilnya menunggu tinjauan", || {
        window.cx.run_until_parked();
        board(&window).tasks[1].status == TaskStatus::Review
    });
    assert_eq!(board(&window).tasks[0].status, TaskStatus::Ready, "tugas asalnya tidak ikut berjalan");
}

/// Workflow dengan satu pertanyaan, yang sudah aktif dan terpilih.
fn workflow(window: &mut Window) {
    window.click("ke-workflow");
    window.wait(Screen::Workflows);
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    window.click("cari-aplikasi");
    window.click("daftarkan-0");
    window.click(format!("aksi-{}", ActionKey::SetText.as_str()).leak());
    window.click("izinkan-aplikasi");
    window.wait_for("Editor kerja diizinkan");
    let (app, board) = (window.back.app.clone(), board(window));
    let action = Action::SetText { control: control(ControlKind::TextField, "Judul"), value: String::new() };
    let step = StepDraft {
        target_id: board.targets[0].id.clone(),
        wait_s: None,
        action,
        ask: Some("Judul laporannya apa?".into()),
    };
    let id = app.create_workflow(&board.projects[0].id, "Isi laporan", &new_id()).unwrap();
    let version = app.save_workflow(&id, 1, &Definition::new(vec![step])).unwrap();
    app.activate_workflow(&id, 2, &version).unwrap();
    window.wait_for("Aktif: versi 1");
    window.click("workflow-0");
}

/// Jawabannya ikut tersimpan, dan saat waktunya tiba yang muncul hanya usulan.
#[gpui::test]
fn a_scheduled_workflow_keeps_its_answers_and_only_asks_for_approval(cx: &mut TestAppContext) {
    let mut window = project(cx);
    workflow(&mut window);
    window.click("jadwalkan-workflow");
    window.wait_for("Judul laporannya apa?");
    window.click("simpan-jadwal");
    window.wait_for("Jawab semua pertanyaannya dulu.");
    window.fill("jawaban-1", "Laporan pagi");
    let clock = in_minutes(&window, 3);
    replace(&mut window, "jadwal-jam", &clock);
    replace(&mut window, "jadwal-zona", "UTC");
    save(&mut window);
    let schedule = board(&window).schedules[0].clone();
    let Planned::Workflow { values, .. } = &schedule.work else { panic!("{schedule:?}") };
    assert_eq!(values, &["Laporan pagi"]);

    window.back.pass(4 * MINUTE);
    window.wait_for("Run menunggu persetujuan Anda");
    assert_eq!(board(&window).flows[0].status, FlowStatus::PendingApproval);
    assert!(window.back.screen.effects().is_empty());
    window.click("hasil-jadwal-0");
    window.wait_for("oleh Ani, dari jadwal");
}

/// Hari, tanggal, dan zona yang dipilih adalah yang tersimpan, dan jadwalnya bisa diubah, dijeda, serta dihapus.
#[gpui::test]
fn a_schedule_is_changed_paused_resumed_and_removed(cx: &mut TestAppContext) {
    let mut window = project(cx);
    task(&mut window, "Cek harga");
    save_task(&mut window, "Cek harga");
    window.click("jadwalkan-tugas");
    window.click("ulang-weekly");
    replace(&mut window, "jadwal-zona", "Asia/Tokyo");
    replace(&mut window, "jadwal-jam", "7.30");
    window.click("simpan-jadwal");
    window.wait_for("Pilih setidaknya satu hari.");
    window.click("hari-5");
    window.click("hari-1");
    window.click("jadwal-susul");
    save(&mut window);
    window.wait_for("Setiap Senin dan Jumat pukul 07.30 (Asia/Tokyo)");
    let schedule = board(&window).schedules[0].clone();
    let timing = schedule.timing().unwrap();
    assert_eq!((timing.repeat(), timing.zone()), (&Repeat::Weekly(vec![1, 5]), "Asia/Tokyo"));
    assert!(!schedule.catches_up);

    window.click("ubah-jadwal");
    window.click("ulang-monthly");
    replace(&mut window, "jadwal-hari-bulan", "31");
    save(&mut window);
    window.wait_for("Setiap tanggal 31 pukul 07.30 (Asia/Tokyo)");
    window.wait_for("Bulan yang lebih pendek memakai hari terakhirnya");
    assert_eq!(board(&window).schedules.len(), 1);
    assert!(!board(&window).schedules[0].catches_up, "pilihannya tidak kembali ke bawaan");

    window.click("jeda-jadwal");
    window.wait_for("Dijeda");
    assert_eq!(board(&window).schedules[0].state, ScheduleState::Paused);
    window.click("lanjut-jadwal");
    until("berjalan lagi", || board(&window).schedules[0].state == ScheduleState::Active);
    window.click("hapus-jadwal");
    window.wait_for("Ya, hapus jadwal");
    assert_eq!(board(&window).schedules.len(), 1, "satu klik belum menghapus");
    window.click("hapus-jadwal");
    until("jadwalnya hilang", || board(&window).schedules.is_empty());
    window.assert_hidden("Setiap tanggal 31");
}

/// Waktu yang tidak bisa dipakai dijelaskan di tempatnya, dan tidak ada yang tersimpan.
#[gpui::test]
fn a_time_that_cannot_be_used_is_explained(cx: &mut TestAppContext) {
    let mut window = project(cx);
    task(&mut window, "Cek harga");
    save_task(&mut window, "Cek harga");
    window.click("jadwalkan-tugas");
    for (id, wrong, right, told) in [
        ("jadwal-jam", "25.00", "09.00", "Tulis jamnya seperti 09.00, dari"),
        ("jadwal-zona", "Jakarta", "Asia/Jakarta", "Zona waktu ini tidak dikenal"),
    ] {
        replace(&mut window, id, wrong);
        window.click("simpan-jadwal");
        window.wait_for(told);
        replace(&mut window, id, right);
    }
    window.click("ulang-monthly");
    replace(&mut window, "jadwal-hari-bulan", "32");
    window.click("simpan-jadwal");
    window.wait_for("Tulis tanggalnya dari 1 sampai 31.");
    window.click("ulang-once");
    replace(&mut window, "jadwal-tanggal", "31-02-2027");
    window.click("simpan-jadwal");
    window.wait_for("Tulis tanggalnya seperti 2026-12-31");
    replace(&mut window, "jadwal-tanggal", "2020-01-01");
    window.click("simpan-jadwal");
    window.wait_for("Waktunya sudah lewat");
    assert!(board(&window).schedules.is_empty());
    // Yang sedang ditulis tidak hilang karena membuka halaman lain.
    window.click("menu-kantor");
    window.click("menu-tugas");
    window.click("ke-workflow");
    replace(&mut window, "jadwal-tanggal", "2099-01-01");
    save(&mut window);
    window.wait_for("Sekali, 1 Jan 2099 pukul 09.00 (Asia/Jakarta)");
}

/// Yang tidak dikerjakan tampil dengan alasannya, bukan diam-diam hilang.
#[gpui::test]
fn a_time_that_was_not_used_says_why(cx: &mut TestAppContext) {
    let mut window = project(cx);
    task(&mut window, "Cek harga");
    save_task(&mut window, "Cek harga");
    window.click("jadwalkan-tugas");
    let clock = in_minutes(&window, 2);
    replace(&mut window, "jadwal-jam", &clock);
    replace(&mut window, "jadwal-zona", "UTC");
    window.click("jadwal-susul");
    save(&mut window);
    // Perangkatnya tidur, lalu orangnya kembali.
    window.back.clock.step(20 * MINUTE);
    window.back.app.tick(false);
    window.wait(Screen::Locked);
    window.back.runtime.block_on(window.back.app.verify()).unwrap();
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
    window.click("menu-tugas");
    window.click("ke-workflow");
    until("saatnya terpakai", || {
        window.cx.run_until_parked();
        !board(&window).schedules[0].fires.is_empty()
    });
    assert_eq!(board(&window).schedules[0].fires[0].outcome, FireOutcome::Missed);
    window.wait_for("Terlewat: COSMUS tertutup, perangkatnya tidur, atau sesinya tidak berlaku saat itu.");
    assert_eq!(board(&window).tasks.len(), 1);
}

/// Pilihannya baru ada kalau ada yang ditunggu, dan prasyarat yang disetujui memulai tugas berikutnya.
#[gpui::test]
fn a_task_may_start_by_itself_once_its_prerequisite_is_approved(cx: &mut TestAppContext) {
    let mut window = project(cx);
    task(&mut window, "Pertama");
    assert!(!window.has("mulai-sendiri"));
    save_task(&mut window, "Pertama");
    task(&mut window, "Kedua");
    window.click("prasyarat-0");
    window.click("mulai-sendiri");
    save_task(&mut window, "Kedua");
    window.wait_for("Mulai sendiri setelah prasyaratnya disetujui");
    assert!(board(&window).tasks[1].starts_itself);

    window.click("tugas-0");
    window.click("jalankan");
    window.wait_for("Menunggu tinjauan");
    window.click("setujui");
    until("tugas kedua dikerjakan", || {
        window.cx.run_until_parked();
        board(&window).tasks[1].status == TaskStatus::Review
    });
}

/// Tenggat dan prioritas mengurutkan daftar, bertahan saat tugasnya diubah, dan pencarian menyempitkannya.
#[gpui::test]
fn deadlines_and_priorities_order_the_list_and_search_narrows_it(cx: &mut TestAppContext) {
    let mut window = project(cx);
    task(&mut window, "Naskah promosi");
    save_task(&mut window, "Naskah promosi");
    task(&mut window, "Bayar vendor");
    window.fill("tenggat", "31-12-2099");
    window.click("simpan-tugas");
    window.wait_for("Tulis tenggatnya seperti 2026-12-31");
    replace(&mut window, "tenggat", "2020-01-31");
    window.click("prioritas-high");
    save_task(&mut window, "Bayar vendor");
    window.wait_for("Lewat tenggat 31 Jan 2020");
    window.wait_for("Prioritas tinggi");
    let stored = board(&window).tasks[1].clone();
    assert_eq!((stored.due_on.as_deref(), stored.priority), (Some("2020-01-31"), Priority::High));

    window.click("tugas-1");
    window.wait_for("Tugas terpilih: Naskah promosi");
    window.click("tugas-0");
    window.wait_for("Tugas terpilih: Bayar vendor");
    window.click("ubah-tugas");
    save_task(&mut window, "Bayar vendor");
    let kept = board(&window).tasks[1].clone();
    assert_eq!(
        (kept.due_on, kept.priority),
        (stored.due_on, stored.priority),
        "mengubah isi tidak melepasnya"
    );

    window.fill("cari-tugas", "naskah");
    window.wait_for("1 dari 2 tugas");
    window.click("tugas-0");
    window.wait_for("Tugas terpilih: Naskah promosi");
    window.fill("cari-tugas", " tidak ada");
    window.wait_for("Tidak ada tugas yang cocok");
}
