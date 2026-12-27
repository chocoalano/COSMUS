//! Usulan workflow dari model: bahannya, asalnya, dan penyimpanannya. AC-17, AC-18, AC-33.

mod common;

use common::{Studio, T0};
use cosmus_approval::{
    Action, App, Control, ControlKind, Digest, Mark, Pane, Place, Plan, Signer, Step, Target, Way,
};
use cosmus_domain::{
    automation::{ActionKey, Author, Platform, WorkflowState},
    new_id,
    work::{RunStatus, TaskStatus, Template},
};
use cosmus_storage_sqlite::{Finish, InputKind, NewProof, Sight, StoreError};

const HERE: NewProof<'static> = NewProof { method: "os_local_auth", age_ms: 0 };
const DEFINITION: &str = r#"{"schema":1}"#;

fn app(id: &str) -> App {
    App { platform: Platform::MacOs, id: id.into(), signer: Signer::Team("ABCDE12345".into()) }
}

fn granted(studio: &Studio, id: &str, allowed: &[ActionKey]) -> Result<String, StoreError> {
    let target = studio.ws.add_target(&studio.at(0), &app(id), "Editor kerja").unwrap();
    studio.ws.enable_target(&studio.at(0), &target, 1, allowed, &HERE).map(|()| target)
}

fn sight(target_id: &str) -> Sight<'_> {
    Sight { target_id, offer: r#"{"daftar":1}"#, material: "[1] tombol \"Kirim\"" }
}

fn planned(studio: &Studio, target: &str) -> String {
    let draft = studio.draft("Catat rapat", Template::General, &[]);
    studio.ws.create_plan_task(&studio.at(1), &studio.project, &draft, &sight(target), &new_id()).unwrap()
}

#[test]
fn the_model_gets_the_list_as_material_and_nothing_runs_by_itself() {
    let studio = Studio::new();
    let target = granted(&studio, "com.contoh.editor", ActionKey::PLANNABLE).unwrap();
    let task = planned(&studio, &target);
    assert_eq!(studio.seen(&task).status, TaskStatus::Ready);
    assert_eq!((studio.count("task_runs"), studio.count("model_calls")), (0, 0));

    studio.start(&task, 2);
    let job = studio.work(3, Some((1, 1)));
    let [input] = &job.inputs[..] else { panic!("satu bahan") };
    assert_eq!((input.label.as_str(), input.kind), ("Editor kerja", InputKind::Sight));
    assert_eq!(input.text, "[1] tombol \"Kirim\"");
    assert!(!job.instructions.contains("Kirim"), "bahan tidak bercampur dengan perintah");
    assert_eq!(studio.ws.task_detail(&task).unwrap().sight.unwrap().app, "Editor kerja");

    let plain = studio.task("Biasa", Template::General, &[]);
    assert_eq!(studio.ws.task_detail(&plain).unwrap().sight, None);
}

#[test]
fn an_app_that_is_not_allowed_cannot_be_planned_for() {
    let studio = Studio::new();
    let off = studio.ws.add_target(&studio.at(0), &app("com.contoh.mati"), "Mati").unwrap();
    let on = granted(&studio, "com.contoh.editor", ActionKey::PLANNABLE).unwrap();
    let plan = |target: &str, template| {
        let draft = studio.draft("Catat", template, &[]);
        let key = new_id();
        studio.ws.create_plan_task(&studio.at(1), &studio.project, &draft, &sight(target), &key)
    };
    assert!(matches!(plan(&off, Template::General), Err(StoreError::InvalidState)));
    assert!(matches!(plan("tidak-ada", Template::General), Err(StoreError::Missing)));
    assert!(matches!(plan(&on, Template::Checklist), Err(StoreError::InvalidState)));
    assert_eq!((studio.count("tasks"), studio.count("plan_offers")), (0, 0));
}

#[test]
fn a_suggestion_becomes_one_workflow_that_still_waits_for_a_person() {
    let studio = Studio::new();
    let target = granted(&studio, "com.contoh.editor", ActionKey::PLANNABLE).unwrap();
    let task = planned(&studio, &target);
    let run = studio.start(&task, 2);
    let accept = |after: i64| studio.ws.accept_suggestion(&studio.at(after), &run, DEFINITION);
    assert!(matches!(studio.ws.suggestion(&run), Err(StoreError::Missing)), "belum selesai");
    assert!(matches!(accept(2), Err(StoreError::Missing)));
    studio.work(3, Some((1, 1)));

    let suggestion = studio.ws.suggestion(&run).unwrap();
    assert_eq!((suggestion.answer.as_str(), suggestion.title.as_str()), ("Hasil kerja.", "Catat rapat"));
    assert_eq!(suggestion.offer, r#"{"daftar":1}"#);

    let workflow = accept(4).unwrap();
    assert_eq!(accept(5).unwrap(), workflow, "ditekan dua kali");
    let known = studio.ws.workflows().unwrap();
    let [seen] = &known[..] else { panic!("satu workflow") };
    assert_eq!(
        (seen.id.as_str(), seen.state, &seen.active),
        (workflow.as_str(), WorkflowState::Draft, &None)
    );
    let latest = seen.latest.as_ref().unwrap();
    assert_eq!((latest.author, latest.is_reviewed), (Some(Author::ModelSuggestion), false));
    assert_eq!(studio.count("workflow_runs"), 0);
    let detail = studio.ws.task_detail(&task).unwrap();
    assert_eq!(detail.runs[0].workflow_id.as_deref(), Some(workflow.as_str()));
}

#[test]
fn only_a_finished_planning_run_can_become_a_workflow() {
    let studio = Studio::new();
    let plain = studio.task("Biasa", Template::General, &[]);
    let run = studio.start(&plain, 2);
    studio.work(3, Some((1, 1)));
    assert!(matches!(studio.ws.accept_suggestion(&studio.at(4), &run, DEFINITION), Err(StoreError::Missing)));

    let target = granted(&studio, "com.contoh.editor", ActionKey::PLANNABLE).unwrap();
    let task = planned(&studio, &target);
    let run = studio.start(&task, 5);
    studio.ws.claim_run(T0 + 6).unwrap().unwrap();
    studio.ws.finish_run(&run, Finish::Failed { code: "PROVIDER_ERROR", partial: None }, T0 + 7).unwrap();
    assert_eq!(studio.ws.task_detail(&task).unwrap().runs[0].status, RunStatus::Failed);
    assert!(matches!(studio.ws.accept_suggestion(&studio.at(8), &run, DEFINITION), Err(StoreError::Missing)));
    assert_eq!(studio.count("automation_workflows"), 0);
}

/// T84: database ikut mencatat bahwa langkahnya lewat layar, dan menolak kelas yang lebih ringan.
#[test]
fn steps_through_the_screen_are_stored_as_such() {
    let studio = Studio::new();
    let ws = &studio.ws;
    let target = granted(&studio, "com.contoh.editor", ActionKey::PLANNABLE).unwrap();
    let workflow = ws.create_workflow(&studio.at(0), &studio.project, "Layar", &new_id()).unwrap();
    let version = ws.save_workflow_version(&studio.at(0), &workflow, 1, DEFINITION).unwrap();
    ws.activate_workflow(&studio.at(0), &workflow, 2, &version).unwrap();
    let mark = Mark { text: "Tulis pesan".into(), window: None };
    let control = Control {
        kind: ControlKind::TextArea,
        identifier: None,
        label: Some("Isi".into()),
        window: None,
        origin: None,
    };
    let target =
        Target { id: target, name: "Editor kerja".into(), app: app("com.contoh.editor"), grant_version: 2 };
    let actions = [
        Action::Read { control },
        Action::ScreenRead { window: None },
        Action::ScreenType { mark: mark.clone(), place: Place::On, value: "Halo".into() },
        Action::ScreenPress { mark, expect: None },
        Action::ScreenScroll { window: None, pane: Pane::Right, way: Way::Up, pages: 5 },
        Action::ScreenTour {
            window: None,
            names: vec!["Tim Gudang".into(), "Tim Toko".into()],
            way: Way::Up,
            pages: 3,
        },
    ];
    let steps =
        actions.map(|action| Step { target: target.clone(), action, wait_s: None, taken: None }).to_vec();
    let definition_digest = Digest::of_text(DEFINITION).to_string();
    let plan = Plan { version_id: version, definition_digest, steps, part: None };
    ws.request_flow(&studio.at(1), &plan, 1, &new_id()).unwrap();
    let mut rows = ws
        .connection()
        .prepare("SELECT surface, action_key, risk FROM workflow_step_runs ORDER BY ordinal")
        .unwrap();
    let rows: Vec<[String; 3]> = rows
        .query_map([], |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?]))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(
        rows,
        [
            ["ui", "ui.read", "read_only"],
            ["screen", "ui.read", "read_only"],
            ["screen", "ui.set_text", "external_send"],
            ["screen", "ui.invoke", "external_send"],
            ["ui", "ui.read", "ui_write"],
            ["ui", "ui.read", "external_send"],
        ]
    );
}

#[test]
fn a_browser_may_be_seen_but_never_clicked() {
    let studio = Studio::new();
    granted(&studio, "com.google.Chrome", ActionKey::READING).unwrap();
    let clicking = [ActionKey::ScreenRead, ActionKey::ScreenPress];
    assert!(granted(&studio, "org.mozilla.firefox", &clicking).is_err());
}
