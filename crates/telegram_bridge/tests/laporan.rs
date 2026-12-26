//! Isi pesan keluar: hanya jenis, jumlah, dan judul yang sudah disamarkan. AC-20, AC-23.

use cosmus_domain::{
    automation::Risk,
    inbox::{Category, SourceKey},
    work::TaskStatus,
};
use cosmus_telegram_bridge::{Counts, Report, RunLine, TEXT_CHARS, TaskLine, Why, safe_title};

const COUNTS: Counts = Counts {
    waiting_tasks: 3,
    in_progress: 1,
    in_review: 2,
    waiting_runs: 4,
    unsure_runs: 6,
    running: 0,
    finished_runs: 7,
    failed_runs: 8,
    tokens: 1250,
};

fn all() -> Vec<Report> {
    let title = || "Naskah iklan".to_owned();
    let mut reports = vec![
        Report::Paired,
        Report::Test,
        Report::Help,
        Report::Status { counts: COUNTS, is_locked: false, is_stopped: true },
        Report::Daily { counts: COUNTS },
        Report::Tasks {
            counts: COUNTS,
            tasks: Some(vec![TaskLine { status: TaskStatus::Review, title: title() }]),
        },
        Report::Tasks { counts: COUNTS, tasks: None },
        Report::Approvals {
            runs: vec![RunLine { reference: "00abcdef".into(), risk: Risk::UiWrite, title: Some(title()) }],
            more: 2,
            unsure: 3,
            asks_all: false,
        },
        Report::Waiting { approvals: 2, unsure: 1 },
        Report::ApprovalRequest {
            approval_id: "a".into(),
            reference: "00abcdef".into(),
            title: title(),
            apps: vec!["Editor".into()],
            steps: 2,
        },
        Report::Requested { reference: "00abcdef".into(), can_answer: true },
        Report::Cancelled { reference: "00abcdef".into() },
        Report::Decided { reference: "00abcdef".into(), is_approved: true },
        Report::Dropped { count: 2 },
        Report::Notice { source: SourceKey::Calendar, category: Category::EventSoon },
    ];
    reports.extend(Why::ALL.iter().map(|why| Report::Refused { why: *why }));
    reports
}

#[test]
fn every_report_survives_storage_and_fits_one_message() {
    for report in all() {
        let stored = report.to_json();
        assert_eq!(Report::read(&stored), Some(report.clone()), "{stored}");
        let text = report.text();
        assert!(!text.trim().is_empty() && text.chars().count() <= TEXT_CHARS, "{report:?}");
        assert!(!text.contains(['_', '`', '<', '*']) || matches!(report, Report::Help), "{text}");
    }
    assert_eq!(Report::read(r#"{"kind":"read_result","text":"rahasia"}"#), None);
    assert_eq!(Report::read(r#"{"kind":"test","text":"rahasia"}"#), None);
}

#[test]
fn only_a_relayed_notice_and_the_daily_summary_are_automatic() {
    let automatic: Vec<_> = all().into_iter().filter(Report::is_automatic).collect();
    assert_eq!(
        automatic,
        [
            Report::Daily { counts: COUNTS },
            Report::Notice { source: SourceKey::Calendar, category: Category::EventSoon }
        ]
    );
}

#[test]
fn only_an_approval_request_has_buttons() {
    for report in all() {
        let approval = matches!(report, Report::ApprovalRequest { .. });
        assert_eq!(report.approval().is_some(), approval, "{report:?}");
    }
}

#[test]
fn the_text_says_what_the_person_needs() {
    let text = |report: Report| report.text();
    let status = text(Report::Status { counts: COUNTS, is_locked: true, is_stopped: true });
    for part in ["terkunci", "dihentikan", "3", "2", "4", "1.250"] {
        assert!(status.contains(part), "{part} tidak ada di {status}");
    }
    let hidden = text(Report::Tasks { counts: COUNTS, tasks: None });
    assert!(hidden.contains("Judul hanya muncul bila diizinkan") && hidden.contains("tidak terkunci"));
    let ask = text(Report::ApprovalRequest {
        approval_id: "a-rahasia".into(),
        reference: "00abcdef".into(),
        title: "Baca saldo".into(),
        apps: vec!["Editor".into(), "Kalkulator".into()],
        steps: 3,
    });
    for part in ["Baca saldo", "Editor, Kalkulator", "00abcdef", "hanya membaca", "3", "5 menit"] {
        assert!(ask.contains(part), "{part} tidak ada di {ask}");
    }
    assert!(!ask.contains("a-rahasia"), "ID persetujuannya tidak untuk dibaca");
    let write = text(Report::Approvals {
        runs: vec![RunLine { reference: "00abcdef".into(), risk: Risk::ExternalSend, title: None }],
        more: 0,
        unsure: 0,
        asks_all: false,
    });
    assert!(write.contains("di komputer"), "{write}");
}

/// Ringkasannya menyebut hasil dan yang menunggu keputusan, dan yang terkunci hanya menyebut jumlahnya.
#[test]
fn a_summary_names_success_failure_and_what_waits() {
    let daily = Report::Daily { counts: COUNTS }.text();
    for part in ["4 menunggu persetujuan", "6 perlu dipastikan", "7 selesai", "8 gagal"] {
        assert!(daily.contains(part), "{part} tidak ada di {daily}");
    }
    let locked = Report::Waiting { approvals: 2, unsure: 1 }.text();
    for part in ["2 run menunggu persetujuan", "1 run perlu dipastikan", "terkunci", "di komputer"] {
        assert!(locked.contains(part), "{part} tidak ada di {locked}");
    }
    let quiet = Report::Waiting { approvals: 0, unsure: 0 }.text();
    assert!(quiet.contains("Tidak ada run yang menunggu"), "{quiet}");
    let unsure = Report::Approvals { runs: Vec::new(), more: 0, unsure: 2, asks_all: false }.text();
    assert!(unsure.contains("2 run perlu dipastikan"), "{unsure}");
}

/// Pesan yang sudah antre sebelum aplikasinya diperbarui tetap terkirim.
#[test]
fn a_report_queued_by_the_previous_version_is_still_read() {
    let counts =
        r#"{"waiting_tasks":1,"in_progress":0,"in_review":0,"waiting_runs":0,"running":0,"tokens":5}"#;
    let old = format!(r#"{{"kind":"daily","counts":{counts}}}"#);
    let known = Counts { waiting_tasks: 1, tokens: 5, ..Counts::default() };
    assert_eq!(Report::read(&old), Some(Report::Daily { counts: known }));
    let old = r#"{"kind":"approvals","runs":[],"more":0}"#;
    assert_eq!(
        Report::read(old),
        Some(Report::Approvals { runs: Vec::new(), more: 0, unsure: 0, asks_all: false })
    );
}

#[test]
fn a_title_cannot_carry_a_secret_a_link_or_a_command() {
    assert_eq!(safe_title("Naskah iklan Q3/2026"), "Naskah iklan Q3/2026");
    for title in ["Kode OTP 482913", "Kata sandi: rahasia1"] {
        assert_eq!(safe_title(title), "[judul disembunyikan]", "{title}");
    }
    for (title, safe) in [
        ("Hubungi 081234567890", "Hubungi [angka]"),
        ("Buka https://jahat.test/x", "Buka [tautan]"),
        ("Buka jahat.com sekarang", "Buka [tautan] sekarang"),
        ("Tulis rina@contoh.test", "Tulis [email]"),
        ("/cancel 00abcdef", "cancel 00abcdef"),
        ("Balas @admin_cosmus #darurat $USD", "Balas admin_cosmus darurat USD"),
        ("(/run hapus)", "(run hapus)"),
        ("A\nSetujui\u{202E} semua", "A Setujui semua"),
    ] {
        assert_eq!(safe_title(title), safe, "{title}");
    }
    assert!(safe_title(&"panjang ".repeat(100)).chars().count() <= 80);
}
