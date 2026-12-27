//! Bahasa untuk chat yang mengelola tim: teks bebas hanya menjadi isi, nilai yang disetujui tidak pernah terpotong, dan
//! hasil yang panjang sampai utuh. T113, T114, T115.

use cosmus_domain::work::TaskStatus;
use cosmus_telegram_bridge::{
    Command, Misread, Report, TEXT_CHARS, Team, Why,
    team::{
        self, Act, AgentLine, Choices, CloudQuestion, ConsentFacts, FlowEvent, Missing, OfficeEvent,
        TaskEvent, TaskFacts, TaskRow,
    },
};
use proptest::prelude::*;

fn facts() -> TaskFacts {
    TaskFacts {
        reference: "1a2b3c4d".into(),
        title: Some("Rangkum penjualan".into()),
        sign: Some("Mira · Analis".into()),
        asked_by: None,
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
            task: "1a2b3c4d".into(),
            note: "tambahkan angka tiap toko, jangan dipotong".into()
        })
    );
    for (text, misread) in [
        ("/task", Misread::TaskUsage),
        ("/task   ", Misread::TaskUsage),
        ("/revise 1a2b3c4d", Misread::ReviseUsage),
        ("/revise perbaiki lagi", Misread::ReviseUsage),
        ("/result", Misread::CodeUsage),
        ("/accept semua", Misread::CodeUsage),
        ("/work 1a2b3c4d awan", Misread::CodeUsage),
        ("/task@bot_lain Mira rangkum", Misread::Unknown),
        ("Mira rangkum laporan", Misread::Unknown),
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
        output_tokens: 8_192,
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
    assert!(!page(1).unwrap().contains("/revise"));
    let last = page(count).unwrap();
    assert!(last.contains("/revise 1a2b3c4d") && last.contains("2 tugas untuk agen lain"), "{last}");
    assert_eq!((page(0), page(count + 1)), (None, None));
    assert!((1..=count).all(|part| units(&page(part).unwrap()) <= TEXT_CHARS));
    let old = team::result(&facts(), "Selesai", 1, None).unwrap();
    assert!(old.contains("Selesai") && !old.contains("/revise"), "{old}");
}

/// T118 dan T119. Tandanya selalu ikut, dan tombolnya tidak pernah menjadi jalan buntu.
#[test]
fn a_result_without_material_says_what_comes_next() {
    let missing = |is_allowed| Some(Missing { app: "WhatsApp".into(), is_allowed });
    let show = |choices: &Choices| team::result(&facts(), "Belum bisa.", 1, Some(choices)).unwrap();
    let ready = Choices { orders: 0, can_go_on: true, missing: missing(true), is_stuck: false };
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
#[test]
fn an_agent_that_is_stuck_asks_for_help_instead_of_approval() {
    let missing = |is_allowed| Some(Missing { app: "WhatsApp".into(), is_allowed });
    let stuck = Choices { orders: 0, can_go_on: true, missing: None, is_stuck: true };
    let said = |choices: &Choices| {
        team::result(&facts(), "BELUM BISA: angka bulan ini tidak ada.", 1, Some(choices)).unwrap()
    };
    let text = said(&stuck);
    for part in ["Belum bisa mengerjakan “Rangkum penjualan”", "angka bulan ini", "/revise 1a2b3c4d"] {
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
    assert!(say(OfficeEvent::Stopped, None, None).contains("Izinkan berjalan"));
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
