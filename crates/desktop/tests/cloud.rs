//! Koneksi provider, izin, pratinjau, dan pengiriman cloud dari sudut pengguna. Providernya palsu, dan jawabannya
//! simulasi. AC-06, AC-07, AC-12, AC-37.

mod common;

use std::{sync::Arc, sync::atomic::Ordering::SeqCst, time::Duration};

use common::{
    Backstage,
    lokal::penyedia::{Provider as Fake, Script},
    until,
    window::Window,
};
use cosmus_ai_gateway::NoModel;
use cosmus_app_core::{Board, Offered, rules::TaskStatus, whole_workspace};
use cosmus_desktop::Screen;
use cosmus_storage_sqlite::{Binding, Workspace};
use gpui::{
    KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, ScrollDelta,
    ScrollEvent, TestAppContext, point, px, size,
};

const KEY: &str = "kunci-uji-rahasia-123";
const ANSWER: &str = include_str!("../../ai_gateway/tests/fixture/anthropic.sse");
const COMPATIBLE: &str = include_str!("../../ai_gateway/tests/fixture/compatible.sse");
const BLINK: Duration = Duration::from_millis(799);

/// Halaman Pengaturan di ruang kerja baru, dengan satu provider palsu.
fn settings(script: Script, cx: &mut TestAppContext) -> (Window<'_>, Fake) {
    settings_of(|back| back, script, cx)
}

fn settings_of(
    change: impl FnOnce(Backstage) -> Backstage,
    script: Script,
    cx: &mut TestAppContext,
) -> (Window<'_>, Fake) {
    let fake = Fake::answering([script]);
    let mut window = Window::open(change(Backstage::with_provider(fake.base())), cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    (window, fake)
}

fn connect(window: &mut Window) {
    window.click("penyedia-anthropic");
    window.fill("id-model", "model-uji");
    window.fill("kunci-api", KEY);
    window.click("hubungkan");
    window.wait_for("Claude · model-uji");
}

/// Koneksi yang sudah diizinkan, dan satu tugas yang memilih model itu.
fn ready<'a>(instructions: &str, script: Script, cx: &'a mut TestAppContext) -> (Window<'a>, Fake) {
    let (mut window, fake) = settings(script, cx);
    connect(&mut window);
    window.click("izin-cloud");
    window.settle();
    write_task(&mut window, instructions);
    window.click("model-cloud-0");
    (window, fake)
}

fn write_task(window: &mut Window, instructions: &str) {
    window.click("menu-tugas");
    window.wait(Screen::Tasks);
    window.fill("nama-proyek", "Kampanye");
    window.click("buat-proyek");
    window.wait_for("Belum ada tugas");
    window.click("tugas-baru");
    window.fill("judul-tugas", "Brief");
    window.fill("instruksi", instructions);
    window.click("jenis-brief");
    window.click("agen-0");
    window.click("simpan-tugas");
    window.wait_for("Tugas terpilih: Brief");
}

fn preview(window: &mut Window) {
    window.click("tinjau-kirim");
    window.wait_for("Kirim ke Claude?");
}

fn board(window: &Window) -> Arc<Board> {
    window.back.app.opened().unwrap().unwrap().board
}

fn task_is(window: &mut Window, status: TaskStatus) {
    until(&format!("tugas menjadi {status:?}"), || {
        window.cx.run_until_parked();
        board(window).tasks[0].status == status
    });
    window.settle();
}

/// Memberi pekerjaan di latar kesempatan untuk berbuat salah.
fn nothing_was_sent(window: &mut Window, fake: &Fake) {
    window.settle();
    std::thread::sleep(Duration::from_millis(80));
    window.cx.run_until_parked();
    assert_eq!(fake.connections(), 0, "ada yang sampai ke provider");
    assert_eq!(board(window).tasks[0].status, TaskStatus::Ready);
}

fn wait(window: &mut Window, time: Duration) {
    window.cx.executor().advance_clock(time);
    window.cx.run_until_parked();
}

fn roll(window: &mut Window, by: f32) {
    let place = window.cx.debug_bounds("isi-kirim").expect("isi pratinjau").center();
    window.cx.simulate_event(ScrollEvent {
        position: place,
        delta: ScrollDelta::Pixels(point(px(0.), px(by))),
        ..ScrollEvent::default()
    });
    window.cx.run_until_parked();
}

fn storage(window: &Window) -> Workspace {
    let id = window.back.app.opened().unwrap().unwrap().id;
    let binding = Binding { workspace_id: id, issuer: window.back.esas.issuer(), tenant_id: "t-1".into() };
    Workspace::open(&window.back.data, &*window.back.vault, &binding).unwrap()
}

fn provider_keys(window: &Window) -> usize {
    let entries = window.back.vault.entries.lock().unwrap();
    entries.keys().filter(|name| name.starts_with("provider/")).count()
}

// Pengaturan

/// AC-07, AC-12.
#[gpui::test]
fn a_connection_is_made_in_settings_and_its_key_is_never_shown(cx: &mut TestAppContext) {
    let (mut window, fake) = settings(Script::json(200, "{}"), cx);
    window.wait_for("Belum ada model cloud");
    window.click("hubungkan");
    window.wait_for("Pilih provider yang menerbitkan kuncinya");
    window.click("penyedia-anthropic");
    window.fill("id-model", "model uji");
    window.fill("kunci-api", KEY);
    window.assert_hidden(KEY);
    window.click("hubungkan");
    window.wait_for("ID model");
    window.wait_for("tidak bisa dipakai");
    assert_eq!(provider_keys(&window), 0, "kunci dari koneksi yang ditolak tidak tertinggal");

    window.click("id-model");
    window.press("secondary-a");
    window.cx.simulate_input("model-uji");
    window.back.os.refuses.store(true, SeqCst);
    window.click("hubungkan");
    window.wait_for("Verifikasi dibatalkan atau gagal");
    assert_eq!(provider_keys(&window), 0, "klik saja tidak menghubungkan apa pun");
    window.back.os.refuses.store(false, SeqCst);
    // Kuncinya tetap terisi, baik sesudah ID model yang salah maupun sesudah verifikasi yang dibatalkan.
    window.click("hubungkan");
    window.wait_for("Claude · model-uji");
    window.wait_for("Menghubungkan model cloud");
    window.assert_hidden(KEY);
    assert_eq!((provider_keys(&window), fake.connections()), (1, 0), "menghubungkan belum mengirim apa pun");

    connect(&mut window);
    window.wait_for("sudah terhubung");
    assert_eq!(provider_keys(&window), 1);

    window.click("kunci-api");
    window.press("secondary-a");
    window.cx.simulate_input("pendek");
    window.click("hubungkan");
    window.wait_for("Kunci API harus 8 sampai 512 karakter");
}

#[gpui::test]
fn qwen_asks_for_a_region_and_gemini_warns_about_its_free_tier(cx: &mut TestAppContext) {
    let (mut window, _) = settings(Script::json(200, "{}"), cx);
    assert!(!window.has("region-ap-southeast-1"), "hanya Qwen yang memakai region");
    window.click("penyedia-gemini");
    window.wait_for("tingkat gratis");
    window.click("penyedia-qwen_cloud");
    window.assert_hidden("tingkat gratis");
    window.fill("id-model", "model-uji");
    window.fill("kunci-api", KEY);
    window.click("hubungkan");
    window.wait_for("Pilih region");
    window.click("region-ap-southeast-1");
    window.fill("kunci-api", KEY);
    window.click("hubungkan");
    window.wait_for("Qwen Cloud · model-uji");
    window.wait_for("Singapura");
    window.click("izin-cloud");
    window.settle();
    assert!(!window.has("periksa-0"), "Qwen tidak menyediakan pemeriksaan tanpa isi");
    window.wait_for("diuji saat pengiriman pertama");
}

/// AC-07, AC-37, T78: `OPENAI_API_BASE` dan `OPENAI_API_KEY`. Alamatnya tampil utuh di daftar dan di pratinjau.
#[gpui::test]
fn a_compatible_service_is_named_by_its_address(cx: &mut TestAppContext) {
    let (mut window, fake) = settings(Script::stream(&[COMPATIBLE]), cx);
    assert!(!window.has("alamat-dasar"), "provider lain tidak punya alamat dasar");
    assert!(!window.has("isi-dari-environment"), "tidak ada yang ditawarkan");
    window.click("penyedia-openai_compatible");
    window.wait_for("OPENAI_API_BASE");
    window.wait_for("OPENAI_API_KEY");
    window.wait_for("dikirim ke alamat ini");
    window.fill("id-model", "meta/llama-3.3");
    for (typed, said) in [
        ("http://ai.contoh.com/v1", "harus diawali https://"),
        ("https://localhost:11434/v1", "nama domain publik"),
        ("https://ai.contoh.com/v1?a=b", "Bentuk alamat dasar"),
        ("https://api.openai.com/v1", "milik OpenAI"),
    ] {
        window.click("alamat-dasar");
        window.press("secondary-a");
        window.cx.simulate_input(typed);
        window.fill("kunci-api", KEY);
        window.click("hubungkan");
        window.wait_for(said);
        assert_eq!(provider_keys(&window), 0, "{typed}");
    }
    window.click("alamat-dasar");
    window.press("secondary-a");
    window.cx.simulate_input("https://AI.contoh.com/v1/");
    window.fill("kunci-api", KEY);
    window.click("hubungkan");
    window.wait_for("ai.contoh.com · meta/llama-3.3");
    window.wait_for("https://ai.contoh.com/v1");
    window.assert_hidden(KEY);
    assert_eq!((provider_keys(&window), fake.connections()), (1, 0));

    window.click("izin-cloud");
    window.settle();
    write_task(&mut window, "Tulis brief Kopi Susu Pagi.");
    window.click("model-cloud-0");
    window.click("tinjau-kirim");
    window.wait_for("Kirim ke ai.contoh.com?");
    window.wait_for("https://ai.contoh.com/v1");
    window.wait_for("Kompatibel OpenAI");
    wait(&mut window, Duration::from_secs(1));
    window.click("kirim");
    task_is(&mut window, TaskStatus::Review);
    assert_eq!(fake.seen()[0].target, "/v1/chat/completions");
    window.click("menu-pemakaian");
    window.wait(Screen::Usage);
    window.wait_for("ai.contoh.com · meta/llama-3.3");
}

/// Variabel environment hanya mengisi kolom setelah tombolnya ditekan, dan menghubungkan tetap keputusan pengguna.
#[gpui::test]
fn variables_from_the_environment_only_fill_the_form(cx: &mut TestAppContext) {
    let offered = |base: &str| Offered { base: Some(base.to_owned()), key: KEY.into() };
    let with = |offered: Offered| {
        move |mut back: Backstage| {
            back.offered = Some(offered);
            back.restart();
            back
        }
    };
    let script = || Script::json(200, "{}");
    let (mut window, fake) = settings_of(with(offered("https://ai.contoh.com/v1")), script(), cx);
    window.assert_hidden("https://ai.contoh.com/v1");
    window.click("isi-dari-environment");
    window.wait_for("https://ai.contoh.com/v1");
    window.assert_hidden(KEY);
    assert_eq!((provider_keys(&window), fake.connections()), (0, 0), "belum terhubung");
    window.fill("id-model", "model-uji");
    window.click("hubungkan");
    window.wait_for("ai.contoh.com · model-uji");
    assert_eq!(provider_keys(&window), 1);
}

/// `OPENAI_API_BASE` yang menunjuk ke OpenAI memilih OpenAI, bukan layanan yang kompatibel.
#[gpui::test]
fn an_offered_address_that_is_known_picks_its_provider(cx: &mut TestAppContext) {
    let known = |mut back: Backstage| {
        back.offered = Some(Offered { base: Some("https://api.openai.com/v1".into()), key: KEY.into() });
        back.restart();
        back
    };
    let (mut window, _) = settings_of(known, Script::json(200, "{}"), cx);
    window.click("isi-dari-environment");
    assert!(!window.has("alamat-dasar"));
    window.fill("id-model", "model-uji");
    window.click("hubungkan");
    window.wait_for("OpenAI · model-uji");
}

/// Menyalakan membutuhkan bukti kehadiran, mematikan tidak.
#[gpui::test]
fn cloud_is_off_until_someone_proves_they_are_there(cx: &mut TestAppContext) {
    let (mut window, _) = settings(Script::json(200, "{}"), cx);
    let asked = |window: &Window| window.back.os.asked.lock().unwrap().clone();
    let before = asked(&window).len();
    window.back.os.refuses.store(true, SeqCst);
    window.click("izin-cloud");
    window.wait_for("Verifikasi dibatalkan atau gagal");
    assert!(!board(&window).is_cloud_allowed);
    window.back.os.refuses.store(false, SeqCst);
    window.click("izin-cloud");
    window.wait_for("Mengizinkan model cloud");
    assert!(board(&window).is_cloud_allowed);
    assert_eq!(asked(&window)[before..], [whole_workspace(), whole_workspace()]);
    window.click("izin-cloud");
    window.wait_for("Melarang model cloud");
    assert!(!board(&window).is_cloud_allowed);
    assert_eq!(asked(&window).len(), before + 2);
}

#[gpui::test]
fn without_os_verification_the_browser_allows_cloud(cx: &mut TestAppContext) {
    let (mut window, _) = settings(Script::json(200, "{}"), cx);
    window.back.os.can_confirm.store(false, SeqCst);
    window.click("izin-cloud");
    window.finish_login(|_| {});
    until("cloud diizinkan", || {
        window.cx.run_until_parked();
        window.screen() != Screen::Browser && board(&window).is_cloud_allowed
    });
}

/// AC-07: kunci dan model bisa dicoba tanpa mengirim isi.
#[gpui::test]
fn a_connection_can_be_checked_and_says_what_is_wrong(cx: &mut TestAppContext) {
    let (mut window, fake) = settings(Script::json(401, "{}"), cx);
    connect(&mut window);
    assert!(!window.has("periksa-0"), "selama cloud dilarang, provider tidak dihubungi");
    window.click("izin-cloud");
    window.click("periksa-0");
    window.wait_for("Provider menolak kunci API ini");
    fake.then(Script::json(200, "{\"id\":\"model-uji\"}"));
    window.click("periksa-0");
    window.wait_for("Kunci dan ID modelnya diterima");
    window.wait_for("Memeriksa model cloud");
    assert!(fake.seen().iter().all(|seen| seen.method == "GET" && seen.body.is_empty()));
}

#[gpui::test]
fn disconnecting_asks_once_more_and_removes_the_key(cx: &mut TestAppContext) {
    let (mut window, _) = settings(Script::json(200, "{}"), cx);
    connect(&mut window);
    window.click("putuskan-0");
    window.wait_for("Ya, putuskan");
    assert_eq!((board(&window).models.len(), provider_keys(&window)), (1, 1), "klik pertama hanya bertanya");
    window.click("putuskan-0");
    window.wait_for("Belum ada model cloud");
    assert_eq!(provider_keys(&window), 0);
}

/// AC-12. Peran yang tidak berhak tetap melihat ke mana isi ruang kerja ini bisa dikirim.
#[gpui::test]
fn only_owners_and_admins_change_connections(cx: &mut TestAppContext) {
    let (mut window, _) = settings(Script::json(200, "{}"), cx);
    connect(&mut window);
    let sql = "INSERT INTO workspace_members VALUES ('lain', 'i', 's', 'Budi', 'owner', 1, 0);
               UPDATE workspace_members SET role = 'operator' WHERE principal_id <> 'lain';";
    storage(&window).connection().execute_batch(sql).unwrap();
    window.click("menu-kantor");
    window.click("tutup");
    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.click("menu-pengaturan");
    window.wait_for("Claude · model-uji");
    window.wait_for("Hanya pemilik dan admin");
    for control in ["hubungkan", "kunci-api", "putuskan-0", "periksa-0"] {
        assert!(!window.has(control), "{control}");
    }
    window.click("izin-cloud");
    window.settle();
    assert!(!board(&window).is_cloud_allowed);
}

// Pengiriman

/// AC-06, AC-07, AC-37: dari pratinjau sampai ledger.
#[gpui::test]
fn a_reviewed_request_is_sent_once_and_counted_as_the_provider_reports(cx: &mut TestAppContext) {
    let (mut window, fake) = ready("Tulis brief Kopi Susu Pagi.", Script::stream(&[ANSWER]), cx);
    assert!(!window.has("jalankan"), "tujuan cloud tidak punya tombol yang langsung berjalan");
    preview(&mut window);
    for shown in
        ["Claude", "model-uji", "api.anthropic.com", "8.192", "Satu panggilan", "Tulis brief Kopi Susu Pagi."]
    {
        window.wait_for(shown);
    }
    let (focused, _) = window.focused().expect("ada yang difokus");
    assert_eq!(focused, "Batal");
    window.click("kirim");
    nothing_was_sent(&mut window, &fake);
    wait(&mut window, BLINK);
    window.click("kirim");
    nothing_was_sent(&mut window, &fake);
    wait(&mut window, Duration::from_millis(1));
    window.click("kirim");
    task_is(&mut window, TaskStatus::Review);
    window.wait_for("Brief: Kopi Susu Pagi");
    window.wait_for("420 masuk + 210 keluar");
    assert!(!window.has("kirim"), "pratinjaunya tertutup");
    assert_eq!(fake.seen().len(), 1);
    assert!(fake.seen()[0].text().contains("Tulis brief Kopi Susu Pagi."));

    window.click("menu-pemakaian");
    window.wait(Screen::Usage);
    window.click("rute-gguf");
    window.assert_hidden("420 masuk + 210 keluar");
    window.click("rute-cloud");
    window.wait_for("420 masuk + 210 keluar");
    window.wait_for("Claude · model-uji");
    window.wait_for("630");
}

/// Tombol **Kirim** hanya membuka verifikasi. Tanpa orangnya, isinya tidak keluar dan pratinjaunya tetap ada.
#[gpui::test]
fn sending_needs_the_person_and_not_only_a_click(cx: &mut TestAppContext) {
    let (mut window, fake) = ready("Tulis.", Script::stream(&[ANSWER]), cx);
    preview(&mut window);
    wait(&mut window, Duration::from_secs(1));
    window.back.os.refuses.store(true, SeqCst);
    window.click("kirim");
    window.wait_for("Verifikasi dibatalkan atau gagal");
    nothing_was_sent(&mut window, &fake);
    window.back.os.refuses.store(false, SeqCst);
    window.click("kirim");
    task_is(&mut window, TaskStatus::Review);
    assert_eq!(fake.seen().len(), 1);
}

/// Tanpa Touch ID atau sandi perangkat, buktinya login ulang di browser untuk pengiriman ini saja.
#[gpui::test]
fn without_os_verification_the_browser_confirms_what_is_sent(cx: &mut TestAppContext) {
    let (mut window, fake) = ready("Tulis.", Script::stream(&[ANSWER]), cx);
    window.back.os.can_confirm.store(false, SeqCst);
    preview(&mut window);
    wait(&mut window, Duration::from_secs(1));
    window.click("kirim");
    window.wait(Screen::Browser);
    nothing_was_sent(&mut window, &fake);
    window.finish_login(|_| {});
    task_is(&mut window, TaskStatus::Review);
    assert_eq!(fake.seen().len(), 1);
}

#[gpui::test]
fn without_os_verification_the_browser_confirms_a_connection(cx: &mut TestAppContext) {
    let (mut window, _) = settings(Script::json(200, "{}"), cx);
    window.back.os.can_confirm.store(false, SeqCst);
    window.click("penyedia-anthropic");
    window.fill("id-model", "model-uji");
    window.fill("kunci-api", KEY);
    window.click("hubungkan");
    window.wait(Screen::Browser);
    assert_eq!(provider_keys(&window), 0);
    window.finish_login(|_| {});
    until("model terhubung", || {
        window.cx.run_until_parked();
        window.screen() != Screen::Browser && provider_keys(&window) == 1
    });
}

/// AC-37: yang belum pernah terlihat tidak bisa disetujui, dan melompat ke akhir tidak dihitung.
#[gpui::test]
fn a_long_request_must_be_read_to_its_end(cx: &mut TestAppContext) {
    let long: Vec<_> = (1..=150).map(|line| format!("Baris nomor {line}")).collect();
    let (mut window, fake) = ready("Singkat", Script::stream(&[ANSWER]), cx);
    window.click("ubah-tugas");
    window.click("instruksi");
    window.cx.write_to_clipboard(gpui::ClipboardItem::new_string(long.join("\n")));
    window.press("secondary-a");
    window.press("secondary-v");
    window.click("simpan-tugas");
    window.settle();
    window.cx.simulate_resize(size(px(960.), px(640.)));
    preview(&mut window);
    window.wait_for("Baris nomor 150");
    wait(&mut window, Duration::from_secs(5));
    window.wait_for("Baca sampai akhir");
    window.click("kirim");
    nothing_was_sent(&mut window, &fake);

    roll(&mut window, -100_000.);
    wait(&mut window, Duration::from_secs(1));
    window.click("kirim");
    nothing_was_sent(&mut window, &fake);

    for step in 0.. {
        assert!(step < 60, "halaman berikutnya tidak pernah habis");
        if window.seen().contains("Semua isi sudah terlihat") {
            break;
        }
        window.click("lanjut-baca");
    }
    assert!(!window.has("jalankan"));
    window.click("kirim");
    task_is(&mut window, TaskStatus::Review);
    assert_eq!(fake.seen().len(), 1);
}

/// AC-34, AC-37: Enter yang sudah ditekan sebelum pratinjau muncul, atau yang ditahan, bukan persetujuan.
#[gpui::test]
fn a_held_key_does_not_approve(cx: &mut TestAppContext) {
    let (mut window, fake) = ready("Tulis.", Script::stream(&[ANSWER]), cx);
    preview(&mut window);
    wait(&mut window, Duration::from_secs(1));
    for _ in 0..4 {
        if window.focused().is_some_and(|(name, _)| name == "Kirim ke Claude") {
            break;
        }
        window.press("tab");
    }
    assert_eq!(window.focused().expect("fokus").0, "Kirim ke Claude");
    for key in ["enter", "space"] {
        let keystroke = Keystroke { key: key.into(), ..Keystroke::default() };
        for is_held in [false, true, true] {
            let keystroke = keystroke.clone();
            window.cx.simulate_event(KeyDownEvent { keystroke, is_held, prefer_character_input: false });
        }
        window.cx.simulate_event(KeyUpEvent { keystroke });
        nothing_was_sent(&mut window, &fake);
    }
    window.press("enter");
    task_is(&mut window, TaskStatus::Review);
}

/// AC-34: klik yang membawa jendela ke depan ditujukan ke jendelanya, bukan ke tombol di bawahnya.
#[gpui::test]
fn the_click_that_activates_the_window_does_not_approve(cx: &mut TestAppContext) {
    let (mut window, fake) = ready("Tulis.", Script::stream(&[ANSWER]), cx);
    preview(&mut window);
    wait(&mut window, Duration::from_secs(1));
    let position = window.cx.debug_bounds("kirim").expect("tombol kirim").center();
    let (button, click_count) = (MouseButton::Left, 1);
    let modifiers = Modifiers::default();
    window.cx.simulate_event(MouseDownEvent { position, button, click_count, modifiers, first_mouse: true });
    window.cx.simulate_event(MouseUpEvent { position, button, click_count, modifiers });
    nothing_was_sent(&mut window, &fake);
    window.click("kirim");
    task_is(&mut window, TaskStatus::Review);
}

/// AC-37.
#[gpui::test]
fn closing_the_preview_sends_nothing(cx: &mut TestAppContext) {
    let (mut window, fake) = ready("Tulis.", Script::stream(&[ANSWER]), cx);
    let closed = |window: &mut Window| {
        window.wait_for("Tugas terpilih: Brief");
        assert!(!window.has("kirim"));
    };
    preview(&mut window);
    window.click("batal-kirim");
    closed(&mut window);
    preview(&mut window);
    window.press("escape");
    closed(&mut window);
    preview(&mut window);
    window.click("menu-kantor");
    window.click("menu-tugas");
    closed(&mut window);
    preview(&mut window);
    window.click("kunci");
    window.wait(Screen::Locked);
    window.assert_hidden("Tulis.");
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
    window.click("menu-tugas");
    closed(&mut window);
    nothing_was_sent(&mut window, &fake);
}

/// AC-37: yang dikirim adalah yang dilihat. Bila isinya berubah di antaranya, pengguna harus melihatnya lagi.
#[gpui::test]
fn content_that_changed_after_the_preview_is_refused(cx: &mut TestAppContext) {
    let (mut window, fake) = ready("Tulis.", Script::stream(&[ANSWER]), cx);
    preview(&mut window);
    wait(&mut window, Duration::from_secs(1));
    storage(&window).connection().execute_batch("UPDATE agents SET display_name = 'Lain'").unwrap();
    window.click("kirim");
    window.wait_for("Isinya berubah sejak Anda melihatnya");
    nothing_was_sent(&mut window, &fake);
    preview(&mut window);
    window.wait_for("Anda Lain, anggota tim COSMUS");
}

/// AC-34: jawaban model bisa memuat karakter tak terlihat, dan jawaban itu ikut dikirim saat revisi.
#[gpui::test]
fn hidden_characters_are_spelled_out_before_they_are_sent(cx: &mut TestAppContext) {
    let forged = ANSWER.replace("Kopi Susu", "Ko\\u202epi Susu");
    let (mut window, _) = ready("Tulis.", Script::stream(&[&forged]), cx);
    preview(&mut window);
    wait(&mut window, Duration::from_secs(1));
    window.click("kirim");
    task_is(&mut window, TaskStatus::Review);
    window.fill("catatan", "Lebih singkat.");
    window.click("minta-revisi");
    task_is(&mut window, TaskStatus::RevisionRequested);
    window.wait_for("ikut dikirim ke model");
    preview(&mut window);
    window.wait_for("Ko[U+202E]pi Susu");
    window.wait_for("Ada karakter yang tidak terlihat");
    window.wait_for("Catatan peninjau: Lebih singkat.");
}

/// AC-07: selama cloud dilarang tidak ada pratinjau, dan pilihannya menjelaskan sebabnya.
#[gpui::test]
fn a_forbidden_cloud_explains_itself_on_the_task(cx: &mut TestAppContext) {
    let without_local = |mut back: Backstage| {
        back.gateway = Arc::new(NoModel);
        back.restart();
        back
    };
    let (mut window, fake) = settings_of(without_local, Script::stream(&[ANSWER]), cx);
    connect(&mut window);
    write_task(&mut window, "Tulis.");
    window.wait_for("Pilih model");
    assert!(!window.has("tinjau-kirim"), "cloud tidak dipilihkan");
    window.click("model-cloud-0");
    window.wait_for("belum mengizinkan model cloud");
    window.click("tinjau-kirim");
    window.settle();
    assert!(!window.has("kirim"));
    window.click("menu-pengaturan");
    window.click("izin-cloud");
    window.settle();
    window.click("menu-tugas");
    preview(&mut window);
    nothing_was_sent(&mut window, &fake);
}

/// AC-07: kegagalan provider punya kalimat, dan jeda yang dimintanya ikut disebut.
#[gpui::test]
fn a_refusal_by_the_provider_is_explained(cx: &mut TestAppContext) {
    let limited = Script::json(429, "{}").header("retry-after", "90");
    let (mut window, fake) = ready("Tulis.", limited, cx);
    preview(&mut window);
    wait(&mut window, Duration::from_secs(1));
    window.click("kirim");
    window.wait_for("Provider meminta jeda. Coba lagi sesudah");
    window.wait_for("Tidak diketahui");
    task_is(&mut window, TaskStatus::Ready);
    assert_eq!(fake.seen().len(), 1, "tidak ada pengulangan otomatis");
}

/// Kunci yang sudah diketik tidak menunggu orang berikutnya di belakang layar kunci.
#[gpui::test]
fn locking_forgets_a_key_that_was_typed(cx: &mut TestAppContext) {
    let (mut window, _) = settings(Script::json(200, "{}"), cx);
    window.click("penyedia-anthropic");
    window.fill("id-model", "model-uji");
    window.fill("kunci-api", KEY);
    window.click("kunci");
    window.wait(Screen::Locked);
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
    window.click("menu-pengaturan");
    window.click("hubungkan");
    window.wait_for("Kunci API harus 8 sampai 512 karakter");
    assert_eq!(provider_keys(&window), 0);
}
