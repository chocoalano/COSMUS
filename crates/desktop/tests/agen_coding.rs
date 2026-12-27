#![cfg(unix)]
//! Agen coding dari sudut pengguna: menghubungkannya, membaca permintaannya, lalu menyetujui atau menolaknya. Agennya
//! tiruan dan tersambung lewat soket sungguhan. AC-55, T156, T157.

mod common;

use std::time::Duration;

use common::{Backstage, until, window::Window};
use cosmus_app_core::{ControlRun, Guests};
use cosmus_desktop::Screen;
use cosmus_domain::automation::{APPROVAL_MS, ActionKey, Purpose};
use cosmus_guest_door::{Answer, Ask, Call, Ear, Hello, Mouth};
use cosmus_presence::Act;
use gpui::TestAppContext;
use serde_json::json;
use tokio::net::{
    UnixStream,
    unix::{OwnedReadHalf, OwnedWriteHalf},
};

const GOAL: &str = "Catat stok hari ini di naskahnya.";

/// Agen yang sudah tersambung ke COSMUS.
struct Agent {
    ear: Ear<OwnedReadHalf>,
    mouth: Mouth<OwnedWriteHalf>,
}

impl Agent {
    fn start(window: &Window, guest: String) -> Self {
        let socket = guests(window).door.unwrap().socket;
        // Berkasnya sempat ada sebelum siap menerima.
        until("pintunya terbuka", || std::os::unix::net::UnixStream::connect(&socket).is_ok());
        window.back.runtime.block_on(async {
            let (read, write) = UnixStream::connect(socket).await.unwrap().into_split();
            let mut mouth = Mouth::new(write);
            mouth.say(&Hello { guest }).await.unwrap();
            Self { ear: Ear::new(read, 1 << 20), mouth }
        })
    }

    fn asks(&mut self, window: &Window, id: u64, what: Ask) {
        window.back.runtime.block_on(self.mouth.say(&Call { id, what })).unwrap();
    }

    fn hears(&mut self, window: &Window) -> Answer {
        window.back.runtime.block_on(async {
            let heard = tokio::time::timeout(Duration::from_secs(10), self.ear.hear()).await;
            heard.expect("tidak ada jawaban").unwrap().unwrap()
        })
    }
}

fn guests(window: &Window) -> Guests {
    window.back.app.guests().unwrap()
}

fn session(window: &Window) -> Option<ControlRun> {
    window.back.app.opened().unwrap().unwrap().board.controls.first().cloned()
}

fn wait(window: &mut Window, ms: u64) {
    window.cx.executor().advance_clock(Duration::from_millis(ms));
    window.cx.run_until_parked();
}

/// Pengaturan di ruang kerja dengan satu proyek dan satu aplikasi yang boleh diubah.
fn settings(cx: &mut TestAppContext) -> Window<'_> {
    let mut window = Window::open(Backstage::new(), cx);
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
    for key in [ActionKey::SetText, ActionKey::Invoke] {
        window.click(format!("aksi-{}", key.as_str()).leak());
    }
    window.click("izinkan-aplikasi");
    window.wait_for("Editor kerja diizinkan");
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window
}

fn connect(window: &mut Window) -> String {
    window.click("tambah-agen-coding");
    window.fill("nama-agen-coding", "Claude Code");
    window.click("simpan-agen-coding");
    window.wait_for("tempel perintahnya di terminal");
    guests(window).known[0].id.clone()
}

/// Permintaannya sudah terlihat di daftar yang menunggu.
fn asked(cx: &mut TestAppContext) -> (Window<'_>, Agent) {
    let mut window = settings(cx);
    let guest = connect(&mut window);
    let mut agent = Agent::start(&window, guest);
    let start =
        Ask::StartSession { app: "Editor kerja".into(), goal: GOAL.into(), steps: Some(7), minutes: Some(4) };
    agent.asks(&window, 1, start);
    window.wait_for("Persetujuan · 1");
    (window, agent)
}

/// Yang dibuktikan sesudah otomasinya dilepas dan aplikasinya diizinkan.
fn proven(window: &Window) -> Vec<Act> {
    window.back.os.asked.lock().unwrap()[2..].to_vec()
}

fn accept(window: &mut Window) {
    wait(window, 800);
    for _ in 0..40 {
        if window.seen().contains("Semua isi sudah terlihat") {
            break;
        }
        window.click("lanjut-baca");
    }
    window.click("mulai-kendali");
    window.settle();
}

/// Menghubungkan agen tidak memberi izin apa pun, dan mencabutnya butuh dua klik.
#[gpui::test]
fn an_agent_is_connected_by_name_and_removed_in_two_clicks(cx: &mut TestAppContext) {
    let mut window = settings(cx);
    window.wait_for("Belum ada agen coding yang dihubungkan.");
    window.click("tambah-agen-coding");
    window.click("simpan-agen-coding");
    window.wait_for("Tulis nama agennya dulu.");
    window.fill("nama-agen-coding", "Claude Code");
    window.click("simpan-agen-coding");
    window.wait_for("Belum pernah tersambung");
    // Di sini programnya memang tidak ada di samping tesnya.
    window.wait_for("Program penghubungnya tidak ditemukan");
    assert!(proven(&window).is_empty());

    let guest = guests(&window).known[0].id.clone();
    let mut agent = Agent::start(&window, guest);
    agent.asks(&window, 1, Ask::ListApps {});
    assert!(agent.hears(&window).text.contains("Editor kerja"));
    window.wait_for("Tersambung");

    window.click("cabut-agen-0");
    assert_eq!(guests(&window).known.len(), 1);
    window.wait_for("Ya, cabut");
    window.click("cabut-agen-0");
    window.wait_for("Sambungannya dicabut.");
    assert!(guests(&window).known.is_empty());
}

/// AC-55: orangnya membaca siapa yang meminta, tujuannya, dan ke mana tulisannya pergi sebelum menyetujui.
#[gpui::test]
fn a_request_is_read_and_approved_like_any_other_session(cx: &mut TestAppContext) {
    let (mut window, mut agent) = asked(cx);
    assert_eq!(window.back.os.badge.load(std::sync::atomic::Ordering::SeqCst), 1);
    window.click("persetujuan");
    window.wait_for("Izinkan Claude Code bekerja di Editor kerja?");
    for text in [
        "Tujuannya, ditulis oleh Claude Code",
        GOAL,
        "mengirimnya ke layanan modelnya sendiri, di luar kendali COSMUS",
        "gambar layar tidak pernah",
        "paling banyak 7 langkah dan 4 menit",
    ] {
        window.wait_for(text);
    }
    assert!(session(&window).is_none());
    accept(&mut window);
    let run = session(&window).unwrap();
    assert_eq!(proven(&window), [Act::on(Purpose::AutomationRun, &run.run_id)]);
    let screen = agent.hears(&window);
    assert!(!screen.is_error && screen.text.contains(GOAL));

    let turn = json!({ "langkah": [{ "aksi": "isi", "nomor": 1, "teks": "Stok 40" }] });
    agent.asks(&window, 2, Ask::TakeSteps { turn });
    assert!(agent.hears(&window).text.contains("Stok 40"));
    window.wait_for("Yang diserahkan ke agennya");
    agent.asks(&window, 3, Ask::TakeSteps { turn: json!({ "selesai": "Stok tercatat." }) });
    assert!(agent.hears(&window).text.contains("selesai"));
    until("sesinya berakhir", || session(&window).is_some_and(|run| !run.is_running));
}

#[gpui::test]
fn a_refused_request_starts_nothing(cx: &mut TestAppContext) {
    let (mut window, mut agent) = asked(cx);
    window.click("persetujuan");
    window.wait_for("Izinkan Claude Code bekerja di Editor kerja?");
    window.click("batal-kendali");
    assert!(agent.hears(&window).text.contains("tidak menyetujui"));
    window.assert_hidden("Izinkan Claude Code bekerja");
    assert!(guests(&window).requests.is_empty() && session(&window).is_none());
    assert!(proven(&window).is_empty());
}

/// Menutup persetujuannya tidak menjawabnya, dan permintaan yang ditarik menutup persetujuan yang sedang dibaca.
#[gpui::test]
fn a_request_that_is_gone_can_no_longer_be_approved(cx: &mut TestAppContext) {
    let (mut window, mut agent) = asked(cx);
    window.click("persetujuan");
    window.wait_for("Izinkan Claude Code bekerja di Editor kerja?");
    window.click("tutup-permintaan");
    window.assert_hidden("Izinkan Claude Code bekerja");
    assert_eq!(guests(&window).requests.len(), 1);

    window.click("persetujuan");
    window.wait_for("Izinkan Claude Code bekerja di Editor kerja?");
    agent.asks(&window, 2, Ask::StopSession {});
    until("persetujuannya tertutup", || {
        wait(&mut window, 200);
        !window.seen().contains("Izinkan Claude Code bekerja")
    });
    assert!(session(&window).is_none());
}

#[gpui::test]
fn an_expired_request_leaves_the_list(cx: &mut TestAppContext) {
    let (mut window, _agent) = asked(cx);
    window.back.pass(APPROVAL_MS + 1_000);
    until("permintaannya hilang", || {
        wait(&mut window, 200);
        !window.has("persetujuan")
    });
    assert!(guests(&window).requests.is_empty());
}
