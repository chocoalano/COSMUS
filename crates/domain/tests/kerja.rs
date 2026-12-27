//! Aturan tugas, run, hak, dan cuplikan dari docs/01-prd.md dan docs/06-security.md. AC-04, AC-10, AC-12, AC-15.

use cosmus_domain::work::{
    Ability, ExecutionKind, Role, RunStatus, TaskStatus, Template, closes_a_loop, excerpt, is_note, level,
    scalar_range,
};

use TaskStatus::{Approved, Archived, Draft, Queued, Ready, Review, RevisionRequested, Running};

/// Semua pasangan diperiksa, sehingga transisi baru tidak bisa masuk tanpa tertulis di sini.
#[test]
fn a_task_moves_only_along_the_documented_path() {
    let allowed = [
        (Draft, Ready),
        (Draft, Archived),
        (Ready, Draft),
        (Ready, Queued),
        (Ready, Review),
        (Ready, Archived),
        (Queued, Running),
        (Queued, Ready),
        (Queued, Review),
        (Queued, RevisionRequested),
        (Running, Review),
        (Running, Ready),
        (Running, RevisionRequested),
        (Review, Approved),
        (Review, RevisionRequested),
        (Review, Archived),
        (RevisionRequested, Queued),
        (RevisionRequested, Archived),
        (Approved, Archived),
    ];
    for from in TaskStatus::ALL {
        for to in TaskStatus::ALL {
            assert_eq!(from.can_become(*to), allowed.contains(&(*from, *to)), "{from:?} ke {to:?}");
        }
    }
}

/// Isi yang sedang dikerjakan atau ditinjau tidak boleh berubah di bawah run-nya.
#[test]
fn only_a_task_without_a_run_in_progress_can_be_edited() {
    let editable: Vec<_> = TaskStatus::ALL.iter().copied().filter(|status| status.is_editable()).collect();
    assert_eq!(editable, [Draft, Ready, RevisionRequested]);
}

#[test]
fn only_a_finished_run_is_final() {
    let open: Vec<_> = RunStatus::ALL.iter().filter(|status| !status.is_final()).collect();
    assert_eq!(open, [&RunStatus::Queued, &RunStatus::Running]);
}

/// Tabel di docs/06-security.md. Yang tidak disebut di sini berarti ditolak.
#[test]
fn each_role_can_do_exactly_what_the_table_says() {
    use Ability::{
        Approve, Automate, Backup, ChangeWork, Connect, ExportHistory, ManageCrew, Read, ReleaseStop,
        RequestRun, Review,
    };
    use Role::{Admin, Operator, Owner, Reviewer, Viewer};
    let admin = vec![
        Read,
        ChangeWork,
        Review,
        Connect,
        ManageCrew,
        ExportHistory,
        Automate,
        RequestRun,
        Approve,
        ReleaseStop,
    ];
    let granted = [
        (Owner, [&admin[..], &[Backup]].concat()),
        (Admin, admin),
        (Operator, vec![Read, ChangeWork, RequestRun]),
        (Reviewer, vec![Read, Review, Approve]),
        (Viewer, vec![Read]),
    ];
    assert_eq!(granted.len(), Role::ALL.len());
    for (role, abilities) in granted {
        for ability in Ability::ALL {
            assert_eq!(role.can(*ability), abilities.contains(ability), "{role:?} {ability:?}");
        }
    }
}

#[test]
fn stored_words_survive_a_round_trip_and_unknown_words_are_refused() {
    for status in TaskStatus::ALL {
        assert_eq!(TaskStatus::parse(status.as_str()), Some(*status));
    }
    for template in Template::ALL {
        assert_eq!(Template::parse(template.as_str()), Some(*template));
    }
    assert_eq!(Role::parse("superadmin"), None);
    assert_eq!(TaskStatus::parse("Approved"), None);
}

/// Angka contoh di docs/01-prd.md.
#[test]
fn the_reward_and_the_way_of_working_follow_the_template() {
    let seen = [Template::Brief, Template::Script, Template::Checklist].map(|t| (t.kind(), t.reward_xp()));
    assert_eq!(seen, [(ExecutionKind::Model, 15), (ExecutionKind::Model, 25), (ExecutionKind::Rules, 20)]);
    assert_eq!([0, 19, 20, 60].map(level), [1, 1, 2, 4]);
}

#[test]
fn an_excerpt_is_measured_in_characters_not_bytes() {
    let text = "Harga é 👍🏽 selesai";
    assert_eq!(excerpt(text, 6, 7), Some("é"));
    assert_eq!(excerpt(text, 8, 10), Some("👍🏽"));
    assert_eq!(excerpt(text, 0, text.chars().count()), Some(text));
    assert_eq!(excerpt(text, 3, 3), None, "kosong");
    assert_eq!(excerpt(text, 5, 4), None, "terbalik");
    assert_eq!(excerpt(text, 0, text.chars().count() + 1), None, "melewati akhir");
    let long = "é".repeat(8_001);
    assert_eq!(excerpt(&long, 0, 8_000).map(|part| part.chars().count()), Some(8_000));
    assert_eq!(excerpt(&long, 0, 8_001), None, "lebih dari 8.000 karakter");
}

#[test]
fn a_selection_on_screen_becomes_the_same_excerpt() {
    let text = "Harga é 👍🏽 selesai";
    let start = text.find('é').unwrap();
    let range = scalar_range(text, start..text.find(" selesai").unwrap());
    assert_eq!(range, 6..10);
    assert_eq!(excerpt(text, range.start, range.end), Some("é 👍🏽"));
}

#[test]
fn a_dependency_that_leads_back_to_the_task_is_a_loop() {
    // c menunggu b, b menunggu a.
    let edges = [("b", "a"), ("c", "b")];
    assert!(closes_a_loop(&edges, "a", &["c"]));
    assert!(closes_a_loop(&edges, "a", &["b"]));
    assert!(closes_a_loop(&edges, "a", &["a"]), "menunggu diri sendiri");
    assert!(!closes_a_loop(&edges, "c", &["a", "b"]));
    assert!(!closes_a_loop(&edges, "d", &["c"]));
    // Daftar baru menggantikan yang lama, jadi hubungan lama milik tugas itu tidak ikut dihitung.
    assert!(!closes_a_loop(&edges, "b", &[]));
}

/// Teks tugas dan catatan boleh lebih dari satu baris, tetapi tidak boleh menyembunyikan isinya.
#[test]
fn a_note_keeps_its_lines_and_refuses_hidden_characters() {
    assert!(is_note("Baris satu\n\tBaris dua", 100));
    assert!(is_note("", 100), "boleh kosong");
    assert!(!is_note("ter\u{202E}balik", 100));
    assert!(!is_note("tersem\u{200B}bunyi", 100));
    assert!(!is_note("bel\u{7}", 100));
    assert!(is_note(&"a".repeat(100), 100));
    assert!(!is_note(&"a".repeat(101), 100));
}
