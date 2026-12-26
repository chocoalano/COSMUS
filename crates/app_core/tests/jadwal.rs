//! Pekerjaan yang dimulai COSMUS sendiri selama pengguna pergi. AC-43.

mod alat;

use std::time::Duration;

use alat::{
    Desk, Device, code,
    layar::{control, editor},
    lokal::Rig,
};
use cosmus_app_core::{
    Board, Confirmation, Definition, FireOutcome, Planned, PlannedTask, Repeat, Schedule, ScheduleState,
    StepDraft, TaskDraft, Terms, Timing, View, new_id,
};
use cosmus_approval::{Action, ControlKind};
use cosmus_domain::{
    automation::{ActionKey, FlowStatus},
    work::{Decision, TaskStatus, Template},
};
use cosmus_presence::{Act, Proof, Purpose};
use cosmus_sso_client::Clock;

const MINUTE: i64 = 60_000;
const HOUR: i64 = 60 * MINUTE;
const DAY: i64 = 24 * HOUR;

fn proof(act: impl Into<Act>) -> Confirmation {
    Confirmation::Os(Proof::for_test(act, Duration::ZERO))
}

fn now(desk: &Desk) -> i64 {
    desk.device.clock.wall_ms()
}

/// Setiap hari, dua sampai tiga menit dari sekarang.
fn soon(desk: &Desk) -> Timing {
    let minute = (now(desk) / MINUTE + 3) % 1_440;
    let (hour, minute) = (i8::try_from(minute / 60).unwrap(), i8::try_from(minute % 60).unwrap());
    Timing::new(Repeat::Daily, hour, minute, "UTC").unwrap()
}

fn check(desk: &Desk, template: Template) -> Planned {
    Planned::Task(PlannedTask {
        title: "Laporan harian".into(),
        instructions: "cari: harga".into(),
        agent_id: Some(desk.device.app.opened().unwrap().unwrap().office.agents[0].id.clone()),
        template,
        sources: Vec::new(),
    })
}

fn plan(desk: &Desk, work: &Planned, catches_up: bool) -> String {
    let project = desk.board().view.project_id.clone().unwrap();
    desk.device.app.create_schedule(&project, work, &soon(desk), catches_up, &new_id()).unwrap()
}

fn stored(desk: &Desk) -> Schedule {
    desk.storage().schedules().unwrap().remove(0)
}

/// Menunggu tanpa membaca layar, karena layarnya bisa sedang terkunci.
async fn fired(desk: &Desk, times: usize) -> Schedule {
    for _ in 0..1_000 {
        let schedule = stored(desk);
        if schedule.fires.len() >= times {
            return schedule;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("tidak pernah menyala: {:?}", stored(desk));
}

fn count(desk: &Desk, sql: &str) -> i64 {
    desk.storage().connection().query_row(sql, [], |row| row.get(0)).unwrap()
}

async fn until(desk: &Desk, sql: &str, wanted: i64) {
    for _ in 0..1_000 {
        if count(desk, sql) == wanted {
            return;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    panic!("{sql}: {}", count(desk, sql));
}

/// Perangkat tidur selama `ms`. Saat bangun, COSMUS terkunci.
async fn sleep(desk: &Desk, ms: i64) {
    desk.device.clock.step(ms);
    desk.device.app.tick(false);
    assert_eq!(code(desk.device.app.look(View::default())), "APP_LOCKED");
    desk.device.app.verify().await.unwrap();
}

/// Terkunci berarti layarnya tertutup, bukan pekerjaannya berhenti. Satu saat hanya menghasilkan satu tugas.
#[tokio::test]
async fn local_work_happens_on_time_behind_a_locked_screen_and_only_once() {
    let mut desk = Desk::on(Device::new().await).await;
    desk.project();
    plan(&desk, &check(&desk, Template::Checklist), true);
    desk.device.app.lock();
    desk.device.verify_after(4 * MINUTE).await;
    let schedule = fired(&desk, 1).await;
    assert_eq!(schedule.fires[0].outcome, FireOutcome::Started);
    until(&desk, "SELECT count(*) FROM task_runs WHERE status = 'succeeded'", 1).await;
    assert_eq!(code(desk.device.app.look(View::default())), "APP_LOCKED", "layarnya tetap tertutup");

    desk.restart();
    desk.device.unlock();
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(count(&desk, "SELECT count(*) FROM tasks"), 1);
    let board = desk.board();
    assert_eq!(board.tasks[0].status, TaskStatus::Review, "hasilnya menunggu orang");
    assert_eq!(board.schedules[0].fires.len(), 1);
}

/// Workflow terjadwal berhenti di usulan. Tidak ada persetujuan dan tidak ada efek sampai orangnya kembali.
#[tokio::test]
async fn a_scheduled_workflow_waits_in_the_approval_queue() {
    let desk = Desk::on(Device::new().await).await;
    desk.project();
    let workflow = automation(&desk).await;
    let work = Planned::Workflow { id: workflow, values: Vec::new() };
    plan(&desk, &work, true);
    desk.device.app.lock();
    desk.device.verify_after(4 * MINUTE).await;
    let schedule = fired(&desk, 1).await;
    assert_eq!(schedule.fires[0].outcome, FireOutcome::Proposed);
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(desk.device.screen.effects().is_empty(), "{:?}", desk.device.screen.effects());
    assert_eq!(count(&desk, "SELECT count(*) FROM approval_requests"), 0);

    desk.device.unlock();
    let board = desk.until(|board| !board.flows.is_empty()).await;
    assert_eq!(board.flows[0].status, FlowStatus::PendingApproval);
    // Usulannya diputuskan lewat jalur yang sama dengan run lain, sesudah otomasinya dilepas orangnya.
    let app = &desk.device.app;
    app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
    let ask = app.ask_approval(&board.flows[0].id).unwrap();
    app.decide(&ask, true, ask.proof.clone().map(proof)).unwrap();
    desk.until(|board| board.flows[0].status == FlowStatus::Succeeded).await;
}

async fn automation(desk: &Desk) -> String {
    let app = &desk.device.app;
    app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
    let target = app.register_app(&editor().id).await.unwrap();
    let act = Act::on(Purpose::GrantTarget, &target);
    app.enable_target(&target, 1, ActionKey::PLANNABLE, proof(act)).await.unwrap();
    let step = StepDraft {
        target_id: target,
        action: Action::Read { control: control(ControlKind::TextArea, "Isi") },
        wait_s: None,
        ask: None,
    };
    let project = desk.board().projects[0].id.clone();
    let id = app.create_workflow(&project, "Baca laporan", &new_id()).unwrap();
    let version = app.save_workflow(&id, 1, &Definition::new(vec![step])).unwrap();
    app.activate_workflow(&id, 2, &version).unwrap();
    id
}

/// Usulan yang belum dijawab menahan yang berikutnya, dan penghentian oleh orang menahan semuanya.
#[tokio::test]
async fn proposals_do_not_pile_up_and_a_stop_is_respected() {
    let desk = Desk::on(Device::new().await).await;
    desk.project();
    let workflow = automation(&desk).await;
    plan(&desk, &Planned::Workflow { id: workflow, values: Vec::new() }, true);
    desk.device.verify_after(4 * MINUTE).await;
    fired(&desk, 1).await;
    sleep(&desk, DAY).await;
    let schedule = fired(&desk, 2).await;
    let last = &schedule.fires[0];
    assert_eq!((last.outcome, last.code.as_deref()), (FireOutcome::Skipped, Some("still_waiting")));
    assert_eq!(count(&desk, "SELECT count(*) FROM workflow_runs"), 1);

    desk.device.unlock();
    desk.device.app.stop_automation().unwrap();
    sleep(&desk, DAY).await;
    let schedule = fired(&desk, 3).await;
    let last = &schedule.fires[0];
    assert_eq!((last.outcome, last.code.as_deref()), (FireOutcome::Skipped, Some("stopped")));
}

/// Lima hari tidur menghasilkan satu tugas. Tanpa menyusul, yang terlambat hanya dicatat.
#[tokio::test]
async fn waking_up_catches_up_once_or_not_at_all() {
    for (catches_up, outcome, tasks) in [(true, FireOutcome::Started, 1), (false, FireOutcome::Missed, 0)] {
        let desk = Desk::on(Device::new().await).await;
        desk.project();
        plan(&desk, &check(&desk, Template::Checklist), catches_up);
        let first = stored(&desk).next_due_ms.unwrap();
        sleep(&desk, 5 * DAY + 2 * HOUR).await;
        let schedule = fired(&desk, 1).await;
        let fire = &schedule.fires[0];
        assert_eq!((fire.outcome, fire.earlier, fire.due_at_ms), (outcome, 5, first + 5 * DAY));
        assert_eq!(count(&desk, "SELECT count(*) FROM tasks"), tasks);
        assert_eq!(schedule.next_due_ms, Some(first + 6 * DAY));
    }
}

/// Yang terlambat lebih dari sehari tidak disusulkan, karena isinya mungkin sudah tidak berlaku.
#[tokio::test]
async fn a_moment_older_than_a_day_is_only_recorded() {
    let desk = Desk::on(Device::new().await).await;
    desk.project();
    let project = desk.board().view.project_id.clone().unwrap();
    let day = Timing::parse(&format!(
        "once {} 00:00 UTC",
        cosmus_domain::schedule::today(now(&desk) + DAY, "UTC").unwrap()
    ));
    let app = &desk.device.app;
    app.create_schedule(&project, &check(&desk, Template::Checklist), &day.unwrap(), true, &new_id())
        .unwrap();
    sleep(&desk, 3 * DAY).await;
    let schedule = fired(&desk, 1).await;
    assert_eq!((schedule.fires[0].outcome, schedule.state), (FireOutcome::Missed, ScheduleState::Ended));
    assert_eq!(count(&desk, "SELECT count(*) FROM tasks"), 0);
}

/// Tanpa model di perangkat, tugasnya menunggu orang. Tidak pernah dialihkan ke cloud.
#[tokio::test]
async fn a_model_task_without_a_local_model_becomes_a_draft() {
    let desk = Desk::on(Device::with_rig(Rig::default()).await).await;
    desk.project();
    plan(&desk, &check(&desk, Template::General), true);
    desk.device.verify_after(4 * MINUTE).await;
    let schedule = fired(&desk, 1).await;
    let fire = &schedule.fires[0];
    assert_eq!((fire.outcome, fire.code.as_deref()), (FireOutcome::Drafted, Some("no_local_model")));
    assert_eq!(count(&desk, "SELECT count(*) FROM task_runs"), 0);
}

/// Hak pembuatnya diperiksa saat waktunya tiba, bukan hanya saat jadwalnya dibuat.
#[tokio::test]
async fn a_schedule_stops_working_when_its_owner_may_no_longer_do_it() {
    let desk = Desk::on(Device::new().await).await;
    desk.project();
    let id = plan(&desk, &check(&desk, Template::Checklist), true);
    desk.become_role("viewer");
    desk.device.verify_after(4 * MINUTE).await;
    let schedule = fired(&desk, 1).await;
    let fire = &schedule.fires[0];
    assert_eq!((fire.outcome, fire.code.as_deref()), (FireOutcome::Skipped, Some("FORBIDDEN")));
    assert_eq!(count(&desk, "SELECT count(*) FROM tasks"), 0);
    assert_eq!(code(desk.device.app.pause_schedule(&id, 1)), "FORBIDDEN");
}

/// Persetujuan sebuah hasil memulai tugas berikutnya yang boleh dikerjakan di sini.
#[tokio::test]
async fn an_approved_result_starts_the_next_local_task() {
    let desk = Desk::on(Device::new().await).await;
    let project = desk.project();
    let brief = [desk.task(Template::Brief, "Tulis brief.", &[])];
    let agent = desk.device.app.opened().unwrap().unwrap().office.agents[0].id.clone();
    let draft = TaskDraft {
        title: "Periksa",
        instructions: "cari: brief",
        agent_id: Some(&agent),
        template: Template::Checklist,
        waits_for: &brief,
        terms: Terms { starts_itself: true, ..Terms::default() },
    };
    let next = desk.device.app.create_task(&project, &draft, &new_id()).unwrap();
    let run = desk.start(&brief[0], &[]).unwrap();
    desk.until(|_| desk.status(&brief[0]) == TaskStatus::Review).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert_eq!(desk.status(&next), TaskStatus::Ready, "belum disetujui");
    desk.review(&brief[0], &run, Decision::Approved);
    desk.device.app.lock();
    until(&desk, "SELECT count(*) FROM tasks WHERE status = 'review'", 1).await;
    desk.device.unlock();
    assert_eq!(desk.status(&next), TaskStatus::Review);
}

/// Sesi yang berakhir menghentikan jadwalnya juga, sama seperti semua pekerjaan lain.
#[tokio::test]
async fn nothing_fires_after_signing_out() {
    let desk = Desk::on(Device::new().await).await;
    desk.project();
    plan(&desk, &check(&desk, Template::Checklist), true);
    let storage = desk.storage();
    desk.device.app.sign_out().await.unwrap();
    desk.device.clock.step(4 * MINUTE);
    desk.device.app.tick(false);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(storage.schedules().unwrap()[0].fires.is_empty());
}

#[tokio::test]
async fn a_schedule_can_be_paused_changed_and_removed() {
    let desk = Desk::on(Device::new().await).await;
    desk.project();
    let work = check(&desk, Template::Checklist);
    let id = plan(&desk, &work, true);
    let app = &desk.device.app;
    let state = |board: &Board| board.schedules[0].state;
    app.pause_schedule(&id, 1).unwrap();
    assert_eq!(state(&desk.board()), ScheduleState::Paused);
    app.resume_schedule(&id, 2).unwrap();
    let weekly = Timing::parse("weekly 5 16:00 Asia/Jakarta").unwrap();
    app.change_schedule(&id, 3, &work, &weekly, false).unwrap();
    assert_eq!(desk.board().schedules[0].timing(), Some(weekly));
    app.remove_schedule(&id, 4).unwrap();
    assert!(desk.board().schedules.is_empty());
    desk.device.app.lock();
    assert_eq!(code(app.remove_schedule(&id, 5)), "APP_LOCKED", "mengubahnya butuh layar yang terbuka");
}
