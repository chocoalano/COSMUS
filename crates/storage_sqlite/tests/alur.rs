//! Alur satu tugas dari chat: planner, pelaksana, QA, lalu orangnya. Aturannya ditegakkan di database, bukan hanya oleh
//! yang memanggilnya. `docs/06-security.md` bagian "Alur tim".

mod common;

use common::{Studio, T0};
use cosmus_domain::{
    new_id,
    work::{Decision, RunStatus, TaskStatus, Template},
};
use cosmus_storage_sqlite::{Finish, Job, NewProof, StoreError};
use cosmus_telegram_bridge::{Bot, Sender};

const HERE: NewProof<'static> = NewProof { method: "os_local_auth", age_ms: 0 };
const RAKA: usize = 0;
const NARA: usize = 1;
const SARI: usize = 2;

/// Satu tugas dari chat yang mengelola tim, sudah dibagi oleh planner.
struct Line {
    studio: Studio,
    task: String,
}

impl Line {
    /// `told` adalah agen yang disebut perintahnya.
    fn new(told: usize) -> Self {
        let studio = Studio::new();
        let (ws, by) = (&studio.ws, studio.at(0));
        let bot = Bot { id: 1, name: "contoh_bot".into() };
        ws.connect_bot(&by, &new_id(), &bot, "telegram/1").unwrap();
        let person = Sender { user_id: 5_550_001, name: "Ani".into(), username: None };
        ws.pair_chat(&by, &ws.bot().unwrap().unwrap().id, &person, &HERE).unwrap();
        ws.allow_team(&by, &ws.bot().unwrap().unwrap().chat.unwrap().id, &HERE).unwrap();
        let mut draft = studio.draft("Tulis naskah", Template::General, &[]);
        draft.agent_id = Some(&studio.agents[told]);
        let task = ws.create_task(&studio.at(1), &studio.project, &draft, &new_id()).unwrap();
        ws.staff_task(&studio.at(1), &task).unwrap();
        Self { studio, task }
    }

    fn sql(&self, sql: &str) -> rusqlite::Result<()> {
        self.studio.ws.connection().execute_batch(sql)
    }

    fn reason(&self) -> String {
        let last = "SELECT payload_json ->> '$.reason' FROM event_journal WHERE subject_id = ?1 \
                    AND event_type = 'task.status_changed' ORDER BY sequence DESC LIMIT 1";
        self.studio.ws.connection().query_row(last, [&self.task], |row| row.get(0)).unwrap()
    }

    /// Mengerjakan tahap berikutnya dengan jawaban ini. `None` berarti gagal.
    fn step(&self, after: i64, answer: Option<&str>) -> Job {
        let run = self.studio.start(&self.task, after);
        let job = self.studio.ws.claim_run(T0 + after).unwrap().unwrap();
        assert_eq!(job.run_id, run);
        let finish = match answer {
            Some(text) => Finish::Succeeded { text },
            None => Finish::Failed { code: "MODEL_FAILED", partial: None },
        };
        self.studio.ws.finish_run(&run, finish, T0 + after).unwrap();
        job
    }

    /// Status dan alasan terakhir tugasnya.
    fn now(&self) -> (TaskStatus, String) {
        (self.studio.seen(&self.task).status, self.reason())
    }

    fn at(&self, status: TaskStatus, reason: &str) {
        assert_eq!(self.now(), (status, reason.to_owned()));
    }
}

#[test]
fn the_planner_names_a_worker_and_a_checker_that_differ() {
    for told in [RAKA, NARA, SARI] {
        let line = Line::new(told);
        let agents = &line.studio.agents;
        assert_eq!(line.studio.seen(&line.task).agent_id.as_ref(), Some(&agents[NARA]), "{told}");
        let plan = "SELECT planner_id || checker_id || coalesce(told_id, '') FROM crew_tasks";
        let plan: String = line.studio.ws.connection().query_row(plan, [], |row| row.get(0)).unwrap();
        let told = if told == RAKA { "" } else { agents[told].as_str() };
        assert_eq!(plan, format!("{}{}{told}", agents[RAKA], agents[SARI]));
        line.studio.ws.staff_task(&line.studio.at(2), &line.task).unwrap();
        assert_eq!(line.studio.count("crew_tasks"), 1);
    }
}

#[test]
fn a_result_reaches_the_person_only_after_its_check() {
    let line = Line::new(RAKA);
    let work = line.step(2, Some("Naskah pertama."));
    assert!(!work.is_check && work.agent_name == "Nara");
    line.at(TaskStatus::Ready, "work.handed");
    let check = line.step(3, Some("LAYAK"));
    assert!(check.is_check && check.agent_name == "Sari" && check.revision.is_none());
    assert!(check.inputs.iter().any(|input| input.text == "Naskah pertama."), "{:?}", check.inputs);
    line.at(TaskStatus::Review, "check.passed");
    let checked = line.studio.ws.checked(&work.run_id).unwrap().unwrap();
    assert!(checked.is_good && checked.by.as_deref() == Some("Sari") && checked.notes.is_empty());

    // Yang diputuskan orangnya adalah kerjanya, tidak pernah pemeriksaannya.
    let version = line.studio.seen(&line.task).version;
    let review = |run| cosmus_storage_sqlite::NewReview {
        run_id: run,
        expected_version: version,
        decision: Decision::Approved,
        note: "",
    };
    assert!(line.studio.ws.review(&line.studio.at(4), &review(&check.run_id)).is_err());
    line.studio.ws.review(&line.studio.at(4), &review(&work.run_id)).unwrap();
    let earned: String = line
        .studio
        .ws
        .connection()
        .query_row("SELECT group_concat(agent_id) FROM xp_events", [], |row| row.get(0))
        .unwrap();
    assert_eq!(earned, line.studio.agents[NARA], "XP hanya untuk yang mengerjakan");
}

#[test]
fn the_checker_returns_work_once_per_round() {
    let line = Line::new(NARA);
    line.step(2, Some("Totalnya 41."));
    line.step(3, Some("PERBAIKI: totalnya 40"));
    line.at(TaskStatus::Ready, "check.returned");
    let fix = line.step(4, Some("Totalnya 42."));
    let revision = fix.revision.expect("perbaikannya membawa catatan pemeriksa");
    assert!(!fix.is_check && fix.agent_name == "Nara");
    assert_eq!((revision.note.as_str(), revision.result.as_str()), ("totalnya 40", "Totalnya 41."));
    line.step(5, Some("PERBAIKI: masih bukan 40"));
    line.at(TaskStatus::Review, "check.noted");
    let checked = line.studio.ws.checked(&fix.run_id).unwrap().unwrap();
    assert!(!checked.is_good && checked.notes == "masih bukan 40");

    // Catatan orangnya memulai putaran baru, dengan satu perbaikan lagi.
    line.studio.review(&line.task, &fix.run_id, Decision::RevisionRequested);
    line.step(60, Some("Totalnya 39."));
    line.at(TaskStatus::Ready, "work.handed");
    line.step(61, Some("PERBAIKI: totalnya 40"));
    line.at(TaskStatus::Ready, "check.returned");
}

#[test]
fn a_check_that_fails_never_holds_the_work_back() {
    let line = Line::new(RAKA);
    let work = line.step(2, Some("Naskah."));
    line.step(3, None);
    line.at(TaskStatus::Review, "check.failed");
    assert_eq!(line.studio.ws.checked(&work.run_id).unwrap().unwrap().by, None);

    let line = Line::new(RAKA);
    line.step(2, Some("Naskah."));
    assert!(line.studio.ws.skip_check(&line.studio.at(3), &line.task).unwrap());
    line.at(TaskStatus::Review, "check.skipped");
    assert!(!line.studio.ws.skip_check(&line.studio.at(4), &line.task).unwrap());

    // Perbaikan yang gagal tidak membuang hasil yang sudah ada.
    let line = Line::new(RAKA);
    line.step(2, Some("Naskah."));
    line.step(3, Some("PERBAIKI: tambah harga"));
    line.step(4, None);
    line.at(TaskStatus::Review, "check.kept");
}

#[test]
fn a_question_to_the_person_is_not_checked() {
    let line = Line::new(RAKA);
    line.step(2, Some("BELUM BISA: harganya belum ada."));
    assert_eq!(line.studio.seen(&line.task).status, TaskStatus::Review);
    assert!(!line.studio.ws.skip_check(&line.studio.at(3), &line.task).unwrap());
}

#[test]
fn the_database_itself_keeps_the_order() {
    let line = Line::new(RAKA);
    let skipped = format!("UPDATE tasks SET status = 'review' WHERE id = '{}'", line.task);
    assert!(line.sql(&skipped).is_err(), "belum ada hasil kerjanya");
    let work = line.step(2, Some("Naskah."));
    let run = line.studio.start(&line.task, 3);
    assert_eq!(line.studio.count("check_runs"), 1);

    let refuse = |sql: &str, why: &str| {
        let refused = line.sql(sql).unwrap_err().to_string();
        assert!(refused.contains(why), "{sql}: {refused}");
    };
    refuse("UPDATE check_runs SET outcome = 'good'", "a verdict is given once");
    refuse("UPDATE crew_tasks SET checker_id = planner_id", "a plan for a task is final");
    let look = |run: &str, work: &str| {
        format!("INSERT INTO check_runs (run_id, work_run_id) VALUES ('{run}', '{work}')")
    };
    line.sql("DELETE FROM check_runs").unwrap();
    refuse(&look(&work.run_id, &run), "a check looks at finished work of someone else");
    refuse(&look(&work.run_id, &work.run_id), "a check looks at finished work of someone else");
    line.sql(&look(&run, &work.run_id)).unwrap();
}

/// Tugas yang tidak dari chat, dan chat yang tidak mengelola tim, tetap dikerjakan satu agen.
#[test]
fn a_task_without_a_plan_goes_straight_to_the_person() {
    let studio = Studio::new();
    let task = studio.task("Tulis naskah", Template::General, &[]);
    studio.ws.staff_task(&studio.at(1), &task).unwrap();
    assert_eq!(studio.count("crew_tasks"), 0, "belum ada chat yang mengelola tim");
    studio.start(&task, 2);
    let run = studio.ws.claim_run(T0 + 2).unwrap().unwrap().run_id;
    studio.ws.finish_run(&run, Finish::Succeeded { text: "Naskah." }, T0 + 2).unwrap();
    assert_eq!(studio.seen(&task).status, TaskStatus::Review);
    assert_eq!(studio.ws.checked(&run).unwrap(), None);
    let detail = studio.ws.task_detail(&task).unwrap();
    assert!(detail.runs.iter().all(|run| run.status == RunStatus::Succeeded && !run.is_check));
    assert!(matches!(studio.ws.skip_check(&studio.at(3), "tidak-ada"), Err(StoreError::Missing)));
}
