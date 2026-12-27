//! Bot Telegram dari sudut pemiliknya: token, pairing, laporan, dan apa yang tetap diputuskan di komputer. AC-20,
//! AC-32, AC-34, AC-35, AC-36.

mod common;

use std::{sync::atomic::Ordering::SeqCst, time::Duration};

use common::{
    Backstage, PUT_AWAY,
    layar::{control, editor},
    telegram::{BOT_NAME, FakeTelegram, Fault, OWNER, TOKEN},
    until,
    window::Window,
};
use cosmus_app_core::{
    BlockReason, Confirmation, ConnectionState, Definition, Delivery, ReportPolicy, RuleAction, SourceKey,
    SourcePolicy, StepDraft, Telegram, automation::ActionKey, managing_team, new_id,
};
use cosmus_approval::{Action, ControlKind};
use cosmus_desktop::Screen;
use cosmus_platform_bridge::Outcome;
use cosmus_presence::{Act, Proof, Purpose};
use cosmus_storage_sqlite::{Binding, Workspace};
use gpui::{TestAppContext, px, size};
use serde_json::json;

const SECTION: &str = "Bot Telegram milik Anda";

fn state(window: &Window) -> Telegram {
    window.back.app.opened().unwrap().unwrap().board.telegram.clone()
}

fn storage(window: &Window) -> Workspace {
    let id = window.back.app.opened().unwrap().unwrap().id;
    let binding = Binding { workspace_id: id, issuer: window.back.esas.issuer(), tenant_id: "t-1".into() };
    Workspace::open(&window.back.data, &*window.back.vault, &binding).unwrap()
}

fn tokens(window: &Window) -> usize {
    window.back.vault.entries.lock().unwrap().keys().filter(|name| name.starts_with("telegram/")).count()
}

fn proof(act: impl Into<Act>) -> Confirmation {
    Confirmation::Os(Proof::for_test(act, Duration::ZERO))
}

/// Pengaturan ruang kerja baru, tanpa bot.
fn settings(cx: &mut TestAppContext) -> (Window<'_>, FakeTelegram) {
    let telegram = FakeTelegram::start();
    let mut window = Window::open(Backstage::with_telegram(telegram.base()), cx);
    window.sign_in(|_| {});
    window.create("Studio");
    window.back.app.create_project("Kampanye", &new_id()).unwrap();
    window.click("menu-pengaturan");
    window.wait_for(SECTION);
    (window, telegram)
}

fn connected(cx: &mut TestAppContext) -> (Window<'_>, FakeTelegram) {
    let (mut window, telegram) = settings(cx);
    window.fill("token-bot", TOKEN);
    window.click("hubungkan-bot");
    window.wait_for(BOT_NAME);
    (window, telegram)
}

/// Pemilik mengirim kodenya dari Telegram, dan COSMUS menampilkan siapa dia.
fn introduce(window: &mut Window, telegram: &FakeTelegram) {
    window.click("pasangkan-chat");
    until("kodenya ada", || state(window).pairing.is_some());
    let code = state(window).pairing.unwrap().code;
    telegram.say(OWNER, &format!("/start {code}"), window.back.app.now_ms());
    window.wait_for("Orang 5550001");
}

fn paired(cx: &mut TestAppContext) -> (Window<'_>, FakeTelegram) {
    let (mut window, telegram) = connected(cx);
    introduce(&mut window, &telegram);
    window.click("terima-chat");
    window.wait_for("Kirim pesan uji");
    until("pesan pertamanya sampai", || telegram.texts(OWNER).len() == 1);
    (window, telegram)
}

/// AC-36: tokennya hanya pergi ke vault, dan tidak pernah tampil.
#[gpui::test]
fn the_token_goes_to_the_vault_and_is_never_shown(cx: &mut TestAppContext) {
    let (mut window, telegram) = settings(cx);
    window.wait_for("tidak terenkripsi ujung ke ujung");
    window.fill("token-bot", "bukan token");
    window.click("hubungkan-bot");
    window.wait_for("Token bot tidak dikenal");
    assert!(telegram.book().paths.is_empty() && tokens(&window) == 0);

    // Token yang sudah ditempel tidak menunggu di isian setelah halamannya ditinggalkan.
    window.fill("token-bot", TOKEN);
    window.click("menu-kantor");
    window.click("menu-pengaturan");
    window.click("hubungkan-bot");
    window.wait_for("Token bot tidak dikenal");
    assert!(telegram.book().paths.is_empty());

    window.fill("token-bot", TOKEN);
    window.assert_hidden(TOKEN);
    window.click("hubungkan-bot");
    window.wait_for("Belum ada chat yang dipasangkan");
    window.wait_for(&format!("@{BOT_NAME}"));
    window.assert_hidden(TOKEN);
    window.assert_hidden("AAFcontoh");
    assert_eq!((tokens(&window), state(&window).bot.unwrap().state), (1, ConnectionState::Pairing));
    window.click("menu-kantor");
    window.click("menu-pengaturan");
    window.assert_hidden("AAFcontoh");
}

/// AC-20 dan AC-34: kodenya saja tidak cukup. Pemiliknya membuktikan kehadiran, lalu melihat siapa yang mengirimnya.
#[gpui::test]
fn a_chat_is_paired_only_after_its_sender_is_shown(cx: &mut TestAppContext) {
    let (mut window, telegram) = connected(cx);
    window.back.os.refuses.store(true, SeqCst);
    window.click("pasangkan-chat");
    window.wait_for("Verifikasi dibatalkan atau gagal");
    assert_eq!(state(&window).pairing, None);
    window.back.os.refuses.store(false, SeqCst);

    introduce(&mut window, &telegram);
    let bot = state(&window).bot.unwrap();
    let asked = window.back.os.asked.lock().unwrap().last().cloned();
    assert_eq!(asked, Some(Act::on(Purpose::PairTelegram, &bot.id)));
    window.wait_for("ID 5550001");
    assert!(bot.chat.is_none() && telegram.texts(OWNER).is_empty());

    window.click("tolak-chat");
    window.wait_for("Belum ada chat yang dipasangkan");
    assert_eq!((state(&window).pairing, state(&window).bot.unwrap().chat), (None, None));

    introduce(&mut window, &telegram);
    window.click("terima-chat");
    window.wait_for("Kirim pesan uji");
    until("pesannya sampai", || !telegram.texts(OWNER).is_empty());
    assert_eq!(state(&window).bot.unwrap().chat.unwrap().user_id, OWNER);
}

/// Kode pairing tampil bersama batas waktunya, dan hilang dari layar begitu lewat.
#[gpui::test]
fn the_pairing_code_leaves_the_screen_when_it_ends(cx: &mut TestAppContext) {
    let (mut window, telegram) = connected(cx);
    window.click("pasangkan-chat");
    until("kodenya ada", || state(&window).pairing.is_some());
    let code = state(&window).pairing.unwrap().code;
    window.wait_for(&code);
    for _ in 0..5 {
        telegram.say(6_660_002, "/start SALAH222", window.back.app.now_ms());
    }
    window.wait_for("Kode ini dimatikan setelah lima kali salah");
    window.assert_hidden(&code);
    window.click("batal-pasang");

    window.click("pasangkan-chat");
    until("kode baru", || state(&window).pairing.is_some_and(|pairing| pairing.attempts_left == 5));
    let pairing = state(&window).pairing.unwrap();
    window.wait_for(&pairing.code);
    window.wait_for("Berlaku sampai");
    window.click("buka-telegram");
    assert_eq!(window.cx.opened_url(), Some(pairing.link));

    window.click("kunci");
    window.wait(Screen::Locked);
    for text in [pairing.code.as_str(), BOT_NAME] {
        window.assert_hidden(text);
    }
    window.click("buka-kunci");
    window.wait(Screen::Workspace);
    window.click("menu-pengaturan");
    window.wait_for(&pairing.code);
    window.back.pass(3 * 60_000);
    until("kodenya lewat", || state(&window).pairing.is_none());
    window.wait_for("Pasangkan chat");
    window.assert_hidden(&pairing.code);
}

/// Tanpa verifikasi OS, buktinya datang dari login ulang di browser.
#[gpui::test]
fn without_os_verification_the_browser_gives_the_proof(cx: &mut TestAppContext) {
    let (mut window, telegram) = connected(cx);
    window.back.os.can_confirm.store(false, SeqCst);
    window.click("pasangkan-chat");
    window.finish_login(|_| {});
    window.wait(Screen::Settings);
    until("kodenya ada", || state(&window).pairing.is_some());
    let code = state(&window).pairing.unwrap().code;
    telegram.say(OWNER, &format!("/start {code}"), window.back.app.now_ms());
    window.wait_for("Orang 5550001");
    window.click("terima-chat");
    window.wait_for("Kirim pesan uji");

    window.click("jawab-dari-chat");
    window.finish_login(|_| {});
    window.wait(Screen::Settings);
    window.wait_for("Chat ini boleh menjawab run baca-saja");
    assert!(state(&window).bot.unwrap().chat.unwrap().can_approve);
}

/// AC-20: tidak ada yang dikirim tanpa diminta sampai pemiliknya menyalakannya, dan izin menjawab punya bukti sendiri.
#[gpui::test]
fn every_permission_starts_off_and_has_its_own_switch(cx: &mut TestAppContext) {
    let (mut window, telegram) = paired(cx);
    let policy = |window: &Window| state(window).bot.unwrap().policy;
    assert_eq!(policy(&window), ReportPolicy::default());
    assert!(!window.has("jam-ringkasan-8"), "tanpa laporan otomatis tidak ada jamnya");
    window.click("laporan-otomatis");
    window.click("jam-ringkasan-20");
    window.click("judul-laporan");
    window.settle();
    let wanted = ReportPolicy { automatic: true, titles: true, daily_hour: Some(20) };
    assert_eq!(policy(&window), wanted);

    let chat = state(&window).bot.unwrap().chat.unwrap();
    window.back.os.refuses.store(true, SeqCst);
    window.click("jawab-dari-chat");
    window.wait_for("Verifikasi dibatalkan atau gagal");
    assert!(!state(&window).bot.unwrap().chat.unwrap().can_approve);
    window.back.os.refuses.store(false, SeqCst);
    window.click("jawab-dari-chat");
    window.wait_for("Chat ini boleh menjawab run baca-saja");
    let asked = window.back.os.asked.lock().unwrap().last().cloned();
    assert_eq!(asked, Some(Act::on(Purpose::PairTelegram, &chat.id)));
    let proofs = window.back.os.asked.lock().unwrap().len();
    window.click("jawab-dari-chat");
    window.settle();
    assert!(!state(&window).bot.unwrap().chat.unwrap().can_approve);
    assert_eq!(window.back.os.asked.lock().unwrap().len(), proofs, "mencabut izin tidak butuh bukti");

    window.click("uji-bot");
    until("pesan ujinya sampai", || telegram.texts(OWNER).len() == 2);
}

/// Keputusan pengguna 27 Desember 2026. Izinnya mati dari awal, punya buktinya sendiri, dan dicabut tanpa bukti.
#[gpui::test]
fn managing_the_team_from_the_chat_has_its_own_proof(cx: &mut TestAppContext) {
    let (mut window, telegram) = paired(cx);
    let chat = |window: &Window| state(window).bot.unwrap().chat.unwrap();
    let id = chat(&window).id;
    window.wait_for("Siapa pun yang memegang akun Telegram ini");
    assert!(!chat(&window).manages_team);
    window.back.os.refuses.store(true, SeqCst);
    window.click("kelola-tim");
    window.wait_for("Verifikasi dibatalkan atau gagal");
    assert!(!chat(&window).manages_team);
    window.back.os.refuses.store(false, SeqCst);
    window.click("kelola-tim");
    window.wait_for("Chat ini sekarang boleh mengelola tim");
    assert!(chat(&window).manages_team && !chat(&window).can_approve);
    assert_eq!(window.back.os.asked.lock().unwrap().last(), Some(&managing_team(&id)));
    until("chat-nya diberi tahu", || {
        telegram.texts(OWNER).iter().any(|text| text.contains("boleh mengelola tim"))
    });
    window.wait_for("Izin mengelola tim");

    let proofs = window.back.os.asked.lock().unwrap().len();
    window.click("kelola-tim");
    window.settle();
    assert!(!chat(&window).manages_team);
    assert_eq!(window.back.os.asked.lock().unwrap().len(), proofs, "mencabut izin tidak butuh bukti");
}

/// Hasil yang tidak pasti ditampilkan apa adanya, dan hanya orang yang mengirimnya lagi.
#[gpui::test]
fn a_message_that_may_have_arrived_is_sent_again_by_a_person(cx: &mut TestAppContext) {
    let (mut window, telegram) = paired(cx);
    telegram.fault("sendMessage", Fault::Cut);
    window.click("uji-bot");
    window.wait_for("Belum pasti sampai");
    let sent = telegram.texts(OWNER).len();
    window.back.pass(60_000);
    std::thread::sleep(Duration::from_millis(1_200));
    assert_eq!(telegram.texts(OWNER).len(), sent, "tidak diulang sendiri");
    window.click("kirim-ulang-0");
    until("dikirim lagi", || state(&window).messages[0].status == Delivery::Sent);
    window.assert_hidden("Belum pasti sampai");
    assert_eq!(telegram.texts(OWNER).len(), sent + 1);
}

/// AC-20: konflik menghentikan botnya, dan pemiliknya diberi tahu di Kantor maupun di Pengaturan.
#[gpui::test]
fn a_conflict_stops_the_bot_and_is_told_on_the_desktop(cx: &mut TestAppContext) {
    let (mut window, telegram) = paired(cx);
    let conflict =
        || Fault::Status(409, json!({ "ok": false, "error_code": 409, "description": "Conflict" }));
    telegram.fault("getUpdates", conflict());
    telegram.fault("getUpdates", conflict());
    telegram.say(OWNER, "/help", window.back.app.now_ms());
    until("konflik pertama", || telegram.texts(OWNER).len() == 2);
    until("bot berhenti", || {
        window.back.pass(20_000);
        std::thread::sleep(Duration::from_millis(300));
        state(&window).bot.unwrap().blocked == Some(BlockReason::Conflict)
    });
    window.wait_for("bot ini juga dibaca dari tempat lain");
    window.wait_for("@BotFather");
    window.click("menu-kantor");
    window.wait_for("Bot Telegram berhenti");
    window.click("ke-telegram");
    window.wait(Screen::Settings);
    window.click("nyalakan-bot");
    until("bot menyala lagi", || state(&window).bot.unwrap().state == ConnectionState::Active);
    window.assert_hidden("juga dibaca dari tempat lain");

    // Token yang ditolak hanya bisa diganti.
    let refused = json!({ "ok": false, "error_code": 401, "description": "Unauthorized" });
    telegram.fault("getUpdates", Fault::Status(401, refused));
    telegram.say(OWNER, "/help", window.back.app.now_ms());
    until("tokennya ditolak", || state(&window).bot.unwrap().blocked == Some(BlockReason::Token));
    window.wait_for("Ganti token");
    assert!(window.has("token-bot") && !window.has("nyalakan-bot"));
}

/// Melepas chat dan memutus bot masing-masing ditanyakan sekali lagi. Tokennya ikut dihapus.
#[gpui::test]
fn letting_go_takes_two_clicks(cx: &mut TestAppContext) {
    let (mut window, _telegram) = paired(cx);
    window.click("lepas-chat");
    window.settle();
    assert!(state(&window).bot.unwrap().chat.is_some());
    window.wait_for("Ya, lepaskan");
    // Pertanyaan yang ditinggalkan tidak menunggu di sana.
    window.click("menu-kantor");
    window.click("menu-pengaturan");
    window.click("lepas-chat");
    window.wait_for("Ya, lepaskan");
    assert!(state(&window).bot.unwrap().chat.is_some());
    window.click("lepas-chat");
    window.wait_for("Belum ada chat yang dipasangkan");
    window.click("putuskan-bot");
    window.wait_for("Ya, putuskan");
    assert_eq!(tokens(&window), 1);
    window.click("putuskan-bot");
    window.wait_for("Hubungkan bot");
    assert_eq!((state(&window).bot, tokens(&window)), (None, 0));
}

/// AC-32: hanya pemilik dan admin yang mengatur, dan chat orang yang bukan lagi keduanya disebut tidak dilayani.
#[gpui::test]
fn only_an_owner_or_admin_changes_the_bot(cx: &mut TestAppContext) {
    let (mut window, _telegram) = paired(cx);
    let sql = "INSERT INTO workspace_members VALUES ('lain', 'i', 's', 'Budi', 'owner', 1, 0); \
               UPDATE workspace_members SET role = 'operator' WHERE principal_id <> 'lain'; \
               UPDATE telegram_connections SET state = 'blocked', blocked_code = 'conflict'";
    storage(&window).connection().execute_batch(sql).unwrap();
    window.click("menu-kantor");
    window.leave();
    window.click("buka-0");
    window.wait(Screen::Workspace);
    window.click("menu-pengaturan");
    window.wait_for("juga dibaca dari tempat lain");
    window.wait_for("Hanya pemilik dan admin ruang kerja yang bisa mengatur bot");
    window.wait_for("tidak dilayani");
    for id in [
        "token-bot",
        "hubungkan-bot",
        "nyalakan-bot",
        "pasangkan-chat",
        "laporan-otomatis",
        "uji-bot",
        "putuskan-bot",
    ] {
        assert!(!window.has(id), "{id}");
    }
}

/// AC-19 dan AC-20: aturan Inbox hanya bisa mengabari lewat Telegram selama laporan otomatis menyala.
#[gpui::test]
fn a_rule_can_report_only_while_reports_are_allowed(cx: &mut TestAppContext) {
    let (mut window, _telegram) = paired(cx);
    let policy = SourcePolicy::of(SourceKey::Cosmus);
    window.back.app.configure_source(SourceKey::Cosmus, true, &policy).unwrap();
    window.click("menu-inbox");
    window.click("bagian-aturan");
    window.click("aturan-baru");
    window.fill("judul-aturan", "Kabari hasil");
    window.click("akibat-kabar");
    window.wait_for("Nyalakan dulu laporan otomatis");
    window.click("simpan-aturan");
    window.settle();
    assert!(window.back.app.opened().unwrap().unwrap().board.inbox.rules.is_empty());

    let id = state(&window).bot.unwrap().id;
    let allowed = ReportPolicy { automatic: true, ..ReportPolicy::default() };
    window.back.app.set_report_policy(&id, &allowed).unwrap();
    window.wait_for("tanpa judul dan isinya");
    window.click("simpan-aturan");
    window.wait_for("kabari lewat Telegram");
    let rules = window.back.app.opened().unwrap().unwrap().board.inbox.rules.clone();
    assert_eq!(rules[0].action, RuleAction::Report);
}

/// Kode workflow untuk `/run` ada di halamannya, dan yang meminta isian disebut hanya bisa dari komputer.
#[gpui::test]
fn a_workflow_page_shows_its_chat_command(cx: &mut TestAppContext) {
    let (mut window, _telegram) = paired(cx);
    let (app, runtime) = (window.back.app.clone(), window.back.runtime.handle().clone());
    app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
    let target = runtime.block_on(app.register_app(&editor().id)).unwrap();
    let act = proof(Act::on(Purpose::GrantTarget, &target));
    runtime.block_on(app.enable_target(&target, 1, ActionKey::PLANNABLE, act)).unwrap();
    let project = app.opened().unwrap().unwrap().board.projects[0].id.clone();
    let make = |title: &str, value: &str, ask: Option<&str>| {
        let action =
            Action::SetText { control: control(ControlKind::TextField, "Judul"), value: value.into() };
        let steps = vec![StepDraft { ask: ask.map(Into::into), ..StepDraft::new(target.clone(), action) }];
        let id = app.create_workflow(&project, title, &new_id()).unwrap();
        let version = app.save_workflow(&id, 1, &Definition::new(steps)).unwrap();
        app.activate_workflow(&id, 2, &version).unwrap();
    };
    make("Isi laporan", "tetap", None);
    make("Tanya judul", "", Some("Judul?"));
    window.click("menu-tugas");
    window.click("ke-workflow");
    window.wait(Screen::Workflows);
    let index = |title: &str| {
        let board = app.opened().unwrap().unwrap().board;
        board.workflows.iter().position(|workflow| workflow.title == title).unwrap()
    };
    window.click(format!("workflow-{}", index("Isi laporan")).leak());
    window.wait_for("/run isi-laporan");
    window.click(format!("workflow-{}", index("Tanya judul")).leak());
    window.wait_for("hanya bisa diajukan dari komputer");
    window.assert_hidden("/run tanya-judul");
}

/// Jendela yang ditutup menutup aplikasinya, kecuali pemiliknya meminta tetap menyala. Kunci otomatis tetap berlaku.
#[gpui::test]
fn closing_the_window_ends_the_app_unless_it_was_told_to_stay(cx: &mut TestAppContext) {
    let (mut window, _telegram) = settings(cx);
    let before = PUT_AWAY.load(SeqCst);
    assert!(window.cx.simulate_close());
    assert_eq!(PUT_AWAY.load(SeqCst), before);
    window.click("tetap-menyala");
    window.settle();
    assert!(window.back.app.device_settings().unwrap().keep_running);
    window.wait_for("Tutup COSMUS");
    assert!(!window.cx.simulate_close());
    assert_eq!(PUT_AWAY.load(SeqCst), before + 1);
    window.back.pass(16 * 60_000);
    window.wait(Screen::Locked);
}

#[gpui::test]
fn the_section_fits_the_smallest_window(cx: &mut TestAppContext) {
    let (mut window, _telegram) = paired(cx);
    window.cx.simulate_resize(size(px(720.), px(560.)));
    for id in ["laporan-otomatis", "jawab-dari-chat", "uji-bot", "lepas-chat", "putuskan-bot"] {
        window.settle();
        let bounds = window.cx.debug_bounds(id).unwrap();
        assert!(bounds.left() >= px(0.) && bounds.right() <= px(720.), "{id}: {bounds:?}");
    }
}

/// Keluhan 27 Desember 2026. Perintah dari chat menunggu satu izin di Kantor, lalu berlanjut sampai laporannya datang.
#[gpui::test]
fn one_press_in_the_office_carries_out_what_the_chat_asked(cx: &mut TestAppContext) {
    let (mut window, telegram) = paired(cx);
    window.click("kelola-tim");
    window.wait_for("Chat ini sekarang boleh mengelola tim");
    {
        let mut screen = window.back.screen.screen();
        screen.talks = vec!["Tim Gudang".into()];
        screen.end = Some(Outcome::Read("## Tim Gudang\nBudi: kopi 40 kg".into()));
    }
    let agents = window.back.app.opened().unwrap().unwrap().office.agents.clone();
    let agent = agents.iter().find(|agent| agent.is_active).unwrap().name.clone();
    let order = format!("/task {agent} laporkan isi semua grup WhatsApp");
    telegram.say(OWNER, &order, window.back.app.now_ms());
    let heard = |part: &str| telegram.texts(OWNER).iter().any(|text| text.contains(part));
    until("perintahnya disimpan", || heard("tekan Izinkan di kartu Menunggu izin Anda"));

    window.click("menu-kantor");
    window.wait_for("Menunggu izin Anda");
    // Yang disebut adalah pelaksana yang dipilih perencananya, bukan selalu agen yang diperintah.
    window.wait_for("perlu membaca WhatsApp");
    // Belum terbuka di komputer ini.
    window.click("beri-izin-0");
    window.wait_for("WhatsApp tidak ditemukan. Buka dulu aplikasinya");
    assert!(window.back.app.opened().unwrap().unwrap().board.targets.is_empty());
    window.back.screen.screen().editor_name = "\u{200E}WhatsApp".into();
    window.click("beri-izin-0");
    // Identitas dan akibatnya tampil di kartu yang sama, dan belum ada yang diizinkan.
    window.wait_for("siapa pun yang memegang Telegram Anda bisa meminta isi aplikasi ini");
    window.wait_for(&editor().id);
    assert_eq!(window.screen(), Screen::Workspace);
    window.click("atur-izin-0");
    window.wait_for("Belum diizinkan");
    window.click("menu-kantor");
    assert!(!window.back.app.opened().unwrap().unwrap().board.targets[0].is_enabled);
    assert!(window.back.screen.effects().is_empty(), "belum ada yang dibaca");
    window.click("izinkan-langsung-0");
    window.wait_for("Permintaan membaca dari Telegram Anda langsung dikerjakan");
    until("laporannya sampai", || heard("Hasil “laporkan isi semua grup WhatsApp”"));
    assert!(!heard("Setujui rencana"), "{:#?}", telegram.texts(OWNER));
    assert_eq!(window.back.screen.effects().len(), 1);
    let target = window.back.app.opened().unwrap().unwrap().board.targets[0].clone();
    let is_reading = |key: &ActionKey| ActionKey::ON_REQUEST.contains(key);
    assert!(target.reads_on_request && target.allowed.iter().all(is_reading), "{:?}", target.allowed);
    window.click("menu-kantor");
    window.settle();
    window.assert_hidden("Menunggu izin Anda");
}
