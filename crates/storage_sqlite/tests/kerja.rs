//! Proyek, tugas, run, review, dan XP. AC-04, AC-05, AC-10, AC-11.

mod common;

use common::{Studio, T0, tokens};
use cosmus_domain::{
    new_id,
    work::{Decision, Route, RunStatus, TaskStatus, Template, UsageState},
};
use cosmus_storage_sqlite::{
    Actor, CallEnd, Cancel, Finish, How, InputKind, NewReview, Revision, RunRequest, StoreError, TaskDraft,
    Terms,
};

fn is_invalid_state<T: std::fmt::Debug>(result: Result<T, StoreError>) -> bool {
    matches!(result, Err(StoreError::InvalidState))
}

/// AC-04.
#[test]
fn a_task_waits_until_the_one_before_it_is_approved() {
    let studio = Studio::new();
    let brief = studio.task("Brief", Template::Brief, &[]);
    let script = studio.task("Naskah", Template::Script, std::slice::from_ref(&brief));
    let refused = |when: &str| {
        let result = studio.try_start(&script, 2, &[], &new_id());
        assert!(matches!(result, Err(StoreError::PrerequisitesOpen)), "{when}: {result:?}");
        assert_eq!(studio.seen(&script).status, TaskStatus::Ready);
    };
    refused("belum dikerjakan");
    let run = studio.start(&brief, 3);
    refused("sedang antre");
    studio.work(4, Some((420, 210)));
    refused("menunggu tinjauan");
    studio.review(&brief, &run, Decision::RevisionRequested);
    refused("diminta revisi");
    let run = studio.start(&brief, 5);
    studio.work(6, Some((420, 210)));
    studio.review(&brief, &run, Decision::Approved);
    assert!(!studio.seen(&script).is_blocked());
    studio.start(&script, 7);
    assert_eq!(studio.seen(&script).status, TaskStatus::Queued);
}

/// AC-04.
#[test]
fn starting_creates_one_run_and_its_result_survives_a_restart() {
    let mut studio = Studio::new();
    let task = studio.task("Periksa", Template::Checklist, &[]);
    let key = new_id();
    let run = studio.try_start(&task, 2, &[], &key).unwrap();
    // Klik kedua dengan kunci yang sama, walaupun versinya sudah berubah.
    let again =
        RunRequest { task_id: &task, expected_version: 1, how: How::Rules, sources: &[], request_key: &key };
    assert_eq!(studio.ws.start_run(&studio.at(3), &again).unwrap(), run);
    assert!(is_invalid_state(studio.try_start(&task, 3, &[], &new_id())), "satu run aktif per tugas");
    assert_eq!(studio.count("task_runs"), 1);

    studio.work(4, None);
    studio.reopen();
    let detail = studio.ws.task_detail(&task).unwrap();
    assert_eq!(studio.seen(&task).status, TaskStatus::Review);
    assert_eq!(detail.runs.len(), 1);
    assert_eq!((detail.runs[0].id.as_str(), detail.runs[0].status), (run.as_str(), RunStatus::Succeeded));
    assert_eq!(detail.runs[0].result.as_deref(), Some("Hasil kerja."));
}

/// AC-05.
#[test]
fn a_rules_run_never_touches_the_model_ledger() {
    let studio = Studio::new();
    let task = studio.task("Periksa", Template::Checklist, &[]);
    let run = studio.start(&task, 2);
    let job = studio.work(3, None);
    assert_eq!((job.route, job.run_id == run), (Route::Rules, true));
    assert_eq!((studio.count("model_calls"), studio.count("usage_receipts")), (0, 0));
    let call = studio.ws.prepare_call(&run, "simulation", T0 + 4);
    assert!(call.is_err(), "run aturan tidak boleh punya panggilan model");
}

#[test]
fn the_way_of_working_must_match_the_task() {
    let studio = Studio::new();
    let (rules, model) = (studio.task("A", Template::Checklist, &[]), studio.task("B", Template::Brief, &[]));
    let profile = studio.profile();
    let local = How::Local {
        profile_id: &profile.id,
        profile_version: profile.version,
        limits: cosmus_storage_sqlite::Limits { input_tokens: 10, output_tokens: 10, model_calls: 1 },
    };
    let start = |task: &str, how| {
        let request =
            RunRequest { task_id: task, expected_version: 1, how, sources: &[], request_key: &new_id() };
        studio.ws.start_run(&studio.at(2), &request)
    };
    assert!(is_invalid_state(start(&rules, local)));
    assert!(is_invalid_state(start(&model, How::Rules)));
    let stale = How::Local {
        profile_id: &profile.id,
        profile_version: profile.version + 1,
        limits: cosmus_storage_sqlite::Limits { input_tokens: 10, output_tokens: 10, model_calls: 1 },
    };
    assert!(matches!(start(&model, stale), Err(StoreError::VersionConflict)));
    assert_eq!(studio.count("task_runs"), 0);
}

#[test]
fn work_is_refused_when_the_task_changed_since_it_was_read() {
    let studio = Studio::new();
    let task = studio.task("Periksa", Template::Checklist, &[]);
    let draft = studio.draft("Periksa lagi", Template::Checklist, &[]);
    studio.ws.update_task(&studio.at(2), &task, 1, &draft).unwrap();
    let stale = studio.ws.update_task(&studio.at(3), &task, 1, &draft);
    assert!(matches!(stale, Err(StoreError::VersionConflict)), "{stale:?}");
    let request =
        RunRequest { task_id: &task, expected_version: 1, how: How::Rules, sources: &[], request_key: "k" };
    assert!(matches!(studio.ws.start_run(&studio.at(3), &request), Err(StoreError::VersionConflict)));
    assert_eq!((studio.seen(&task).title.as_str(), studio.seen(&task).version), ("Periksa lagi", 2));
}

#[test]
fn a_task_without_an_agent_or_instructions_stays_a_draft() {
    let studio = Studio::new();
    let make = |agent_id, instructions, template| {
        let draft = TaskDraft {
            title: "Tugas",
            instructions,
            agent_id,
            template,
            waits_for: &[],
            terms: Terms::default(),
        };
        let id = studio.ws.create_task(&studio.at(1), &studio.project, &draft, &new_id()).unwrap();
        studio.seen(&id).status
    };
    let agent = Some(studio.agents[0].as_str());
    assert_eq!(make(None, "Kerjakan.", Template::Brief), TaskStatus::Draft);
    assert_eq!(make(agent, "  ", Template::Brief), TaskStatus::Draft);
    assert_eq!(make(agent, "Kerjakan.", Template::Brief), TaskStatus::Ready);
    // Checklist tanpa baris tambahan tetap memeriksa prasyaratnya.
    assert_eq!(make(agent, "", Template::Checklist), TaskStatus::Ready);
}

#[test]
fn unreadable_text_and_foreign_objects_are_refused() {
    let (studio, other) = (Studio::new(), Studio::new());
    let create =
        |draft: &TaskDraft<'_>| studio.ws.create_task(&studio.at(1), &studio.project, draft, &new_id());
    let good = studio.draft("Tugas", Template::Brief, &[]);
    let long = "a".repeat(161);
    for title in ["", " ", "ter\u{202E}balik", long.as_str()] {
        assert!(matches!(create(&TaskDraft { title, ..good }), Err(StoreError::InvalidTitle)), "{title:?}");
    }
    let long = "a".repeat(16_001);
    for instructions in ["tersem\u{200B}bunyi", long.as_str()] {
        assert!(matches!(create(&TaskDraft { instructions, ..good }), Err(StoreError::InvalidText)));
    }
    let foreign_agent = Some(other.agents[0].as_str());
    assert!(matches!(create(&TaskDraft { agent_id: foreign_agent, ..good }), Err(StoreError::Missing)));
    let foreign_task = [other.task("Lain", Template::Brief, &[])];
    assert!(matches!(create(&TaskDraft { waits_for: &foreign_task, ..good }), Err(StoreError::Missing)));
    let foreign_project = studio.ws.create_task(&studio.at(1), &other.project, &good, &new_id());
    assert!(matches!(foreign_project, Err(StoreError::Missing)));
    let second = studio.ws.create_project(&studio.at(1), "Lain", &new_id()).unwrap();
    let elsewhere = [studio.ws.create_task(&studio.at(1), &second, &good, &new_id()).unwrap()];
    assert!(
        matches!(create(&TaskDraft { waits_for: &elsewhere, ..good }), Err(StoreError::Missing)),
        "proyek lain"
    );
    assert_eq!(studio.ws.tasks(&studio.project).unwrap().len(), 0);
}

#[test]
fn a_dependency_loop_is_refused_and_changes_nothing() {
    let studio = Studio::new();
    let a = studio.task("A", Template::Brief, &[]);
    let b = studio.task("B", Template::Brief, std::slice::from_ref(&a));
    let c = studio.task("C", Template::Brief, std::slice::from_ref(&b));
    let waits_for = [c.clone()];
    let refused =
        studio.ws.update_task(&studio.at(2), &a, 1, &studio.draft("A2", Template::Brief, &waits_for));
    assert!(matches!(refused, Err(StoreError::DependencyLoop)), "{refused:?}");
    let seen = studio.seen(&a);
    assert_eq!((seen.title.as_str(), seen.version, seen.waits_for.len()), ("A", 1, 0));
}

#[test]
fn the_same_request_creates_one_task() {
    let studio = Studio::new();
    let draft = studio.draft("Tugas", Template::Brief, &[]);
    let make = |draft, key| studio.ws.create_task(&studio.at(1), &studio.project, draft, key);
    let first = make(&draft, "k-1").unwrap();
    assert_eq!(make(&draft, "k-1").unwrap(), first);
    let changed = TaskDraft { title: "Lain", ..draft };
    assert!(matches!(make(&changed, "k-1"), Err(StoreError::RequestConflict)));
    assert_eq!(studio.count("tasks"), 1);
}

/// AC-10.
#[test]
fn approval_gives_xp_once_and_a_revision_gives_none() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    let first = studio.start(&task, 2);
    studio.work(3, Some((420, 210)));
    assert_eq!(studio.review(&task, &first, Decision::RevisionRequested), 0);
    assert_eq!(studio.seen(&task).status, TaskStatus::RevisionRequested);
    assert_eq!(studio.count("task_runs"), 1, "revisi tidak menjalankan apa pun sendiri");
    assert!(studio.ws.claim_run(T0 + 60).unwrap().is_none());

    let second = studio.start(&task, 61);
    studio.work(62, Some((430, 220)));
    let version = studio.seen(&task).version;
    let old = NewReview { run_id: &first, expected_version: version, decision: Decision::Approved, note: "" };
    assert!(is_invalid_state(studio.ws.review(&studio.at(63), &old)), "hasil lama tidak bisa disetujui");
    assert_eq!(studio.review(&task, &second, Decision::Approved), 15);
    let twice =
        NewReview { run_id: &second, expected_version: version + 1, decision: Decision::Approved, note: "" };
    assert!(is_invalid_state(studio.ws.review(&studio.at(64), &twice)));

    assert_eq!(studio.ws.agent_xp().unwrap(), [(studio.agents[0].clone(), 15)].into());
    assert_eq!((studio.count("xp_events"), studio.count("task_reviews")), (1, 2));
    let notes: Vec<_> =
        studio.ws.task_detail(&task).unwrap().runs.into_iter().filter_map(|run| run.review).collect();
    assert_eq!(
        notes.iter().map(|r| (r.decision, r.note.as_str())).collect::<Vec<_>>(),
        [(Decision::Approved, ""), (Decision::RevisionRequested, "Tambahkan harga."),]
    );
}

#[test]
fn a_revision_needs_a_reason_and_the_current_version() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    let run = studio.start(&task, 2);
    studio.work(3, Some((1, 1)));
    let version = studio.seen(&task).version;
    let review = |expected_version, note| {
        let review =
            NewReview { run_id: &run, expected_version, decision: Decision::RevisionRequested, note };
        studio.ws.review(&studio.at(4), &review)
    };
    assert!(matches!(review(version, "  "), Err(StoreError::InvalidText)));
    assert!(matches!(review(version - 1, "Ulangi."), Err(StoreError::VersionConflict)));
    assert_eq!(studio.seen(&task).status, TaskStatus::Review);
    assert_eq!(studio.count("task_reviews"), 0);
}

/// AC-11.
#[test]
fn a_cancelled_run_returns_the_task_to_where_it_was() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    let queued = studio.start(&task, 2);
    assert_eq!(studio.ws.cancel_run(&studio.at(3), &queued).unwrap(), Cancel::Done);
    assert_eq!(studio.seen(&task).status, TaskStatus::Ready);
    assert!(studio.ws.claim_run(T0 + 4).unwrap().is_none(), "run yang batal tidak pernah dikerjakan");

    let running = studio.start(&task, 5);
    studio.ws.claim_run(T0 + 6).unwrap().unwrap();
    assert_eq!(
        studio.ws.cancel_run(&studio.at(7), &running).unwrap(),
        Cancel::Asked,
        "pekerjanya yang menutup"
    );
    studio.ws.finish_run(&running, Finish::Cancelled, T0 + 8).unwrap();
    assert_eq!(studio.seen(&task).status, TaskStatus::Ready);
    assert!(is_invalid_state(studio.ws.cancel_run(&studio.at(9), &running)));
    let late = studio.ws.finish_run(&running, Finish::Succeeded { text: "terlambat" }, T0 + 9);
    assert!(is_invalid_state(late), "hasil sesudah batal tidak disimpan");
    assert_eq!(studio.count("task_results"), 0);
}

#[test]
fn a_failed_revision_can_be_revised_again() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    let run = studio.start(&task, 2);
    studio.work(3, Some((1, 1)));
    studio.review(&task, &run, Decision::RevisionRequested);
    let run = studio.start(&task, 60);
    studio.ws.claim_run(T0 + 61).unwrap().unwrap();
    studio
        .ws
        .finish_run(&run, Finish::Failed { code: "RUNTIME_UNAVAILABLE", partial: None }, T0 + 62)
        .unwrap();
    assert_eq!(studio.seen(&task).status, TaskStatus::RevisionRequested);
    let last = &studio.ws.task_detail(&task).unwrap().runs[0];
    assert_eq!((last.status, last.error_code.as_deref()), (RunStatus::Failed, Some("RUNTIME_UNAVAILABLE")));
}

/// AC-11: proses mati di antara pengiriman dan jawaban.
#[test]
fn a_crash_after_dispatch_is_unknown_and_nothing_runs_twice() {
    let mut studio = Studio::new();
    let (sent, unsent, waiting) = (
        studio.task("Terkirim", Template::Brief, &[]),
        studio.task("Belum terkirim", Template::Brief, &[]),
        studio.task("Antre", Template::Brief, &[]),
    );
    let run = studio.start(&sent, 2);
    studio.ws.claim_run(T0 + 3).unwrap().unwrap();
    let call = studio.ws.prepare_call(&run, "simulation", T0 + 3).unwrap();
    studio.ws.dispatch_call(&call, T0 + 3).unwrap();
    let other = studio.start(&unsent, 4);
    studio.ws.claim_run(T0 + 5).unwrap().unwrap();
    studio.ws.prepare_call(&other, "simulation", T0 + 5).unwrap();
    let queued = studio.start(&waiting, 6);

    studio.reopen();
    assert_eq!(studio.ws.recover_runs(T0 + 100).unwrap(), 2);
    assert_eq!(studio.ws.recover_runs(T0 + 101).unwrap(), 0, "pemulihan kedua tidak mengubah apa pun");
    for (task, usage) in [(&sent, 1), (&unsent, 0)] {
        let detail = studio.ws.task_detail(task).unwrap();
        assert_eq!(studio.seen(task).status, TaskStatus::Ready);
        assert_eq!((detail.runs.len(), detail.runs[0].status), (1, RunStatus::Interrupted));
        assert_eq!(detail.runs[0].calls.len(), usage, "yang tidak pernah terkirim tidak masuk pemakaian");
    }
    let ledger = studio.ws.usage(&Default::default()).unwrap();
    assert_eq!((ledger.unknown, ledger.total), (1, 0));
    let state = ledger.entries.iter().find_map(|entry| entry.call.as_ref()).unwrap().usage_state;
    assert_eq!(state, UsageState::Unknown);

    // Laporan yang terlambat tetap diterima untuk panggilan yang sama, bukan sebagai panggilan baru.
    studio.ws.record_usage(&call, &tokens(420, 210), T0 + 102).unwrap();
    let ledger = studio.ws.usage(&Default::default()).unwrap();
    assert_eq!((ledger.unknown, ledger.total, ledger.entries.len()), (0, 630, 1));
    let next = studio.ws.claim_run(T0 + 103).unwrap().unwrap();
    assert_eq!(next.run_id, queued, "yang masih antre dilanjutkan");
}

/// Hak diperiksa lagi tepat sebelum bekerja, bukan hanya saat diminta.
#[test]
fn a_queued_run_fails_when_the_requester_lost_the_right_to_it() {
    for change in ["active = 0", "role = 'viewer'"] {
        let studio = Studio::new();
        let operator = studio.member("operator", "operator");
        let task = studio.task("Brief", Template::Checklist, &[]);
        let by = Actor { principal_id: &operator.id, session_id: "s-2", now_ms: T0 + 2 };
        let request = RunRequest {
            task_id: &task,
            expected_version: 1,
            how: How::Rules,
            sources: &[],
            request_key: "k",
        };
        let run = studio.ws.start_run(&by, &request).unwrap();
        let sql = format!("UPDATE workspace_members SET {change} WHERE principal_id = ?1");
        studio.ws.connection().execute(&sql, [&operator.id]).unwrap();
        assert!(studio.ws.claim_run(T0 + 3).unwrap().is_none(), "{change}");
        let last = &studio.ws.task_detail(&task).unwrap().runs[0];
        assert_eq!(
            (last.id.as_str(), last.status, last.error_code.as_deref()),
            (run.as_str(), RunStatus::Failed, Some("FORBIDDEN"))
        );
        assert_eq!(studio.seen(&task).status, TaskStatus::Ready);
    }
}

#[test]
fn a_queued_run_fails_when_its_model_profile_changed() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    studio.start(&task, 2);
    studio.ws.connection().execute("UPDATE model_profiles SET version = version + 1", []).unwrap();
    assert!(studio.ws.claim_run(T0 + 3).unwrap().is_none());
    let last = &studio.ws.task_detail(&task).unwrap().runs[0];
    assert_eq!(last.error_code.as_deref(), Some("VERSION_CONFLICT"));
}

/// Tugas berikutnya menerima hasil yang disetujui, bukan hasil terakhir yang pernah ada.
#[test]
fn the_job_carries_the_approved_result_and_a_fixed_snapshot() {
    let studio = Studio::new();
    let brief = studio.task("Brief", Template::Brief, &[]);
    let run = studio.start(&brief, 2);
    studio.work(3, Some((1, 1)));
    studio.review(&brief, &run, Decision::Approved);
    let check = studio.task("Periksa", Template::Checklist, std::slice::from_ref(&brief));
    studio.start(&check, 60);
    studio
        .ws
        .connection()
        .execute("UPDATE tasks SET title = 'Diganti', instructions = 'Diganti' WHERE id = ?1", [&check])
        .unwrap();
    let job = studio.ws.claim_run(T0 + 61).unwrap().unwrap();
    assert_eq!((job.title.as_str(), job.instructions.as_str()), ("Periksa", "Kerjakan."));
    let inputs: Vec<_> = job.inputs.iter().map(|i| (i.label.as_str(), i.text.as_str(), i.kind)).collect();
    assert_eq!(inputs, [("Brief", "Hasil kerja.", InputKind::Result)]);
}

/// Tanpa ini, model mengulang hasil yang sama persis. Checklist mencari teks di bahannya, jadi hasil lamanya sendiri
/// tidak boleh ikut dicari.
#[test]
fn a_model_revising_its_work_sees_the_note_and_the_earlier_result() {
    let studio = Studio::new();
    let brief = studio.task("Brief", Template::Brief, &[]);
    let run = studio.start(&brief, 2);
    let job = studio.ws.claim_run(T0 + 3).unwrap().unwrap();
    assert_eq!(job.revision, None);
    studio.ws.finish_run(&job.run_id, Finish::Succeeded { text: "Hasil kerja." }, T0 + 4).unwrap();
    studio.review(&brief, &run, Decision::RevisionRequested);

    studio.start(&brief, 60);
    let job = studio.ws.claim_run(T0 + 61).unwrap().unwrap();
    let wanted =
        Revision { note: "Tambahkan harga.".into(), result: "Hasil kerja.".into(), earlier: Vec::new() };
    assert_eq!(job.revision, Some(wanted.clone()));
    assert!(job.inputs.is_empty(), "hasil yang belum disetujui bukan bahan");
    // Percobaan yang gagal tidak menghilangkan catatannya.
    studio
        .ws
        .finish_run(&job.run_id, Finish::Failed { code: "PROVIDER_ERROR", partial: None }, T0 + 62)
        .unwrap();
    studio.start(&brief, 63);
    assert_eq!(studio.ws.claim_run(T0 + 64).unwrap().unwrap().revision, Some(wanted));

    let check = studio.task("Periksa", Template::Checklist, &[]);
    let run = studio.start(&check, 70);
    let job = studio.ws.claim_run(T0 + 71).unwrap().unwrap();
    studio.ws.finish_run(&job.run_id, Finish::Succeeded { text: "Hasil." }, T0 + 72).unwrap();
    studio.review(&check, &run, Decision::RevisionRequested);
    studio.start(&check, 80);
    assert_eq!(studio.ws.claim_run(T0 + 81).unwrap().unwrap().revision, None);
}

#[test]
fn the_history_says_why_a_task_moved() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    let run = studio.start(&task, 2);
    studio.work(3, Some((1, 1)));
    studio.review(&task, &run, Decision::RevisionRequested);
    let seen: Vec<_> =
        studio.ws.task_detail(&task).unwrap().history.into_iter().map(|c| (c.to, c.reason)).collect();
    let expected = [
        (TaskStatus::RevisionRequested, "review.revision_requested"),
        (TaskStatus::Review, "run.succeeded"),
        (TaskStatus::Running, "run.started"),
        (TaskStatus::Queued, "run.queued"),
        (TaskStatus::Ready, "task.created"),
    ];
    assert_eq!(seen, expected.map(|(status, reason)| (status, reason.to_owned())));
}

#[test]
fn an_archived_project_or_task_accepts_no_more_work() {
    let studio = Studio::new();
    let task = studio.task("Periksa", Template::Checklist, &[]);
    studio.ws.archive_task(&studio.at(2), &task, 1, &[]).unwrap();
    assert!(is_invalid_state(studio.try_start_archived(&task)));
    let project = &studio.ws.projects().unwrap()[0];
    studio.ws.archive_project(&studio.at(3), &project.id, project.version).unwrap();
    let draft = studio.draft("Baru", Template::Brief, &[]);
    assert!(is_invalid_state(studio.ws.create_task(&studio.at(4), &studio.project, &draft, &new_id())));
}

trait Archived {
    fn try_start_archived(&self, task: &str) -> Result<String, StoreError>;
}

impl Archived for Studio {
    /// Tugas yang diarsipkan tidak lagi tampil di daftar, jadi versinya ditulis langsung.
    fn try_start_archived(&self, task: &str) -> Result<String, StoreError> {
        let request = RunRequest {
            task_id: task,
            expected_version: 2,
            how: How::Rules,
            sources: &[],
            request_key: "k",
        };
        self.ws.start_run(&self.at(5), &request)
    }
}

#[test]
fn a_call_is_sent_at_most_once() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    let run = studio.start(&task, 2);
    studio.ws.claim_run(T0 + 3).unwrap().unwrap();
    let call = studio.ws.prepare_call(&run, "simulation", T0 + 3).unwrap();
    assert!(studio.ws.prepare_call(&run, "simulation", T0 + 3).is_err(), "batas panggilan run ini satu");
    studio.ws.dispatch_call(&call, T0 + 4).unwrap();
    assert!(is_invalid_state(studio.ws.dispatch_call(&call, T0 + 5)));
    studio.ws.settle_call(&call, CallEnd::Failed, None, T0 + 6).unwrap();
    assert!(is_invalid_state(studio.ws.settle_call(&call, CallEnd::Completed, None, T0 + 7)));
}

/// Selama run memakai isinya, tugas tidak boleh berubah. Jenis pekerjaannya tetap sejak dibuat.
#[test]
fn a_task_in_use_or_of_another_kind_is_not_edited() {
    let studio = Studio::new();
    let task = studio.task("Brief", Template::Brief, &[]);
    let edit = |template| {
        let version = studio.seen(&task).version;
        studio.ws.update_task(&studio.at(3), &task, version, &studio.draft("Lain", template, &[]))
    };
    assert!(is_invalid_state(edit(Template::Script)));
    let run = studio.start(&task, 2);
    assert!(is_invalid_state(edit(Template::Brief)), "sedang antre");
    studio.ws.claim_run(T0 + 3).unwrap().unwrap();
    assert!(is_invalid_state(edit(Template::Brief)), "sedang berjalan");
    studio.ws.finish_run(&run, Finish::Succeeded { text: "Hasil." }, T0 + 4).unwrap();
    assert!(is_invalid_state(edit(Template::Brief)), "sedang ditinjau");
    studio.review(&task, &run, Decision::RevisionRequested);
    edit(Template::Brief).unwrap();
    assert_eq!(studio.seen(&task).title, "Lain");
}

/// Kantor menampilkan satu pekerjaan per agen: yang paling dekat dengan selesai, dari semua proyek.
#[test]
fn an_agent_shows_the_work_that_is_furthest_along() {
    let studio = Studio::new();
    let of_agent = || {
        let all = studio.ws.assignments().unwrap();
        assert!(all.len() <= 1, "hanya satu agen yang diberi tugas");
        all.into_values().next().map(|work| (work.title, work.status))
    };
    assert_eq!(of_agent(), None);
    let first = studio.task("Satu", Template::Checklist, &[]);
    let second = studio.task("Dua", Template::Checklist, &[]);
    assert_eq!(of_agent(), Some(("Satu".into(), TaskStatus::Ready)));
    let run = studio.start(&second, 2);
    assert_eq!(of_agent(), Some(("Dua".into(), TaskStatus::Queued)));
    studio.work(3, None);
    assert_eq!(of_agent(), Some(("Dua".into(), TaskStatus::Review)));
    studio.start(&first, 4);
    studio.ws.claim_run(T0 + 5).unwrap().unwrap();
    assert_eq!(of_agent(), Some(("Satu".into(), TaskStatus::Running)));
    studio.review(&second, &run, Decision::Approved);
    let work = studio.ws.assignments().unwrap().into_values().next().unwrap();
    assert_eq!((work.task_id, work.project_id), (first, studio.project.clone()));
}

/// Kantor memulai tugas dari proyek mana pun, jadi yang siap dikenal tanpa membuka proyeknya.
#[test]
fn work_that_can_start_is_known_with_what_holds_it() {
    let studio = Studio::new();
    let ready = || studio.ws.ready_work().unwrap();
    assert!(ready().is_empty());
    let brief = studio.task("Brief", Template::Brief, &[]);
    let script = studio.task("Naskah", Template::Script, std::slice::from_ref(&brief));
    let urgent = studio.task("Periksa", Template::Checklist, &[]);
    studio.ws.connection().execute("UPDATE tasks SET priority = 'high' WHERE id = ?1", [&urgent]).unwrap();
    let seen: Vec<_> = ready().into_iter().map(|work| (work.task_id, work.waits_for)).collect();
    assert_eq!(seen, [(urgent.clone(), None), (brief.clone(), None), (script.clone(), Some(brief.clone()))]);
    let first = ready().remove(1);
    assert_eq!((first.title.as_str(), first.version), ("Brief", studio.seen(&brief).version));
    assert_eq!((first.project_id, first.template), (studio.project.clone(), Template::Brief));

    let run = studio.start(&brief, 2);
    assert!(ready().iter().all(|work| work.task_id != brief), "sedang antre");
    studio.work(3, Some((420, 210)));
    studio.review(&brief, &run, Decision::RevisionRequested);
    let again = ready().into_iter().find(|work| work.task_id == brief).unwrap();
    assert_eq!(again.status, TaskStatus::RevisionRequested);
    let run = studio.start(&brief, 5);
    studio.work(6, Some((420, 210)));
    studio.review(&brief, &run, Decision::Approved);
    assert_eq!(ready().iter().find(|work| work.task_id == script).unwrap().waits_for, None);

    // Agen yang tidak aktif tidak bisa mengerjakannya, dan proyek yang ditutup tidak menawarkan apa pun.
    studio.ws.connection().execute_batch("UPDATE agents SET active = 0").unwrap();
    assert!(ready().is_empty());
    studio.ws.connection().execute_batch("UPDATE agents SET active = 1").unwrap();
    assert_eq!(ready().len(), 2);
    let project = studio.ws.projects().unwrap().remove(0);
    studio.ws.archive_project(&studio.at(60), &project.id, project.version).unwrap();
    assert!(ready().is_empty());
}

#[test]
fn finished_and_archived_work_is_no_longer_shown() {
    let studio = Studio::new();
    let done = studio.task("Selesai", Template::Checklist, &[]);
    let run = studio.start(&done, 2);
    studio.work(3, None);
    studio.review(&done, &run, Decision::Approved);
    let old = studio.task("Batal", Template::Checklist, &[]);
    studio.ws.archive_task(&studio.at(4), &old, studio.seen(&old).version, &[]).unwrap();
    assert!(studio.ws.assignments().unwrap().is_empty());

    studio.task("Di proyek yang ditutup", Template::Checklist, &[]);
    assert_eq!(studio.ws.assignments().unwrap().len(), 1);
    let project = studio.ws.projects().unwrap().remove(0);
    studio.ws.archive_project(&studio.at(5), &project.id, project.version).unwrap();
    assert!(studio.ws.assignments().unwrap().is_empty());
}

/// Cadangan otomatis menulis lewat koneksi lain. Perintah orang menunggu gilirannya, bukan gagal.
#[test]
fn a_command_waits_while_another_connection_is_writing() {
    let studio = Studio::new();
    let other =
        cosmus_storage_sqlite::Workspace::open(studio.dir.path(), &studio.vault, &studio.binding).unwrap();
    other.connection().execute_batch("BEGIN IMMEDIATE; DELETE FROM command_dedup WHERE 0;").unwrap();
    let writing = std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(300));
        other.connection().execute_batch("COMMIT").unwrap();
    });
    studio.ws.create_project(&studio.at(1), "Kampanye kedua", &new_id()).unwrap();
    writing.join().unwrap();
    assert_eq!(studio.ws.projects().unwrap().len(), 2);
}
