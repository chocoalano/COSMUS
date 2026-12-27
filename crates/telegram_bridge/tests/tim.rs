//! Bahasa untuk chat yang mengelola tim: teks bebas hanya menjadi isi, nilai yang disetujui tidak pernah terpotong, dan
//! hasil yang panjang sampai utuh. T113, T114, T115.

use cosmus_domain::work::TaskStatus;
use cosmus_telegram_bridge::{
    Command, Misread, Report, TEXT_CHARS, Team, Why,
    team::{
        self, Act, AgentLine, Check, Choices, CloudQuestion, ConsentFacts, CrewFacts, DraftFacts, FlowEvent,
        Missing, OfficeEvent, ReplyEvent, TaskEvent, TaskFacts, TaskRow,
    },
};
use proptest::prelude::*;

fn facts() -> TaskFacts {
    TaskFacts {
        reference: "1a2b3c4d".into(),
        title: Some("Rangkum penjualan".into()),
        sign: Some("Mira · Analis".into()),
        asked_by: None,
        crew: None,
    }
}

fn crew() -> CrewFacts {
    CrewFacts {
        planner: "Raka".into(),
        worker: "Mira".into(),
        checker: "Sari".into(),
        told: None,
        reads: false,
        is_reply: false,
    }
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

#[test]
fn free_text_is_only_the_content_of_a_task_or_a_note() {
    let parse = |text: &str| Command::parse(text, "cosmus_bot");
    for (text, task) in [
        ("/task Mira rangkum chat WhatsApp\nhari ini", "Mira rangkum chat WhatsApp\nhari ini"),
        ("/task@cosmus_bot Mira: rangkum", "Mira: rangkum"),
        ("@Mira rangkum “laporan”", "@Mira rangkum “laporan”"),
        ("/task Mira /approvals", "Mira /approvals"),
    ] {
        assert_eq!(parse(text), Ok(Command::Task(task.into())), "{text}");
    }
    assert_eq!(
        parse("/revise 1A2B3C4D tambahkan angka tiap toko, jangan dipotong"),
        Ok(Command::Revise {
            task: Some("1a2b3c4d".into()),
            note: "tambahkan angka tiap toko, jangan dipotong".into()
        })
    );
    // Tanpa kode, yang dimaksud ditentukan dari percakapannya. Kode yang salah ketik tidak menjadi catatan.
    assert_eq!(
        parse("/revise perbaiki lagi"),
        Ok(Command::Revise { task: None, note: "perbaiki lagi".into() })
    );
    for words in ["Mira rangkum laporan", "Tolong bilang kalo nanti magrib kita pulang"] {
        assert_eq!(parse(words), Ok(Command::Say(words.into())));
    }
    for (text, misread) in [
        ("/task", Misread::TaskUsage),
        ("/task   ", Misread::TaskUsage),
        ("/revise 1a2b3c4d", Misread::ReviseUsage),
        ("/revise", Misread::ReviseUsage),
        ("/revise 1a2b3c perbaiki", Misread::ReviseUsage),
        ("/result", Misread::CodeUsage),
        ("/accept semua", Misread::CodeUsage),
        ("/work 1a2b3c4d awan", Misread::CodeUsage),
        ("/task@bot_lain Mira rangkum", Misread::Unknown),
        ("/taskMira rangkum", Misread::Unknown),
    ] {
        assert_eq!(parse(text), Err(misread), "{text}");
    }
    assert_eq!(parse("/work 1a2b3c4d cloud"), Ok(Command::Work { task: "1a2b3c4d".into(), is_cloud: true }));
    assert_eq!(parse("/work 1a2b3c4d"), Ok(Command::Work { task: "1a2b3c4d".into(), is_cloud: false }));
    assert_eq!(parse("/agents"), Ok(Command::Agents));
}

fn question() -> CloudQuestion {
    CloudQuestion {
        run_id: "r".into(),
        task_id: "t".into(),
        task_version: 3,
        profile_id: "m".into(),
        profile_version: 1,
        digest: "d".into(),
        host: "api.contoh.test".into(),
        model: "model-uji".into(),
        results: 1,
        excerpts: 0,
        readings: 12,
        characters: 34_000,
        input_ceiling: 41_000,
        cost: Some(36_800),
        output_tokens: 8_192,
        is_check: false,
    }
}

#[test]
fn what_is_stored_holds_no_title_and_reads_back_exactly() {
    let id = || "0198f3a0-0000-7000-8000-00001a2b3c4d".to_owned();
    let all = [
        Team::Welcome,
        Team::Help,
        Team::Agents,
        Team::Tasks,
        Team::Task { task_id: id(), event: TaskEvent::Failed, code: Some("MODEL_TIMEOUT".into()) },
        Team::Result { run_id: id(), part: 2 },
        Team::Held { run_id: id() },
        Team::Cloud(question()),
        Team::Consent { approval_id: "ap".into(), run_id: id() },
        Team::AtDesk { run_id: id() },
        Team::Flow { run_id: id(), event: FlowEvent::Step, code: Some("2".into()) },
        Team::Office { event: OfficeEvent::ScheduleHeld, subject_id: Some(id()), code: Some("late".into()) },
        Team::Reply { run_id: id(), event: ReplyEvent::Unsent, code: Some("field_occupied".into()) },
    ];
    for about in all {
        let has_buttons = matches!(about, Team::Consent { .. });
        let report = Report::Team { about };
        assert_eq!(Report::read(&report.to_json()), Some(report.clone()));
        assert!(!report.text().is_empty() && !report.is_automatic());
        assert_eq!(report.approval().is_some(), has_buttons);
    }
    for why in Why::ALL {
        assert!(Report::Refused { why: *why }.text().chars().count() > 20);
    }
}

#[test]
fn a_question_shows_every_value_or_is_not_asked_here() {
    let ask = |value: String| ConsentFacts {
        reference: "1a2b3c4d".into(),
        title: "Kirim kabar".into(),
        step: Some((2, 3)),
        lines: vec![format!("Mengetik di kolom “Pesan” di WhatsApp:\n“{value}”")],
        risk: "bisa mengirim ke luar perangkat",
        report: Some((Some("Mira".into()), "Rangkum per grup".into())),
        can_be_direct: false,
    };
    let text = team::consent(&ask("Stok aman, kirim besok".into())).unwrap();
    for part in
        ["langkah 2 dari 3", "Kirim kabar", "Stok aman, kirim besok", "Mira", "Rangkum per grup", "5 menit"]
    {
        assert!(text.contains(part), "{part} tidak ada di {text}");
    }
    assert_eq!(team::consent(&ask("a".repeat(TEXT_CHARS))), None);
    // Emoji dihitung dua oleh Telegram.
    assert_eq!(team::consent(&ask("😀".repeat(TEXT_CHARS / 2))), None);
    assert!(team::at_desk("1a2b3c4d").contains("di komputer"));
}

#[test]
fn a_held_result_names_neither_its_title_nor_its_content() {
    for is_stuck in [false, true] {
        let text = team::held(&facts(), is_stuck);
        assert!(text.starts_with("Mira · Analis\n") && text.contains("1a2b3c4d"));
        assert!(!text.contains("Rangkum penjualan"));
        assert_eq!(text.contains("belum bisa diselesaikan"), is_stuck, "{text}");
    }
    let hidden = TaskFacts { title: None, ..facts() };
    let started = team::task(&hidden, TaskEvent::Started, None);
    assert!(started.contains("tugas 1a2b3c4d"), "{started}");
}

#[test]
fn a_result_ends_with_what_the_person_can_do() {
    let long = "Baris laporan yang cukup panjang.\n".repeat(300);
    let count = team::parts(&long).len();
    assert!(count > 2);
    let choices = Choices { orders: 2, ..Choices::default() };
    let page = |part| team::result(&facts(), &long, part, Some(&choices));
    assert!(!page(1).unwrap().contains("balas pesan ini"));
    let last = page(count).unwrap();
    assert!(
        last.contains("balas pesan ini dengan catatan Anda") && last.contains("2 tugas untuk agen lain"),
        "{last}"
    );
    assert_eq!((page(0), page(count + 1)), (None, None));
    assert!((1..=count).all(|part| units(&page(part).unwrap()) <= TEXT_CHARS));
    let old = team::result(&facts(), "Selesai", 1, None).unwrap();
    assert!(old.contains("Selesai") && !old.contains("alas pesan ini"), "{old}");
}

/// Permintaan 27 Desember 2026: planner, pelaksana, QA, lalu hasil. Siapa pun yang disebut melapor ke planner dulu.
#[test]
fn the_planner_shares_out_the_work_and_the_checker_is_heard() {
    let with = |crew: CrewFacts| TaskFacts { crew: Some(crew), ..facts() };
    let given = |crew| team::task(&with(crew), TaskEvent::Given, None);
    let plan = given(crew());
    assert!(plan.starts_with("Raka · Planner\nMenerima “Rangkum penjualan” (1a2b3c4d)."), "{plan}");
    let at = |part: &str| plan.find(part).unwrap_or_else(|| panic!("{part} tidak ada di {plan}"));
    assert!(
        at("Mira mengerjakannya") < at("Sari memeriksa hasilnya") && at("Sari") < at("Anda yang memutuskan")
    );
    assert!(!plan.contains("membaca aplikasinya"), "{plan}");
    let told = given(CrewFacts { told: Some("Nara".into()), reads: true, is_reply: true, ..crew() });
    for part in ["Nara meneruskannya kepada saya", "COSMUS membaca aplikasinya", "Mira menulis balasannya"] {
        assert!(told.contains(part), "{part} tidak ada di {told}");
    }
    assert!(team::task(&with(crew()), TaskEvent::Returned, None).starts_with("Sari · QA\n"));

    let said = |by: Option<&str>, is_good, notes: &str| {
        let check = Some(Check { by: by.map(Into::into), is_good, notes: notes.into() });
        team::result(&with(crew()), "Selesai", 1, Some(&Choices { check, ..Choices::default() })).unwrap()
    };
    assert!(said(Some("Sari"), true, "").contains("Sudah diperiksa Sari: layak."));
    let noted = said(Some("Sari"), false, &"salah hitung ".repeat(200));
    assert!(
        noted.contains("Catatan Sari yang belum diperbaiki:\nsalah hitung") && units(&noted) < 700,
        "{noted}"
    );
    let unchecked = said(None, false, "");
    assert!(unchecked.contains("Belum diperiksa QA") && !unchecked.contains("layak"), "{unchecked}");

    let asked = team::cloud(&with(crew()), &CloudQuestion { is_check: true, ..question() });
    assert!(
        asked.starts_with("Sari · QA\nMinta izin mengirim hasil “") && asked.contains("tanpa pemeriksaan")
    );
}

/// T118 dan T119. Tandanya selalu ikut, dan tombolnya tidak pernah menjadi jalan buntu.
#[test]
fn a_result_without_material_says_what_comes_next() {
    let missing = |is_allowed| Some(Missing { app: "WhatsApp".into(), is_allowed });
    let show = |choices: &Choices| team::result(&facts(), "Belum bisa.", 1, Some(choices)).unwrap();
    let ready = Choices {
        orders: 0,
        can_go_on: true,
        missing: missing(true),
        is_stuck: false,
        check: None,
        draft: None,
    };
    let text = show(&ready);
    for part in ["Bahan belum ada", "WhatsApp belum dibaca", "menanyakan izin membacanya", "tugas lanjutan"] {
        assert!(text.contains(part), "{part} tidak ada di {text}");
    }
    assert_eq!(ready.acts(), [Act::ReadAndGoOn, Act::AcceptResult, Act::AcceptAndGoOn]);
    let stuck = Choices { missing: missing(false), ..ready };
    let text = show(&stuck);
    assert!(text.contains("Izinkan WhatsApp dulu") && !text.contains("Setujui dan kerjakan"), "{text}");
    assert_eq!(stuck.acts(), [Act::AcceptResult]);
    let whole = Choices { can_go_on: true, ..Choices::default() };
    assert!(!show(&whole).contains("Bahan belum ada"));
    let unread = team::task(&facts(), TaskEvent::Unread, Some("locked"));
    assert!(
        unread.contains("karena COSMUS di komputer terkunci") && unread.contains("tidak perlu dikirim ulang"),
        "{unread}"
    );
    // Yang tidak bisa berlanjut sendiri mengatakan cara mencobanya lagi.
    let failed = team::task(&facts(), TaskEvent::Unread, Some("failed"));
    assert!(failed.contains("mencobanya lagi sendiri") && failed.contains("/work 1a2b3c4d"), "{failed}");
}

/// Yang tidak bisa diselesaikan tidak disebut hasil, dan tidak ada yang bisa disetujui darinya.
fn reply_draft(is_allowed: bool) -> DraftFacts {
    DraftFacts {
        name: "Tim Gudang".into(),
        app: "WhatsApp".into(),
        text: "Baik, stoknya saya cek sore ini.".into(),
        is_allowed,
    }
}

/// T126. Penerima, aplikasi, dan seluruh isinya tampil, bersama arti tombolnya.
#[test]
fn a_reply_is_shown_whole_with_what_its_button_does() {
    let shown = team::draft(&facts(), &reply_draft(true), None);
    for part in [
        "Balasan untuk Tim Gudang di WhatsApp (tugas 1a2b3c4d):\n\nBaik, stoknya saya cek sore ini.\n\n—",
        "Kirim mengirim persis tulisan di atas ke Tim Gudang atas nama Anda",
        "balas pesan ini",
    ] {
        assert!(shown.contains(part), "{part}\n{shown}");
    }
    let choices = |is_allowed| Choices { draft: Some(reply_draft(is_allowed)), ..Choices::default() };
    assert_eq!(choices(true).acts(), [Act::SendReply, Act::DropReply]);

    // Tanpa izin aplikasinya tidak ada tombol yang buntu, dan langkahnya disebut.
    let blocked = team::draft(&facts(), &reply_draft(false), None);
    assert!(blocked.contains("belum diizinkan mengirim lewat WhatsApp"), "{blocked}");
    assert!(blocked.contains("Menunggu izin Anda") && !blocked.contains("Kirim mengirim"), "{blocked}");
    assert_eq!(choices(false).acts(), []);
}

#[test]
fn the_end_of_a_reply_says_what_to_do_next() {
    let say = |event, code| team::reply(&facts(), ("Tim Gudang", "WhatsApp"), event, code);
    assert!(
        say(ReplyEvent::Sent, None)
            .contains("Balasan terkirim ke Tim Gudang di WhatsApp. Tugas 1a2b3c4d selesai.")
    );
    let unsure = say(ReplyEvent::Unsure, None);
    for part in ["mungkin sudah terkirim", "tidak mengirimnya lagi sendiri", "/accept 1a2b3c4d"] {
        assert!(unsure.contains(part), "{part}\n{unsure}");
    }
    let mut reasons = Vec::new();
    for code in [
        "element_missing",
        "element_ambiguous",
        "target_moved",
        "field_unproven",
        "field_occupied",
        "text_altered",
        "not_sent",
        "approval_expired",
    ] {
        let said = say(ReplyEvent::Unsent, Some(code));
        assert!(said.contains("Balasan ke Tim Gudang tidak terkirim. ") && !said.contains(code), "{said}");
        reasons.push(said);
    }
    reasons.dedup();
    assert_eq!(reasons.len(), 8, "tiap sebab punya penjelasannya sendiri");
}

#[test]
fn an_agent_that_is_stuck_asks_for_help_instead_of_approval() {
    let missing = |is_allowed| Some(Missing { app: "WhatsApp".into(), is_allowed });
    let stuck =
        Choices { orders: 0, can_go_on: true, missing: None, is_stuck: true, check: None, draft: None };
    let said = |choices: &Choices| {
        team::result(&facts(), "BELUM BISA: angka bulan ini tidak ada.", 1, Some(choices)).unwrap()
    };
    let text = said(&stuck);
    for part in
        ["Belum bisa mengerjakan “Rangkum penjualan”", "angka bulan ini", "Balas pesan ini", "1a2b3c4d"]
    {
        assert!(text.contains(part), "{part} tidak ada di {text}");
    }
    assert!(!text.contains("Hasil “") && !text.contains("Setujui"), "{text}");
    assert_eq!(stuck.acts(), []);
    let readable = Choices { missing: missing(true), ..stuck.clone() };
    assert_eq!(readable.acts(), [Act::ReadAndGoOn]);
    assert!(said(&readable).contains("WhatsApp belum dibaca"));
    assert_eq!(Choices { missing: missing(false), ..stuck }.acts(), []);
}

#[test]
fn what_happens_in_the_office_is_said_in_plain_words() {
    let long = "a".repeat(2_000);
    let say = team::office;
    let joined = say(OfficeEvent::AgentJoined, Some("Rani · Analis"), None);
    assert!(joined.starts_with("Rani · Analis\nBergabung"), "{joined}");
    let late = say(OfficeEvent::ScheduleHeld, Some("Laporan pagi"), Some("late"));
    assert!(late.contains("Jadwal “Laporan pagi” tidak berjalan. COSMUS tertutup"), "{late}");
    assert!(say(OfficeEvent::Stopped, None, None).contains("Aktifkan otomasi"));
    let met = say(OfficeEvent::VigilMet, Some("Antrean"), None);
    assert!(met.contains("Pantauan di Antrean terpenuhi") && met.contains("tidak dikirim ke sini"), "{met}");
    let ended = |code| say(OfficeEvent::VigilEnded, Some("Antrean"), code);
    assert!(ended(None).contains("waktunya habis"), "{}", ended(None));
    assert!(ended(Some("restarted")).contains("COSMUS sempat tertutup"), "{}", ended(Some("restarted")));
    assert!(ended(Some("stopped")).contains("otomasi dihentikan"), "{}", ended(Some("stopped")));
    for event in OfficeEvent::ALL {
        let text = say(*event, Some(&long), Some("tidak dikenal"));
        assert!(units(&text) <= TEXT_CHARS && text.lines().count() > 1, "{text}");
    }
}

#[test]
fn the_team_reads_like_a_group() {
    let agents = team::agents(&[
        AgentLine {
            name: "Mira".into(),
            role: "Analis".into(),
            is_active: true,
            working_on: Some(facts()),
            waiting: 2,
            in_review: 1,
        },
        AgentLine {
            name: "Bayu".into(),
            role: "Peninjau".into(),
            is_active: false,
            working_on: None,
            waiting: 0,
            in_review: 0,
        },
    ]);
    for part in
        ["Mira · Analis", "Rangkum penjualan", "2 menunggu, 1 perlu ditinjau", "Bayu · Peninjau\nNonaktif"]
    {
        assert!(agents.contains(part), "{part} tidak ada di {agents}");
    }
    let given = team::task(&TaskFacts { asked_by: Some("Bayu".into()), ..facts() }, TaskEvent::Given, None);
    assert_eq!(given, "Mira · Analis\nMenerima “Rangkum penjualan” (1a2b3c4d) dari Bayu.");
    let row = |is_stuck| [TaskRow { facts: facts(), status: TaskStatus::Review, is_stuck }];
    let waiting = team::tasks(&row(true), 0);
    assert!(waiting.contains("butuh bantuan Anda") && !waiting.contains("perlu ditinjau"), "{waiting}");
    let board = team::tasks(&row(false), 3);
    assert!(board.contains("1a2b3c4d") && board.contains("perlu ditinjau") && board.contains("3 lainnya"));
    let cloud = team::cloud(&facts(), &question());
    for part in
        ["api.contoh.test", "model-uji", "12 bacaan dari aplikasi lain", "34.000", "/work 1a2b3c4d cloud"]
    {
        assert!(cloud.contains(part), "{part} tidak ada di {cloud}");
    }
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 48, ..ProptestConfig::default() })]

    #[test]
    fn nothing_is_lost_between_the_parts(text in "([a-z😀é]{1,40}[ \n]{1,2}){0,400}[a-z]{0,5000}") {
        let parts = team::parts(&text);
        prop_assert!(parts.iter().all(|part| units(part) <= 3_300 && !part.is_empty()));
        let kept = |text: &str| text.split_whitespace().collect::<String>();
        if !text.trim().is_empty() {
            prop_assert_eq!(kept(&parts.concat()), kept(&text));
        }
    }
}

/// Pesan yang ditulis versi sebelumnya tetap terbaca persis. Satu saja yang tidak, ruang kerjanya tidak bisa dibuka.
#[test]
fn messages_from_the_earlier_version_are_still_read() {
    let kept = [
        r#"{"kind":"approvals","runs":[{"reference":"c2eb8020","risk":"ui_write","title":"Isi judul"}],"more":0,"asks_all":true}"#,
        r#"{"kind":"decided","reference":"d88fcb47","is_approved":true}"#,
        r#"{"kind":"paired"}"#,
        r#"{"kind":"refused","why":"changed"}"#,
        r#"{"kind":"status","counts":{"waiting_tasks":0,"in_progress":0,"in_review":1,"waiting_runs":0,"running":0,"finished_runs":1,"tokens":666},"is_locked":true,"is_stopped":true}"#,
        r#"{"kind":"team","about":{"kind":"agents"}}"#,
        r#"{"kind":"team","about":{"kind":"cloud","run_id":"x","task_id":"x","task_version":1,"profile_id":"x","profile_version":1,"digest":"d","host":"api.contoh","model":"model-uji","results":0,"excerpts":0,"readings":0,"characters":1649,"input_ceiling":1713,"output_tokens":8192}}"#,
        r#"{"kind":"team","about":{"kind":"consent","approval_id":"x","run_id":"x"}}"#,
        r#"{"kind":"team","about":{"kind":"flow","run_id":"x","event":"step","code":"1"}}"#,
        r#"{"kind":"team","about":{"kind":"held","run_id":"x"}}"#,
        r#"{"kind":"team","about":{"kind":"office","event":"released","subject_id":null,"code":null}}"#,
        r#"{"kind":"team","about":{"kind":"result","run_id":"x","part":1}}"#,
        r#"{"kind":"team","about":{"kind":"task","task_id":"x","event":"given","code":null}}"#,
        r#"{"kind":"team","about":{"kind":"welcome"}}"#,
        r#"{"kind":"team","about":{"kind":"help"}}"#,
        r#"{"kind":"team","about":{"kind":"tasks"}}"#,
        r#"{"kind":"team","about":{"kind":"at_desk","run_id":"x"}}"#,
        r#"{"kind":"team","about":{"kind":"refused","why":"no_agent"}}"#,
    ];
    for json in kept {
        let read = Report::read(json).unwrap_or_else(|| panic!("tidak terbaca: {json}"));
        let same = |text: &str| serde_json::from_str::<serde_json::Value>(text).unwrap();
        assert_eq!(same(&read.to_json()), same(json));
    }
}
