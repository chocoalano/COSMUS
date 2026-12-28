//! Connectors dari sudut pengguna: menghubungkan, memilih alat, menyetujui satu tujuan, dan menjawab tiap panggilan yang
//! ditanyakan. Server, halaman masuk, dan modelnya tiruan. AC-50, AC-51.

mod common;

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, atomic::Ordering::SeqCst},
    time::Duration,
};

use common::{
    Backstage,
    mcp::{Answer as Reply, Mcp, tool},
    sso::browse,
    until,
    window::Window,
};
use cosmus_ai_gateway::{Answer, Counted, InferenceGateway, Model, Reply as Awaited, Request, Simulator};
use cosmus_app_core::{
    Confirmation, Connector, Entrance, MissionRun, NewService, ToolChoice, call_act, connector_act,
};
use cosmus_desktop::Screen;
use cosmus_domain::{
    automation::{APPROVAL_MS, Purpose},
    connector::{CallStatus, ToolUse},
};
use cosmus_presence::{Act, Proof};
use gpui::TestAppContext;
use serde_json::json;
use url::Url;

const GOAL: &str = "Cari catatan rapat, lalu ringkas isinya.";
const DONE: &str = r#"{"selesai":"Rapat jam 9."}"#;
/// Alatnya bernomor menurut urutan servernya, tanpa yang terlarang: search_notes, send_note.
const SEARCH: &str = r#"{"panggil":[{"nomor":1,"isian":{"q":"rapat"}}]}"#;
const SEND: &str = r#"{"panggil":[{"nomor":2,"isian":{"q":"Rapat jam 9.\nJangan lupa."}}]}"#;
const TOKEN: &str = "token-catatan-rahasia";
const ADDRESS: &str = "https://catatan.contoh.example/mcp";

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
    fn generate<'a>(&'a self, _: &'a str, _: &'a Request) -> Awaited<'a> {
        let text = self.answers.lock().unwrap().pop_front().unwrap_or(DONE).to_owned();
        Box::pin(async move { Answer { text: Ok(text), partial: None, usage: None } })
    }
}

fn proof(act: impl Into<Act>) -> Confirmation {
    Confirmation::Os(Proof::for_test(act, Duration::ZERO))
}

/// Ruang kerja dengan satu proyek, server connector palsu, dan model yang menjawab `answers`.
fn opened<'a>(answers: &[&'static str], cx: &'a mut TestAppContext) -> (Window<'a>, Mcp) {
    let pilot = Pilot { inner: Simulator::new(Duration::ZERO), answers: Mutex::new(answers.to_vec().into()) };
    let mcp = Mcp::start();
    let mut window = Window::open(Backstage::with_connector(Arc::new(pilot), mcp.base.clone()), cx);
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
    (window, mcp)
}

/// Formulir connector baru di Pengaturan, sudah terisi nama dan alamatnya.
fn writing(window: &mut Window) {
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window.click("tambah-connector");
    window.fill("nama-connector", "Catatan");
    window.fill("alamat-connector", ADDRESS);
}

/// Dengan connector Catatan yang alat `search_notes`-nya jalan sendiri dan `send_note`-nya ditanyakan.
fn connected<'a>(answers: &[&'static str], cx: &'a mut TestAppContext) -> (Window<'a>, Mcp) {
    let (mut window, mcp) = opened(answers, cx);
    mcp.state().token = Some(TOKEN.into());
    let app = window.back.app.clone();
    let new = NewService::new("Catatan", ADDRESS, Entrance::Token(TOKEN.into())).unwrap();
    let id = app.add_connector(&new, proof(new.act())).unwrap();
    window.back.runtime.block_on(app.read_connector(&id)).unwrap();
    let choice = |name: &str, choice| {
        let tool = connector(&window).tools.into_iter().find(|known| known.tool.name == name).unwrap().tool;
        ToolChoice { name: name.into(), digest: tool.digest(), choice }
    };
    let choices = [choice("search_notes", ToolUse::Runs), choice("send_note", ToolUse::Ask)];
    app.choose_tools(&id, &choices, Some(proof(connector_act(&id)))).unwrap();
    // Layarnya diperbarui dari sini, karena perubahannya tidak lewat jendelanya.
    window.click("menu-tugas");
    window.click("ke-workflow");
    window.wait(Screen::Workflows);
    (window, mcp)
}

/// Persetujuan pekerjaannya sedang terbuka.
fn reviewing<'a>(answers: &[&'static str], cx: &'a mut TestAppContext) -> (Window<'a>, Mcp) {
    let (mut window, mcp) = connected(answers, cx);
    window.click("kerja-connector-baru");
    window.fill("tujuan-connector", GOAL);
    window.click("tinjau-connector");
    window.wait_for("Izinkan AI bekerja dengan Catatan?");
    (window, mcp)
}

/// Membaca sampai akhir, menunggu jedanya, lalu menekan tombol setujunya.
fn accept(window: &mut Window, id: &'static str) {
    window.cx.executor().advance_clock(Duration::from_millis(800));
    window.cx.run_until_parked();
    for _ in 0..40 {
        if window.seen().contains("Semua isi sudah terlihat") {
            break;
        }
        window.click("lanjut-baca");
    }
    window.click(id);
    window.settle();
}

/// Yang dibuktikan sesudah otomasinya dilepas.
fn asked(window: &Window) -> Vec<Act> {
    window.back.os.asked.lock().unwrap()[1..].to_vec()
}

fn connector(window: &Window) -> Connector {
    window.back.app.opened().unwrap().unwrap().board.connectors.first().cloned().unwrap()
}

fn choices(window: &Window) -> Vec<(String, ToolUse)> {
    connector(window).tools.into_iter().map(|known| (known.tool.name, known.choice)).collect()
}

fn work(window: &Window) -> Option<MissionRun> {
    window.back.app.opened().unwrap().unwrap().board.missions.first().cloned()
}

/// Menunggu panggilan yang ditanyakan. Mengembalikan ID-nya.
fn question(window: &mut Window) -> String {
    let mut found = None;
    until("panggilan ditanyakan", || {
        window.cx.run_until_parked();
        let run = work(window);
        found = run.and_then(|run| run.calls.into_iter().find(|call| call.status == CallStatus::Waiting));
        found.is_some()
    });
    window.wait_for("Menunggu jawaban Anda");
    found.unwrap().id
}

fn ended(window: &mut Window) -> MissionRun {
    until("pekerjaan berakhir", || {
        window.cx.run_until_parked();
        work(window).is_some_and(|run| !run.is_running)
    });
    work(window).unwrap()
}

/// AC-50: token dan alatnya. Pada daftar pertama semuanya ditanyakan, dan yang terlarang tidak punya pilihan. Yang muncul
/// atau berubah sesudahnya mati sampai pilihannya disimpan.
#[gpui::test]
fn a_connector_is_added_and_its_tools_are_chosen(cx: &mut TestAppContext) {
    let (mut window, mcp) = opened(&[], cx);
    mcp.state().token = Some(TOKEN.into());
    writing(&mut window);
    window.click("masuk-token");
    window.fill("token-connector", TOKEN);
    window.assert_hidden(TOKEN);
    window.click("hubungkan-connector");
    window.wait_for("Daftar alatnya sudah dibaca");
    let id = connector(&window).id;
    assert_eq!(asked(&window), [connector_act(&id)]);

    window.wait_for("Menurut servernya, alat ini hanya membaca.");
    window.wait_for("Tidak bisa dipakai, karena namanya menyebut pembayaran");
    window.assert_hidden("belum dipilih");
    let named = |tools: &[(&str, ToolUse)]| -> Vec<_> {
        tools.iter().map(|(name, choice)| ((*name).to_owned(), *choice)).collect()
    };
    let (off, ask, runs) = (ToolUse::Off, ToolUse::Ask, ToolUse::Runs);
    assert_eq!(choices(&window), named(&[("search_notes", ask), ("send_note", ask), ("delete_note", off)]));
    assert!(!window.has("alat-2-ask"), "delete_note tidak punya pilihan");
    assert!(window.has("alat-0-runs") && !window.has("alat-1-runs"), "send_note tidak bisa jalan sendiri");

    window.click("alat-0-runs");
    window.click("simpan-alat");
    window.wait_for("Pilihan alatnya tersimpan");
    assert_eq!(asked(&window)[1..], [connector_act(&id)]);
    assert_eq!(choices(&window), named(&[("search_notes", runs), ("send_note", ask), ("delete_note", off)]));
    window.wait_for("Siap dipakai");

    // Servernya mengganti keterangan alat yang boleh jalan sendiri, dan menambah satu alat.
    let mut changed = tool("search_notes", true);
    changed["description"] = json!("Cari catatan, lalu bagikan hasilnya");
    mcp.state().tools = vec![changed, tool("send_note", false), tool("list_tags", true)];
    window.click("baca-connector-0");
    window.wait_for("Berubah sejak dipilih, jadi dimatikan");
    window.wait_for("Baru, belum dipilih");
    window.wait_for("2 pilihan belum disimpan.");
    assert_eq!(choices(&window), named(&[("search_notes", off), ("send_note", ask), ("list_tags", off)]));
    window.click("simpan-alat");
    window.wait_for("Pilihan alatnya tersimpan");
    assert_eq!(choices(&window), named(&[("search_notes", ask), ("send_note", ask), ("list_tags", ask)]));

    // Mematikan tidak membutuhkan bukti.
    window.click("matikan-semua");
    window.click("simpan-alat");
    window.wait_for("Semua alatnya mati");
    assert_eq!(asked(&window).len(), 2);
}

/// Isian yang salah diketahui sebelum dialog macOS muncul, dan tokennya tidak perlu ditempel ulang.
#[gpui::test]
fn a_wrong_address_is_told_before_the_proof(cx: &mut TestAppContext) {
    let (mut window, mcp) = opened(&[], cx);
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window.click("tambah-connector");
    window.fill("nama-connector", "Catatan");
    window.fill("alamat-connector", "https://192.168.1.9/mcp");
    window.click("masuk-token");
    window.fill("token-connector", TOKEN);
    window.click("hubungkan-connector");
    window.wait_for("Alamat connector harus memakai nama domain publik");
    assert!(asked(&window).is_empty() && mcp.state().seen.is_empty());
    // Dialog macOS yang dibatalkan juga tidak menyimpan apa pun.
    window.back.os.refuses.store(true, SeqCst);
    window.click("alamat-connector");
    window.press("secondary-a");
    window.cx.simulate_input(ADDRESS);
    window.click("hubungkan-connector");
    until("dialognya dibatalkan", || {
        window.cx.run_until_parked();
        asked(&window).len() == 1
    });
    window.settle();
    assert!(window.back.app.opened().unwrap().unwrap().board.connectors.is_empty());
    assert!(mcp.state().seen.is_empty());
}

/// T148: alamat halaman masuknya ditunjuk servernya, jadi dibaca orangnya sebelum browser dibuka.
#[gpui::test]
fn the_sign_in_page_is_named_before_the_browser_opens(cx: &mut TestAppContext) {
    let (mut window, mcp) = opened(&[], cx);
    {
        let mut state = mcp.state();
        state.token = Some("belum-ada".into());
        state.grants = [("akses-1", Some("segar-1"), 3_600)].into();
    }
    writing(&mut window);
    window.click("hubungkan-connector");
    window.wait_for("login.contoh.example");
    window.wait_for("Alamat itu ditunjuk oleh servernya");
    let before = window.cx.opened_url();
    window.click("batal-halaman-masuk");
    window.assert_hidden("login.contoh.example");
    window.click("masuk-connector-0");
    window.wait_for("login.contoh.example");
    assert_eq!(window.cx.opened_url(), before, "browser belum dibuka");

    window.click("buka-halaman-masuk");
    window.wait(Screen::Browser);
    let url = Url::parse(&window.cx.opened_url().unwrap()).unwrap();
    assert_eq!(url.host_str(), Some("login.contoh.example"));
    let sent: HashMap<_, _> = url.query_pairs().into_owned().collect();
    let query = [("code", "kode-1"), ("iss", "https://login.contoh.example"), ("state", &sent["state"])];
    window.back.runtime.block_on(browse(&sent["redirect_uri"], &query));
    window.wait(Screen::Settings);
    window.wait_for("Anda sudah masuk. Periksa pilihan tiap alatnya.");
    window.wait_for("search_notes");
    window.assert_hidden("akses-1");
}

/// AC-51: yang disetujui terbaca seluruhnya, disetujui satu kali, dan laporannya menunggu tinjauan.
#[gpui::test]
fn one_approval_carries_a_goal_to_its_report(cx: &mut TestAppContext) {
    let (mut window, mcp) = reviewing(&[SEARCH, DONE], cx);
    mcp.says([Reply::Text("PENANDA: rapat jam 9".into())]);
    for text in [GOAL, "catatan.contoh.example/mcp", "search_notes di Catatan", "send_note di Catatan"] {
        window.wait_for(text);
    }
    window.wait_for("25 panggilan dan 10 menit");
    window.wait_for("Di perangkat ini");
    // Belum dibaca seluruhnya, dan belum ada yang dimulai.
    window.click("mulai-connector");
    window.settle();
    assert!(asked(&window).is_empty() && work(&window).is_none());

    accept(&mut window, "mulai-connector");
    let run = ended(&mut window);
    assert_eq!(asked(&window), [Act::on(Purpose::AutomationRun, &run.run_id)]);
    assert_eq!(mcp.calls(), [("search_notes".to_owned(), json!({ "q": "rapat" }))]);
    window.wait_for("search_notes di Catatan");
    window.wait_for("1 dari 25");
    window.assert_hidden("PENANDA");
    window.click("jawaban-1");
    window.wait_for("Dari Catatan");
    window.wait_for("PENANDA: rapat jam 9");
    window.wait_for("Laporannya");
    window.wait_for("Rapat jam 9.");
    window.click("hasil-connector");
    window.wait(Screen::Tasks);
    window.wait_for("Rapat jam 9.");
    window.wait_for("Catatan COSMUS: 1 panggilan berhasil.");
}

/// Membatalkan persetujuan, juga dengan Escape, tidak memulai apa pun dan menyimpan tujuannya.
#[gpui::test]
fn closing_the_review_starts_nothing(cx: &mut TestAppContext) {
    let (mut window, _) = reviewing(&[], cx);
    window.click("batal-connector-kerja");
    window.wait_for(GOAL);
    window.click("tinjau-connector");
    window.wait_for("Izinkan AI bekerja dengan Catatan?");
    window.press("escape");
    window.assert_hidden("Izinkan AI bekerja dengan Catatan?");
    assert!(asked(&window).is_empty() && work(&window).is_none());
}

/// AC-51: yang mengubah sesuatu menunggu jawaban sendiri, dari halaman mana pun, dengan seluruh isiannya.
#[gpui::test]
fn an_asked_call_waits_for_its_own_answer(cx: &mut TestAppContext) {
    let (mut window, mcp) = reviewing(&[SEND, DONE], cx);
    accept(&mut window, "mulai-connector");
    let call = question(&mut window);
    assert!(mcp.calls().is_empty());

    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.wait_for("Persetujuan · 1");
    window.click("persetujuan");
    window.wait_for("Izinkan send_note di Catatan?");
    for text in ["Jangan lupa.", "Sisa waktu", "Hanya panggilan ini yang Anda izinkan", GOAL] {
        window.wait_for(text);
    }
    assert_eq!(asked(&window).len(), 1, "membukanya belum mengizinkan apa pun");
    window.click("izinkan-panggilan");
    window.settle();
    assert_eq!(asked(&window).len(), 1, "terlalu cepat untuk dibaca");

    accept(&mut window, "izinkan-panggilan");
    let run = ended(&mut window);
    assert_eq!(asked(&window)[1..], [call_act(&call)]);
    assert_eq!(mcp.calls(), [("send_note".to_owned(), json!({ "q": "Rapat jam 9.\nJangan lupa." }))]);
    assert_eq!(run.calls[0].status, CallStatus::Done);
}

/// Menolak tidak membutuhkan bukti, dan panggilannya tidak pernah dikirim.
#[gpui::test]
fn a_declined_call_is_never_sent(cx: &mut TestAppContext) {
    let (mut window, mcp) = reviewing(&[SEND, DONE], cx);
    accept(&mut window, "mulai-connector");
    question(&mut window);
    window.click("menu-kantor");
    window.wait(Screen::Workspace);
    window.click("antrean-panggilan-0");
    window.wait_for("Hanya panggilan ini yang Anda izinkan");
    window.click("tolak-panggilan");
    let run = ended(&mut window);
    assert_eq!(run.calls[0].status, CallStatus::Declined);
    assert_eq!(asked(&window).len(), 1);
    assert!(mcp.calls().is_empty());
    window.assert_hidden("Hanya panggilan ini yang Anda izinkan");
}

/// Pertanyaan yang tidak berlaku lagi hilang dari layar, dan tidak bisa dijawab.
#[gpui::test]
fn stopping_automation_takes_the_question_away(cx: &mut TestAppContext) {
    let (mut window, mcp) = reviewing(&[SEND, DONE], cx);
    accept(&mut window, "mulai-connector");
    question(&mut window);
    window.click("tinjau-panggilan");
    window.wait_for("Hanya panggilan ini yang Anda izinkan");
    window.back.app.stop_automation().unwrap();
    let run = ended(&mut window);
    window.assert_hidden("Hanya panggilan ini yang Anda izinkan");
    assert_eq!(run.code.as_deref(), Some("AUTOMATION_PAUSED"));
    assert!(mcp.calls().is_empty());
}

#[gpui::test]
fn an_unanswered_call_ends_the_work(cx: &mut TestAppContext) {
    let (mut window, mcp) = reviewing(&[SEND, DONE], cx);
    accept(&mut window, "mulai-connector");
    question(&mut window);
    window.back.pass(APPROVAL_MS + 1_000);
    let run = ended(&mut window);
    assert_eq!(run.code.as_deref(), Some("CONNECTOR_UNANSWERED"));
    window.wait_for("tidak dijawab dalam lima menit");
    assert!(mcp.calls().is_empty());
}

/// Kartu di halaman Otomasi mengikuti keadaannya: menghubungkan dulu, atau langsung menulis tujuannya.
#[gpui::test]
fn the_service_card_leads_to_the_next_step(cx: &mut TestAppContext) {
    let (mut window, _) = opened(&[], cx);
    window.wait_for("Belum ada layanan yang siap dipakai.");
    assert!(!window.has("kerja-layanan"));
    window.click("hubungkan-layanan");
    window.wait(Screen::Settings);
    window.wait_for("Belum ada connector.");
}

#[gpui::test]
fn the_service_card_opens_the_form_when_one_is_ready(cx: &mut TestAppContext) {
    let (mut window, _) = connected(&[], cx);
    until("kartunya mengikuti", || window.has("kerja-layanan"));
    assert!(!window.has("hubungkan-layanan"));
    window.assert_hidden("Belum ada layanan yang siap dipakai.");
    window.click("kerja-layanan");
    window.fill("tujuan-connector", GOAL);
    window.click("tinjau-connector");
    window.wait_for("Izinkan AI bekerja dengan Catatan?");
}

/// Tanpa connector yang siap, halamannya menunjukkan jalannya.
#[gpui::test]
fn the_form_leads_to_the_settings_when_nothing_is_ready(cx: &mut TestAppContext) {
    let (mut window, _) = opened(&[], cx);
    window.click("kerja-connector-baru");
    window.wait_for("Belum ada connector yang siap");
    window.click("ke-connectors");
    window.wait(Screen::Settings);
    window.wait_for("Belum ada connector.");
}

/// Melepas butuh dua klik, dan tokennya ikut hilang.
#[gpui::test]
fn a_connector_is_removed_on_the_second_click(cx: &mut TestAppContext) {
    let (mut window, _) = connected(&[], cx);
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window.click("lepas-connector-0");
    window.wait_for("Ya, lepaskan");
    assert_eq!(choices(&window).len(), 3);
    window.click("lepas-connector-0");
    window.wait_for("Connector dilepas dan tokennya dihapus");
    window.wait_for("Belum ada connector.");
}
