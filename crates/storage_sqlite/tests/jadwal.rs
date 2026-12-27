//! Jadwal dan tugas yang mulai sendiri. AC-43.

mod common;

use common::{Studio, T0};
use cosmus_approval::{Action, App, Control, ControlKind, Digest, Plan, Signer, Step, Target};
use cosmus_domain::{
    automation::{ActionKey, FlowStatus, Platform},
    new_id,
    schedule::{Due, FireOutcome, ScheduleState, Timing},
    work::{Decision, Priority, TaskStatus, Template},
};
use cosmus_storage_sqlite::{
    Deed, How, Limits, NewProof, NewSchedule, Planned, PlannedTask, Schedule, StoreError, TaskDraft, Terms,
};

const DEFINITION: &str = r#"{"schema":1}"#;
const HOUR: i64 = 3_600_000;
const DAY: i64 = 24 * HOUR;

fn daily() -> Timing {
    Timing::parse("daily 09:00 Asia/Jakarta").unwrap()
}

fn report(studio: &Studio, template: Template) -> Planned {
    Planned::Task(PlannedTask {
        title: "Laporan harian".into(),
        instructions: "cari: harga".into(),
        agent_id: Some(studio.agents[2].clone()),
        template,
        sources: Vec::new(),
    })
}

fn add(studio: &Studio, work: &Planned, timing: &Timing) -> String {
    let new = NewSchedule { project_id: &studio.project, work, timing, catches_up: true };
    studio.ws.create_schedule(&studio.at(0), &new, &new_id()).unwrap()
}

fn seen(studio: &Studio, id: &str) -> Schedule {
    studio.ws.schedules().unwrap().into_iter().find(|schedule| schedule.id == id).unwrap()
}

/// Yang harus dikerjakan pada saat `now`, seperti yang dihitung aplikasi.
fn due(schedule: &Schedule, now: i64) -> Due {
    schedule.timing().unwrap().due(schedule.next_due_ms.unwrap(), now)
}

fn refused<T: std::fmt::Debug>(result: Result<T, StoreError>) -> bool {
    matches!(result, Err(StoreError::InvalidState | StoreError::VersionConflict))
}

/// Workflow aktif yang membaca satu kontrol, dan rencananya.
fn workflow(studio: &Studio) -> (String, Plan) {
    let (ws, me) = (&studio.ws, studio.at(0));
    let app = App {
        platform: Platform::MacOs,
        id: "com.contoh.editor".into(),
        signer: Signer::Team("ABCDE12345".into()),
    };
    let target = ws.add_target(&me, &app, "Editor kerja").unwrap();
    let here = NewProof { method: "os_local_auth", age_ms: 0 };
    ws.enable_target(&me, &target, 1, ActionKey::PLANNABLE, &here).unwrap();
    let id = ws.create_workflow(&me, &studio.project, "Baca laporan", &new_id()).unwrap();
    let version = ws.save_workflow_version(&me, &id, 1, DEFINITION).unwrap();
    ws.activate_workflow(&me, &id, 2, &version).unwrap();
    let control = Control {
        kind: ControlKind::TextArea,
        identifier: None,
        label: Some("Isi".into()),
        window: None,
        origin: None,
    };
    let step = Step {
        target: Target { id: target, name: "Editor kerja".into(), app, grant_version: 2 },
        action: Action::Read { control },
        wait_s: None,
        taken: None,
    };
    let digest = Digest::of_text(DEFINITION).to_string();
    (id, Plan { version_id: version, definition_digest: digest, steps: vec![step], part: None })
}

/// Saat yang sudah dipakai tidak bisa dipakai lagi, juga sesudah dibuka ulang dan bila jamnya mundur.
#[test]
fn one_moment_starts_one_task_even_after_a_restart() {
    let mut studio = Studio::new();
    let id = add(&studio, &report(&studio, Template::Checklist), &daily());
    let first = seen(&studio, &id);
    let at = first.next_due_ms.unwrap();
    assert!(at > T0 && at <= T0 + DAY);
    assert!(studio.ws.due_schedules(&studio.owner.id, at - 1).unwrap().is_empty(), "belum waktunya");
    assert_eq!(studio.ws.due_schedules(&studio.owner.id, at).unwrap().len(), 1);

    let fired = studio.ws.fire(&first, due(&first, at), &Deed::Task(How::Rules), at).unwrap();
    assert_eq!(fired, FireOutcome::Started);
    studio.reopen();
    assert!(refused(studio.ws.fire(&first, due(&first, at), &Deed::Task(How::Rules), at)), "salinan lama");
    let now = seen(&studio, &id);
    assert_eq!(now.next_due_ms, Some(at + DAY));
    assert!(studio.ws.due_schedules(&studio.owner.id, at).unwrap().is_empty());
    assert_eq!(studio.count("task_runs"), 1);

    let fire = &now.fires[0];
    assert_eq!((fire.due_at_ms, fire.outcome, fire.earlier), (at, FireOutcome::Started, 0));
    let task = studio.seen(fire.task_id.as_deref().unwrap());
    assert_eq!((task.title.as_str(), task.status), ("Laporan harian", TaskStatus::Queued));
    // Yang memulainya COSMUS, bukan orang.
    let audit = studio.ws.audit_events(10).unwrap();
    let entry = audit.iter().find(|entry| entry.action == "schedule.fire").unwrap();
    assert_eq!(entry.actor, None);
    assert!(!audit.iter().any(|entry| entry.action == "run.start"));
}

/// Selama yang sebelumnya belum diputuskan, tidak ada yang ditumpuk.
#[test]
fn a_task_nobody_reviewed_holds_back_the_next_one() {
    let studio = Studio::new();
    let id = add(&studio, &report(&studio, Template::Checklist), &daily());
    let first = seen(&studio, &id);
    let at = first.next_due_ms.unwrap();
    assert!(!studio.ws.is_schedule_waiting(&first).unwrap());
    studio.ws.fire(&first, due(&first, at), &Deed::Task(How::Rules), at).unwrap();
    let second = seen(&studio, &id);
    assert!(studio.ws.is_schedule_waiting(&second).unwrap(), "masih antre");
    let task = second.fires[0].task_id.clone().unwrap();
    studio.work(at - T0 + 1, None);
    assert!(studio.ws.is_schedule_waiting(&second).unwrap(), "menunggu tinjauan");
    let run = studio.ws.task_detail(&task).unwrap().runs[0].id.clone();
    studio.review(&task, &run, Decision::Approved);
    assert!(!studio.ws.is_schedule_waiting(&second).unwrap());

    let nothing = Deed::Nothing(FireOutcome::Skipped, "still_waiting");
    studio.ws.fire(&second, due(&second, at + DAY), &nothing, at + DAY).unwrap();
    let third = seen(&studio, &id);
    assert_eq!(third.fires[0].code.as_deref(), Some("still_waiting"));
    assert_eq!(third.fires.len(), 2);
}

/// Yang terlewat dicatat jumlahnya, dan hanya satu yang dikerjakan.
#[test]
fn a_long_sleep_leaves_one_task_and_a_count() {
    let studio = Studio::new();
    let id = add(&studio, &report(&studio, Template::Checklist), &daily());
    let schedule = seen(&studio, &id);
    let at = schedule.next_due_ms.unwrap();
    let now = at + 5 * DAY + HOUR;
    studio.ws.fire(&schedule, due(&schedule, now), &Deed::Task(How::Rules), now).unwrap();
    let after = seen(&studio, &id);
    assert_eq!((after.fires[0].earlier, after.fires[0].due_at_ms), (5, at + 5 * DAY));
    assert_eq!(after.next_due_ms, Some(at + 6 * DAY));
    assert_eq!(studio.count("tasks"), 1);
}

#[test]
fn a_workflow_is_only_proposed_and_can_be_approved_once() {
    let studio = Studio::new();
    let (workflow, plan) = workflow(&studio);
    let work = Planned::Workflow { id: workflow.clone(), values: Vec::new() };
    let id = add(&studio, &work, &Timing::parse("once 2100-01-01 09:00 UTC").unwrap());
    let schedule = seen(&studio, &id);
    assert_eq!(schedule.title, "Baca laporan");
    let at = schedule.next_due_ms.unwrap();
    let done = studio.ws.fire(&schedule, due(&schedule, at), &Deed::Flow { plan: &plan, epoch: 3 }, at);
    assert_eq!(done.unwrap(), FireOutcome::Proposed);
    let after = seen(&studio, &id);
    assert_eq!((after.state, after.next_due_ms), (ScheduleState::Ended, None));
    let flow = studio.ws.flow(after.fires[0].flow_id.as_deref().unwrap()).unwrap().unwrap();
    assert_eq!((flow.status, flow.steps.len()), (FlowStatus::PendingApproval, 1));
    assert!(flow.is_scheduled, "yang menyetujui harus tahu asalnya");
    assert_eq!(studio.count("approval_requests"), 0, "belum ada persetujuan sebelum orang membukanya");
    assert!(studio.ws.is_schedule_waiting(&after).unwrap());
    // Usulan yang dibatalkan tidak lagi menahan jadwalnya.
    studio.ws.cancel_flow(&studio.at(at - T0 + 1), &flow.id).unwrap();
    assert!(!studio.ws.is_schedule_waiting(&after).unwrap());
}

/// Bila yang dibuatnya ditolak, saatnya belum terpakai dan tidak ada yang tertinggal.
#[test]
fn a_refused_deed_leaves_nothing_behind() {
    let studio = Studio::new();
    let id = add(&studio, &report(&studio, Template::General), &daily());
    let schedule = seen(&studio, &id);
    let at = schedule.next_due_ms.unwrap();
    // Pekerjaan model tidak bisa dikerjakan aturan.
    let wrong = studio.ws.fire(&schedule, due(&schedule, at), &Deed::Task(How::Rules), at);
    assert!(refused(wrong));
    let cloud = How::Cloud {
        profile_id: "x",
        profile_version: 1,
        limits: Limits { input_tokens: 1, output_tokens: 1, model_calls: 1 },
        run_id: "x",
        digest: "x",
    };
    assert!(studio.ws.fire(&schedule, due(&schedule, at), &Deed::Task(cloud), at).is_err());
    assert_eq!((studio.count("tasks"), studio.count("schedule_fires")), (0, 0));
    assert_eq!(seen(&studio, &id).next_due_ms, Some(at));
    // Tanpa model lokal, tugasnya menunggu dimulai orang.
    let drafted = studio.ws.fire(&schedule, due(&schedule, at), &Deed::Draft("no_local_model"), at);
    assert_eq!(drafted.unwrap(), FireOutcome::Drafted);
    let task = seen(&studio, &id).fires[0].task_id.clone().unwrap();
    assert_eq!(studio.seen(&task).status, TaskStatus::Ready);
}

#[test]
fn pausing_changing_and_removing_follow_the_version() {
    let studio = Studio::new();
    let id = add(&studio, &report(&studio, Template::Checklist), &daily());
    let at = seen(&studio, &id).next_due_ms.unwrap();
    let me = studio.at(1);
    studio.ws.pause_schedule(&me, &id, 1).unwrap();
    let paused = seen(&studio, &id);
    assert_eq!((paused.state, paused.next_due_ms), (ScheduleState::Paused, None));
    assert!(studio.ws.due_schedules(&studio.owner.id, at + DAY).unwrap().is_empty());
    assert!(refused(studio.ws.pause_schedule(&me, &id, 1)), "versi lama");
    // Saat yang lewat selama dijeda tidak disusulkan.
    studio.ws.resume_schedule(&studio.at(at - T0 + HOUR), &id, 2).unwrap();
    assert_eq!(seen(&studio, &id).next_due_ms, Some(at + DAY));

    let weekly = Timing::parse("weekly 1,3 07:30 Asia/Jakarta").unwrap();
    let work = report(&studio, Template::Checklist);
    let new = NewSchedule { project_id: &studio.project, work: &work, timing: &weekly, catches_up: false };
    studio.ws.change_schedule(&me, &id, 3, &new).unwrap();
    let changed = seen(&studio, &id);
    assert_eq!((changed.timing(), changed.catches_up), (Some(weekly), false));

    studio.ws.remove_schedule(&me, &id, 4).unwrap();
    assert!(studio.ws.schedules().unwrap().is_empty());
    let left: String = studio
        .ws
        .connection()
        .query_row("SELECT title || work_json FROM schedules", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, "{}");
}

#[test]
fn a_schedule_that_can_never_fire_is_refused() {
    let studio = Studio::new();
    let past = Timing::parse("once 2020-01-01 09:00 UTC").unwrap();
    let make = |project_id: &str, work: &Planned, timing: &Timing| {
        let new = NewSchedule { project_id, work, timing, catches_up: true };
        studio.ws.create_schedule(&studio.at(0), &new, &new_id())
    };
    let work = report(&studio, Template::Checklist);
    assert!(matches!(make(&studio.project, &work, &past), Err(StoreError::NeverDue)));
    let other = studio.ws.create_project(&studio.at(0), "Lain", &new_id()).unwrap();
    let (workflow, _) = workflow(&studio);
    let work = Planned::Workflow { id: workflow, values: Vec::new() };
    assert!(matches!(make(&other, &work, &daily()), Err(StoreError::Missing)), "workflow proyek lain");
    // Permintaan yang sama tidak membuat dua jadwal.
    let key = new_id();
    let new = NewSchedule { project_id: &studio.project, work: &work, timing: &daily(), catches_up: true };
    let id = studio.ws.create_schedule(&studio.at(0), &new, &key).unwrap();
    assert_eq!(studio.ws.create_schedule(&studio.at(1), &new, &key).unwrap(), id);
}

/// Hanya jadwal milik orang yang sedang masuk yang menyala, dan tidak ada yang menyala di proyek yang diarsipkan.
#[test]
fn a_schedule_waits_for_its_owner_and_its_project() {
    let studio = Studio::new();
    let id = add(&studio, &report(&studio, Template::Checklist), &daily());
    let at = seen(&studio, &id).next_due_ms.unwrap();
    let other = studio.member("rekan", "operator");
    assert!(studio.ws.due_schedules(&other.id, at).unwrap().is_empty());
    studio.ws.archive_project(&studio.at(1), &studio.project, 1).unwrap();
    assert!(studio.ws.due_schedules(&studio.owner.id, at).unwrap().is_empty());
    studio.ws.delete_project(&studio.at(2), &studio.project, 2, "Kampanye").unwrap();
    assert!(studio.ws.schedules().unwrap().is_empty());
    let left: String = studio
        .ws
        .connection()
        .query_row("SELECT state || title || work_json FROM schedules", [], |row| row.get(0))
        .unwrap();
    assert_eq!(left, "removed{}");
}

/// Riwayat lama dibuang, kecuali saat terakhir yang menahan pengulangan.
#[test]
fn old_history_goes_but_the_last_moment_stays() {
    let studio = Studio::new();
    let id = add(&studio, &report(&studio, Template::Checklist), &daily());
    let mut now = seen(&studio, &id).next_due_ms.unwrap();
    for _ in 0..3 {
        let schedule = seen(&studio, &id);
        studio
            .ws
            .fire(&schedule, due(&schedule, now), &Deed::Nothing(FireOutcome::Missed, "late"), now)
            .unwrap();
        now += DAY;
    }
    studio.ws.purge_records(now + 400 * DAY).unwrap();
    let left = seen(&studio, &id).fires;
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].due_at_ms, now - DAY);
}

// Tugas yang mulai sendiri

fn following<'a>(draft: TaskDraft<'a>) -> TaskDraft<'a> {
    TaskDraft { terms: Terms { starts_itself: true, ..Terms::default() }, ..draft }
}

#[test]
fn a_task_follows_only_after_every_prerequisite_is_approved() {
    let studio = Studio::new();
    let brief = [studio.task("Brief", Template::Brief, &[])];
    let next = following(studio.draft("Periksa", Template::Checklist, &brief));
    let next = studio.ws.create_task(&studio.at(1), &studio.project, &next, &new_id()).unwrap();
    let manual = studio.task("Manual", Template::Checklist, &brief);
    let ready = || studio.ws.followers(&studio.owner.id).unwrap();
    assert!(ready().is_empty(), "prasyaratnya belum dikerjakan");
    let run = studio.start(&brief[0], 2);
    studio.work(3, None);
    assert!(ready().is_empty(), "prasyaratnya belum disetujui");
    studio.review(&brief[0], &run, Decision::Approved);
    let found = ready();
    assert_eq!(found.len(), 1);
    assert_eq!((found[0].task_id.as_str(), found[0].template), (next.as_str(), Template::Checklist));
    let other = studio.member("rekan", "operator");
    assert!(studio.ws.followers(&other.id).unwrap().is_empty(), "izinnya milik orang lain");

    studio.ws.follow_task(&found[0], &How::Rules, T0 + 60).unwrap();
    assert!(ready().is_empty());
    assert_eq!(studio.seen(&next).status, TaskStatus::Queued);
    assert_eq!(studio.seen(&manual).status, TaskStatus::Ready);
    // Yang dibatalkan orang tidak dimulai lagi.
    let started = studio.ws.task_detail(&next).unwrap().runs[0].id.clone();
    studio.ws.cancel_run(&studio.at(70), &started).unwrap();
    assert_eq!(studio.seen(&next).status, TaskStatus::Ready);
    assert!(ready().is_empty());
}

#[test]
fn a_task_without_a_prerequisite_never_starts_itself() {
    let studio = Studio::new();
    let alone = following(studio.draft("Sendiri", Template::Checklist, &[]));
    studio.ws.create_task(&studio.at(1), &studio.project, &alone, &new_id()).unwrap();
    assert!(studio.ws.followers(&studio.owner.id).unwrap().is_empty());
}

#[test]
fn a_task_keeps_its_deadline_priority_and_permission() {
    let studio = Studio::new();
    let brief = [studio.task("Brief", Template::Brief, &[])];
    let plain = studio.draft("Periksa", Template::Checklist, &brief);
    let terms = Terms { starts_itself: true, due_on: Some("2026-12-31"), priority: Priority::High };
    let draft = TaskDraft { terms, ..plain };
    let id = studio.ws.create_task(&studio.at(1), &studio.project, &draft, &new_id()).unwrap();
    let task = studio.seen(&id);
    assert_eq!((task.starts_itself, task.priority), (true, Priority::High));
    assert_eq!(task.due_on.as_deref(), Some("2026-12-31"));
    // Perubahan oleh orang lain memindahkan izinnya, dan mematikannya mencabutnya.
    studio.ws.update_task(&studio.at(2), &id, 1, &plain).unwrap();
    let task = studio.seen(&id);
    assert_eq!((task.starts_itself, task.due_on, task.priority), (false, None, Priority::Normal));
    for due_on in ["31-12-2026", "2026-02-30", ""] {
        let wrong = TaskDraft { terms: Terms { due_on: Some(due_on), ..Terms::default() }, ..plain };
        let refused = studio.ws.create_task(&studio.at(3), &studio.project, &wrong, &new_id());
        assert!(matches!(refused, Err(StoreError::InvalidText)), "{due_on}");
    }
}
