//! Kendali AI dari sudut pengguna: satu persetujuan untuk satu tujuan, dan satu jawaban untuk tiap langkah yang mengirim.
//! Desktop dan modelnya tiruan. AC-44, AC-56.

mod common;

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

use common::{Backstage, layar::control, until, window::Window};
use cosmus_ai_gateway::{Answer, Counted, InferenceGateway, Model, Reply, Request, Simulator};
use cosmus_app_core::{ControlRun, control_act};
use cosmus_approval::{Action, ControlKind};
use cosmus_desktop::Screen;
use cosmus_domain::automation::{APPROVAL_MS, ActionKey, ControlStatus, Purpose};
use cosmus_presence::Act;
use gpui::TestAppContext;

const GOAL: &str = "Catat stok hari ini, lalu laporkan isinya.";
const DONE: &str = r#"{"selesai":"Stok 40 tercatat."}"#;
/// Kontrolnya bernomor menurut abjad: Isi, Judul, Kirim.
const FILL: &str = r#"{"langkah":[{"aksi":"isi","nomor":1,"teks":"Stok 40"}]}"#;
const SEND: &str = r#"{"langkah":[{"aksi":"tekan","nomor":3}]}"#;

/// Model yang menjawab giliran demi giliran.
struct Pilot {
    inner: Simulator,
    answers: Mutex<VecDeque<&'static str>>,
}

impl InferenceGateway for Pilot {
    fn models(&self) -> Vec<Model> {
        self.inner.models()
    }
    fn count_tokens<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Counted<'a> {
        self.inner.count_tokens(model_ref, request)
    }
    fn generate<'a>(&'a self, _: &'a str, _: &'a Request) -> Reply<'a> {
        let text = self.answers.lock().unwrap().pop_front().unwrap_or(DONE).to_owned();
        Box::pin(async move { Answer { text: Ok(text), partial: None, usage: None } })
    }
}

/// Halaman aplikasi yang sudah diizinkan untuk `keys`, dengan model yang menjawab `answers`.
fn permitted<'a>(keys: &[ActionKey], answers: &[&'static str], cx: &'a mut TestAppContext) -> Window<'a> {
    let pilot = Pilot { inner: Simulator::new(Duration::ZERO), answers: Mutex::new(answers.to_vec().into()) };
    let mut window = Window::open(Backstage::with_model(Arc::new(pilot)), cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.fill("nama-proyek", "Kampanye");
    window.click("buat-proyek");
    window.wait_for("Belum ada tugas");
    window.click("ke-workflow");
    window.wait(Screen::Workflows);
    window.click("lepas-otomasi");
    window.wait_for("Otomasi siap");
    window.click("cari-aplikasi");
    window.click("daftarkan-0");
    for key in keys {
        window.click(format!("aksi-{}", key.as_str()).leak());
    }
    window.click("izinkan-aplikasi");
    window.wait_for("Editor kerja diizinkan");
    window
}

const CHANGING: &[ActionKey] = &[ActionKey::SetText, ActionKey::Invoke];

/// Persetujuan sesinya sedang terbuka.
fn reviewing<'a>(answers: &[&'static str], cx: &'a mut TestAppContext) -> Window<'a> {
    let mut window = permitted(CHANGING, answers, cx);
    window.fill("tujuan-kendali", GOAL);
    window.click("tinjau-kendali");
    window.wait_for("Izinkan AI bekerja di Editor kerja?");
    window
}

fn wait(window: &mut Window, ms: u64) {
    window.cx.executor().advance_clock(Duration::from_millis(ms));
    window.cx.run_until_parked();
}

/// Membaca sampai akhir, menunggu jedanya, lalu menekan tombol setujunya.
fn accept(window: &mut Window, id: &'static str) {
    wait(window, 800);
    for _ in 0..40 {
        if window.seen().contains("Semua isi sudah terlihat") {
            break;
        }
        window.click("lanjut-baca");
    }
    window.click(id);
    window.settle();
}

/// Yang dibuktikan sesudah otomasinya dilepas dan aplikasinya diizinkan.
fn asked(window: &Window) -> Vec<Act> {
    window.back.os.asked.lock().unwrap()[2..].to_vec()
}

fn session(window: &Window) -> Option<ControlRun> {
    window.back.app.opened().unwrap().unwrap().board.controls.first().cloned()
}

fn sent() -> Action {
    Action::Invoke { control: control(ControlKind::Button, "Kirim"), expect: None }
}

/// Menunggu langkah yang ditanyakan. Mengembalikan ID-nya.
fn question(window: &mut Window) -> String {
    let mut step = None;
    until("langkah ditanyakan", || {
        window.cx.run_until_parked();
        let run = session(window);
        step = run.and_then(|run| run.steps.into_iter().find(|step| step.status == ControlStatus::Waiting));
        step.is_some()
    });
    window.wait_for("Menunggu jawaban Anda");
    step.unwrap().id
}

fn ended(window: &mut Window) -> ControlRun {
    until("sesi berakhir", || {
        window.cx.run_until_parked();
        session(window).is_some_and(|run| !run.is_running)
    });
    session(window).unwrap()
}

/// AC-44: yang disetujui terbaca seluruhnya, disetujui satu kali, dan laporannya menunggu tinjauan.
#[gpui::test]
fn one_approval_carries_a_goal_to_its_report(cx: &mut TestAppContext) {
    let mut window = reviewing(&[FILL, DONE], cx);
    for text in [GOAL, "com.contoh.editor", "Tim pengembang", "Di perangkat ini", "25 langkah dan 10 menit"] {
        window.wait_for(text);
    }
    window.wait_for("Membayar, menghapus, login");
    // Belum dibaca seluruhnya, dan belum ada yang dimulai.
    window.click("mulai-kendali");
    window.settle();
    assert!(asked(&window).is_empty() && session(&window).is_none());

    accept(&mut window, "mulai-kendali");
    let run = ended(&mut window);
    assert_eq!(asked(&window), [Act::on(Purpose::AutomationRun, &run.run_id)]);
    let isi = control(ControlKind::TextArea, "Isi");
    assert_eq!(window.back.screen.effects(), [Action::SetText { control: isi, value: "Stok 40".into() }]);
    window.wait_for("Mengisi kolom Isi di Editor kerja");
    window.wait_for("1 dari 25");
    // Yang diberikan ke modelnya bisa dibaca lagi.
    window.assert_hidden("Hal yang bisa dipilih");
    window.click("putaran-0");
    window.wait_for("Dari catatan sesi ini");
    window.wait_for("aksi");
    // Laporannya terbaca di halaman sesinya, bukan hanya di Tugas.
    window.wait_for("Laporannya");
    window.wait_for("Stok 40 tercatat.");
    window.click("hasil-kendali");
    window.wait(Screen::Tasks);
    window.wait_for("Stok 40 tercatat.");
    window.wait_for("Catatan COSMUS: di Editor kerja, 1 langkah berhasil.");
}

/// Membatalkan persetujuan, juga dengan Escape, tidak memulai apa pun dan menyimpan tujuannya.
#[gpui::test]
fn closing_the_review_starts_nothing(cx: &mut TestAppContext) {
    let mut window = reviewing(&[], cx);
    window.click("batal-kendali");
    window.wait_for(GOAL);
    window.click("tinjau-kendali");
    window.wait_for("Izinkan AI bekerja di Editor kerja?");
    window.press("escape");
    window.assert_hidden("Izinkan AI bekerja di Editor kerja?");
    assert!(asked(&window).is_empty() && session(&window).is_none());
}

/// Dialog macOS yang dibatalkan membiarkan persetujuannya terbuka.
#[gpui::test]
fn a_refused_proof_starts_nothing(cx: &mut TestAppContext) {
    let mut window = reviewing(&[], cx);
    window.back.os.refuses.store(true, std::sync::atomic::Ordering::SeqCst);
    accept(&mut window, "mulai-kendali");
    assert_eq!(asked(&window).len(), 1);
    window.wait_for("Izinkan AI bekerja di Editor kerja?");
    assert!(session(&window).is_none());
}

/// AC-44: yang mengirim menunggu jawaban sendiri, dari halaman mana pun, dan terjadi satu kali.
#[gpui::test]
fn a_sending_step_waits_for_its_own_answer(cx: &mut TestAppContext) {
    let mut window = reviewing(&[SEND, DONE], cx);
    accept(&mut window, "mulai-kendali");
    let step = question(&mut window);
    assert!(window.back.screen.effects().is_empty());

    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.wait_for("Persetujuan · 1");
    window.click("persetujuan");
    window.wait_for("Menekan tombol Kirim di Editor kerja");
    window.wait_for("Sisa waktu");
    window.wait_for("Bisa mengirim ke luar perangkat");
    assert_eq!(asked(&window).len(), 1, "membukanya belum mengizinkan apa pun");
    window.click("izinkan-langkah");
    window.settle();
    assert_eq!(asked(&window).len(), 1, "terlalu cepat untuk dibaca");

    accept(&mut window, "izinkan-langkah");
    let run = ended(&mut window);
    assert_eq!(asked(&window)[1..], [control_act(&step)]);
    assert_eq!(window.back.screen.effects(), [sent()]);
    assert_eq!(run.steps[0].status, ControlStatus::Done);
}

/// Menolak tidak membutuhkan bukti, dan tombolnya tidak pernah ditekan. Daftarnya dibuka lagi sesudahnya.
#[gpui::test]
fn a_declined_step_never_happens(cx: &mut TestAppContext) {
    let mut window = reviewing(&[SEND, DONE], cx);
    accept(&mut window, "mulai-kendali");
    question(&mut window);
    window.click("menu-kantor");
    window.wait(Screen::Workspace);
    window.wait_for("Kendali AI di Editor kerja");
    window.click("antrean-langkah-0");
    window.wait_for("Hanya langkah ini yang Anda izinkan");
    window.click("tolak-langkah");
    let run = ended(&mut window);
    assert_eq!(run.steps[0].status, ControlStatus::Declined);
    assert_eq!(asked(&window).len(), 1);
    assert!(window.back.screen.effects().is_empty());
    window.assert_hidden("Hanya langkah ini yang Anda izinkan");
}

/// Pertanyaan yang tidak berlaku lagi hilang dari layar, dan tidak bisa dijawab.
#[gpui::test]
fn stopping_automation_takes_the_question_away(cx: &mut TestAppContext) {
    let mut window = reviewing(&[SEND, DONE], cx);
    accept(&mut window, "mulai-kendali");
    question(&mut window);
    window.click("tinjau-langkah");
    window.wait_for("Hanya langkah ini yang Anda izinkan");
    window.back.app.stop_automation().unwrap();
    let run = ended(&mut window);
    window.assert_hidden("Hanya langkah ini yang Anda izinkan");
    assert_eq!(run.code.as_deref(), Some("AUTOMATION_PAUSED"));
    window.wait_for("Otomasi dihentikan, atau COSMUS terkunci");
    assert!(window.back.screen.effects().is_empty());
}

/// Jawabannya hanya ditunggu lima menit.
#[gpui::test]
fn an_unanswered_step_ends_the_session(cx: &mut TestAppContext) {
    let mut window = reviewing(&[SEND, DONE], cx);
    accept(&mut window, "mulai-kendali");
    question(&mut window);
    window.back.pass(APPROVAL_MS + 1_000);
    let run = ended(&mut window);
    assert_eq!(run.code.as_deref(), Some("CONTROL_UNANSWERED"));
    window.wait_for("tidak dijawab dalam lima menit");
    assert!(window.back.screen.effects().is_empty());
}

/// Orangnya bisa menghentikan sesinya dari halamannya sendiri.
#[gpui::test]
fn a_session_can_be_stopped_from_its_page(cx: &mut TestAppContext) {
    let mut window = reviewing(&[SEND, DONE], cx);
    accept(&mut window, "mulai-kendali");
    question(&mut window);
    window.click("hentikan-kendali");
    ended(&mut window);
    window.wait_for("Dibatalkan");
    assert!(window.back.screen.effects().is_empty());
}

/// Tanpa izin melihat, AI tidak bisa memilih langkah. Dengan izin membaca saja, halamannya mengatakan batasnya.
#[gpui::test]
fn the_card_follows_what_the_app_may_do(cx: &mut TestAppContext) {
    let mut window = permitted(&[], &[], cx);
    window.wait_for("Aplikasi ini baru boleh dibaca");
    window.click("tinjau-kendali");
    window.wait_for("Tulis tujuannya dulu");
    // Tiga izin membaca dipilihkan saat didaftarkan. Yang tersisa hanya menggulir.
    window.click("bagian-izin");
    assert!(!window.has("tujuan-kendali"), "satu bagian tampil sekali waktu");
    window.click("aksi-ui.read");
    window.click("aksi-screen.read");
    window.click("izinkan-aplikasi");
    window.settle();
    until("bagiannya hilang", || !window.has("bagian-kendali"));
}

/// AC-45: di mode penunjuk COSMUS hanya menunjukkan. Yang menekan dan yang meminta lanjut adalah orangnya.
#[gpui::test]
fn a_guide_shows_the_step_and_the_person_goes_on(cx: &mut TestAppContext) {
    let mut window = permitted(&[], &[SEND, DONE], cx);
    window.click("cara-1");
    window.assert_hidden("Aplikasi ini baru boleh dibaca");
    window.fill("tujuan-kendali", GOAL);
    window.click("tinjau-kendali");
    window.wait_for("Izinkan AI memandu Anda di Editor kerja?");
    window.wait_for("COSMUS tidak menekan, mengetik, atau menggulir apa pun");
    accept(&mut window, "mulai-kendali");
    window.wait_for("Panduan AI di Editor kerja");
    window.wait_for("Giliran Anda");
    window.wait_in_panel("Menekan tombol Kirim di Editor kerja");
    window.wait_in_panel("Giliran Anda");
    window.click_in_panel("panel-lanjut");
    let run = ended(&mut window);
    assert_eq!(asked(&window), [Act::on(Purpose::AutomationRun, &run.run_id)], "hanya satu bukti");
    assert!(window.back.screen.effects().is_empty());
    assert_eq!(window.back.screen.screen().pointed, [sent()]);
    until("panel tertutup", || window.panel().is_none());
}

/// Panel melayang memberi tahu dan menghentikan. Persetujuannya tetap dibaca di jendela COSMUS.
#[gpui::test]
fn the_panel_follows_the_work_and_never_approves(cx: &mut TestAppContext) {
    let mut window = reviewing(&[SEND, DONE], cx);
    assert!(window.panel().is_none(), "belum ada yang berjalan");
    accept(&mut window, "mulai-kendali");
    question(&mut window);
    window.wait_in_panel("Kendali AI di Editor kerja");
    window.wait_in_panel("Menunggu jawaban Anda");
    let seen = window.panel_seen();
    for forbidden in ["Izinkan", "Setujui", "Jangan izinkan"] {
        assert!(!seen.contains(forbidden), "{forbidden}: {seen}");
    }
    window.click_in_panel("panel-tinjau");
    window.wait_for("Pertanyaan: Menekan tombol Kirim di Editor kerja");
    assert_eq!(asked(&window).len(), 1, "membukanya bukan persetujuan");
    window.click_in_panel("panel-hentikan");
    let run = ended(&mut window);
    assert_eq!(run.steps[0].status, ControlStatus::Failed);
    assert!(window.back.screen.effects().is_empty());
    let question = "Pertanyaan: Menekan tombol Kirim di Editor kerja";
    until("pertanyaannya tertutup", || !window.seen().contains(question));
    until("panel tertutup", || window.panel().is_none());
}

// Rekam layar

const PICTURES: [&[u8]; 2] = [include_bytes!("gambar/jendela-1.jpg"), include_bytes!("gambar/jendela-2.jpg")];
/// Membaca dari layar sudah terpilih di awal, jadi menekannya melepasnya.
const UNSEEN: &[ActionKey] = &[ActionKey::ScreenRead, ActionKey::SetText, ActionKey::Invoke];

fn frames(window: &Window, run_id: &str) -> usize {
    (1..).take_while(|number| window.back.app.film_frame(run_id, *number).is_ok()).count()
}

/// AC-56: sakelarnya mati di awal, persetujuannya menyebut rekamannya, dan rekamannya bisa ditonton lalu dihapus di halaman
/// sesinya.
#[gpui::test]
fn a_recorded_session_can_be_watched_and_removed(cx: &mut TestAppContext) {
    let mut window = permitted(CHANGING, &[SEND, DONE], cx);
    assert!(!window.back.app.opened().unwrap().unwrap().board.records);
    window.fill("tujuan-kendali", GOAL);
    window.click("tinjau-kendali");
    window.wait_for("Tidak direkam");
    window.click("batal-kendali");
    window.click("rekam-sesi");
    until("sakelarnya menyala", || {
        window.cx.run_until_parked();
        window.back.app.opened().unwrap().unwrap().board.records
    });
    window.back.screen.screen().picture = Some(PICTURES[0].to_vec());
    window.click("tinjau-kendali");
    window.wait_for("disimpan sebagai gambar setiap dua detik");
    window.wait_for("tidak dikirim ke mana pun");
    accept(&mut window, "mulai-kendali");
    let step = question(&mut window);
    let run_id = session(&window).unwrap().run_id;
    until("gambar pertama", || frames(&window, &run_id) == 1);
    window.back.screen.screen().picture = Some(PICTURES[1].to_vec());
    until("gambar kedua", || frames(&window, &run_id) == 2);
    window.click("tinjau-langkah");
    window.wait_for("Izinkan");
    assert_eq!(control_act(&step), Act::on(Purpose::ExternalSend, &step));
    accept(&mut window, "izinkan-langkah");
    ended(&mut window);

    window.wait_for("2 gambar, ");
    window.assert_hidden("Gambar 1 dari 2");
    window.click("lihat-rekaman");
    window.wait_for("Gambar 1 dari 2");
    window.click("gambar-berikutnya");
    window.wait_for("Gambar 2 dari 2");
    // Dari gambar terakhir, memutar mulai lagi dari awal dan berhenti sendiri di akhirnya.
    window.click("putar-rekaman");
    window.wait_for("Gambar 1 dari 2");
    window.wait_for("Jeda");
    wait(&mut window, 800);
    window.wait_for("Gambar 2 dari 2");
    window.wait_for("Putar");
    window.click("gambar-sebelumnya");
    window.wait_for("Gambar 1 dari 2");

    window.click("hapus-rekaman");
    window.wait_for("Ya, hapus rekamannya");
    assert_eq!(frames(&window, &run_id), 2, "klik pertama hanya bertanya");
    window.click("hapus-rekaman");
    window.wait_for("Rekamannya tidak ada");
    window.assert_hidden("Gambar 1 dari 2");
    assert_eq!(frames(&window, &run_id), 0);
}

/// Sakelarnya menyala, tetapi aplikasinya belum boleh dilihat layarnya.
#[gpui::test]
fn the_agreement_says_why_nothing_is_recorded(cx: &mut TestAppContext) {
    let mut window = permitted(UNSEEN, &[DONE], cx);
    window.back.app.set_records(true).unwrap();
    window.fill("tujuan-kendali", GOAL);
    window.click("tinjau-kendali");
    window.wait_for("Tidak direkam, karena aplikasi ini belum diizinkan");
    accept(&mut window, "mulai-kendali");
    ended(&mut window);
    window.wait_for("0 dari 25");
    window.assert_hidden("Rekaman layar");
    assert_eq!(window.back.screen.screen().shots, 0);
}
