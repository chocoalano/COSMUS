//! Laporan dari yang dibaca di aplikasi lain: dibuat sendiri sesudah run-nya selesai, dikerjakan agen yang dipilih, dan
//! tidak pernah keluar dari perangkat tanpa persetujuan. AC-18, AC-21, T107, T111.

mod alat;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use alat::{
    Desk, Device,
    layar::{FakeDesktop, control, editor},
};
use cosmus_ai_gateway::{Counted, InferenceGateway, Model, Reply, Request, Simulator};
use cosmus_app_core::{AppError, Board, Confirmation, NewReview, Task, TaskDraft, Terms, new_id};
use cosmus_approval::{Action, ControlKind, Way};
use cosmus_domain::{
    automation::{ActionKey, FlowStatus},
    work::{Decision, TaskStatus, Template},
};
use cosmus_platform_bridge::Outcome;
use cosmus_presence::{Act, Proof, Purpose};
use cosmus_workflow_engine::{Definition, FlowError, Report, StepDraft};

const ASKED: &str = "Rangkum semua isi chat di semua group dan laporkan.";
const TALKS: &str =
    "## Tim Gudang\nSari 08.10\nStok kopi tinggal 40 kg\n\n## Tim Toko\nBudi 09.00\nEDC rusak sejak pagi";

fn proof(act: impl Into<Act>) -> Confirmation {
    Confirmation::Os(Proof::for_test(act, Duration::ZERO))
}

/// Simulator yang mengingat permintaannya, dan bisa tidak punya model.
struct Listener {
    inner: Simulator,
    has_model: bool,
    heard: Mutex<Vec<Request>>,
}

impl InferenceGateway for Listener {
    fn models(&self) -> Vec<Model> {
        if self.has_model { self.inner.models() } else { Vec::new() }
    }
    fn count_tokens<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Counted<'a> {
        self.inner.count_tokens(model_ref, request)
    }
    fn generate<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Reply<'a> {
        self.heard.lock().unwrap().push(request.clone());
        self.inner.generate(model_ref, request)
    }
}

struct Room {
    desk: Desk,
    screen: Arc<FakeDesktop>,
    gateway: Arc<Listener>,
    chat: String,
    agent: String,
}

impl Room {
    async fn new(has_model: bool) -> Self {
        let inner = Simulator::new(Duration::ZERO);
        let gateway = Arc::new(Listener { inner, has_model, heard: Mutex::default() });
        let desk = Desk::on(Device::with(gateway.clone()).await).await;
        desk.project();
        let screen = desk.device.screen.clone();
        let app = &desk.device.app;
        app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
        let chat = app.register_app(&editor().id).await.unwrap();
        let act = Act::on(Purpose::GrantTarget, &chat);
        app.enable_target(&chat, 1, ActionKey::PLANNABLE, proof(act)).await.unwrap();
        let agent = app.opened().unwrap().unwrap().office.agents[0].id.clone();
        Self { desk, screen, gateway, chat, agent }
    }

    fn report(&self) -> Report {
        Report::new(ASKED, &self.agent)
    }

    fn tour(&self) -> Definition {
        let names = vec!["Tim Gudang".into(), "Tim Toko".into()];
        let step =
            StepDraft::new(&self.chat, Action::ScreenTour { window: None, names, way: Way::Up, pages: 3 });
        Definition::new(vec![step]).reporting(Some(self.report()))
    }

    /// Menjalankan workflow-nya sampai selesai membaca `text`.
    async fn read(&self, definition: &Definition, text: &str) -> String {
        self.screen.screen().end = Some(Outcome::Read(text.into()));
        let run = self.asked(definition);
        while self.flow_status(&run) != FlowStatus::Succeeded {
            if let Ok(ask) = self.desk.device.app.ask_approval(&run) {
                self.desk.device.app.decide(&ask, true, ask.proof.clone().map(proof)).unwrap();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        run
    }

    fn asked(&self, definition: &Definition) -> String {
        let app = &self.desk.device.app;
        let project = self.desk.board().projects[0].id.clone();
        let id = app.create_workflow(&project, "Chat WhatsApp", &new_id()).unwrap();
        let version = app.save_workflow(&id, 1, definition).unwrap();
        app.activate_workflow(&id, 2, &version).unwrap();
        app.request_flow(&id, &[], &new_id()).unwrap()
    }

    fn flow_status(&self, run: &str) -> FlowStatus {
        self.desk.board().flows.iter().find(|flow| flow.id == run).unwrap().status
    }

    fn reports(&self) -> Vec<Task> {
        reports(&self.desk.board())
    }

    async fn done(&self) -> (Task, Request) {
        let board = self
            .desk
            .until(|board| reports(board).iter().any(|task| task.status == TaskStatus::Review))
            .await;
        (reports(&board).remove(0), self.gateway.heard.lock().unwrap().last().unwrap().clone())
    }
}

fn reports(board: &Board) -> Vec<Task> {
    board.tasks.iter().filter(|task| task.title.starts_with("Laporan: ")).cloned().collect()
}

#[tokio::test]
async fn what_was_read_becomes_a_report_by_the_chosen_agent() {
    let room = Room::new(true).await;
    let run = room.read(&room.tour(), TALKS).await;
    let (task, sent) = room.done().await;
    assert_eq!((&*task.title, task.agent_id.as_ref()), ("Laporan: Chat WhatsApp", Some(&room.agent)));
    assert!(sent.prompt.contains(ASKED), "{}", sent.prompt);
    let blocks: Vec<_> = sent.prompt.split("\n\n[bahan ").skip(1).collect();
    assert_eq!(blocks.len(), 2, "{}", sent.prompt);
    assert!(blocks[0].contains("› Tim Gudang") && blocks[0].contains("Stok kopi tinggal 40 kg"));
    assert!(blocks[1].contains("› Tim Toko") && blocks[1].contains("EDC rusak sejak pagi"));
    assert!(!blocks[0].contains("EDC"));
    // Isi percakapan adalah data, jadi tidak pernah masuk ke bagian sistem.
    assert!(sent.system.contains("sudah membuka aplikasinya") && !sent.system.contains("Stok kopi"));

    let board = room.desk.look(|view| view.task_id = Some(task.id.clone()));
    let detail = board.detail.as_ref().unwrap();
    assert_eq!(detail.report.as_ref().map(|report| &report.run_id), Some(&run));
    assert!(detail.runs[0].result.as_ref().unwrap().contains("Stok kopi tinggal 40 kg"));
    assert_eq!(board.flows.iter().find(|flow| flow.id == run).unwrap().report.as_ref(), Some(&task.id));
}

#[tokio::test]
async fn without_a_local_model_the_report_waits_for_a_person() {
    let room = Room::new(false).await;
    room.read(&room.tour(), TALKS).await;
    let board = room.desk.until(|board| !reports(board).is_empty()).await;
    assert_eq!(reports(&board)[0].status, TaskStatus::Ready);
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(room.reports()[0].status, TaskStatus::Ready);
    assert_eq!(room.gateway.heard.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn one_run_is_reported_once_even_after_a_restart() {
    let mut room = Room::new(true).await;
    room.read(&room.tour(), TALKS).await;
    room.done().await;
    room.desk.restart();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(room.reports().len(), 1);
}

#[tokio::test]
async fn a_run_that_did_not_finish_is_not_reported() {
    let room = Room::new(true).await;
    let run = room.asked(&room.tour());
    room.desk.device.app.cancel_flow(&run).unwrap();
    // Workflow lain yang selesai tidak membuat laporan untuk yang dibatalkan.
    let plain = room.tour().reporting(None);
    room.read(&plain, TALKS).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(room.reports(), []);
}

#[tokio::test]
async fn a_long_reading_is_cut_to_fit_and_the_report_says_so() {
    let room = Room::new(true).await;
    let old = "pesan lama yang panjang sekali. ".repeat(450);
    let text = format!("## Tim Gudang\n{old}\nPALING BARU\n\n## Tim Toko\nEDC rusak");
    let long = StepDraft::new(&room.chat, room.tour().steps[0].action.clone());
    let twice = Definition::new(vec![long.clone(), long.clone(), long]).reporting(Some(room.report()));
    room.read(&twice, &text).await;
    let (task, sent) = room.done().await;
    // Yang pendek utuh, dan yang panjang kehilangan awalnya.
    assert!(sent.prompt.contains("EDC rusak") && sent.prompt.contains("PALING BARU"));
    assert!(sent.prompt.contains("[Dipotong supaya muat"));
    let board = room.desk.look(|view| view.task_id = Some(task.id.clone()));
    let result = board.detail.as_ref().unwrap().runs[0].result.clone().unwrap();
    assert!(result.contains("Catatan COSMUS: 3 dari 6 bacaan"), "{}", &result[result.len() - 300..]);
}

/// Model bisa lupa menyebutnya, jadi COSMUS sendiri yang menulisnya.
#[tokio::test]
async fn a_conversation_that_was_not_read_is_named_in_the_report() {
    let room = Room::new(true).await;
    let text = "## Tim Gudang\nstok 40\n\n## Tim Toko\n[Tidak dibuka: namanya tidak ditemukan di daftar percakapan.]";
    let tour = StepDraft::new(&room.chat, room.tour().steps[0].action.clone());
    room.read(&Definition::new(vec![tour]).reporting(Some(room.report())), text).await;
    let (task, _) = room.done().await;
    let board = room.desk.look(|view| view.task_id = Some(task.id.clone()));
    let result = board.detail.as_ref().unwrap().runs[0].result.clone().unwrap();
    let note = result.split("Catatan COSMUS: ").nth(1).unwrap_or_else(|| panic!("{result}"));
    assert!(note.starts_with("1 dari 2 bacaan tidak terbaca"), "{note}");
    assert!(note.contains("Tim Toko: namanya tidak ditemukan") && !note.contains("Tim Gudang"), "{note}");
}

/// Dari desktop: tugas yang sama dikerjakan lagi dengan isi aplikasinya. T118 dan T119.
#[tokio::test]
async fn a_task_without_material_is_read_for_and_done_again() {
    let room = Room::new(true).await;
    let app = &room.desk.device.app;
    let project = room.desk.board().projects[0].id.clone();
    let draft = |title| TaskDraft {
        title,
        instructions: "Rangkum semua grup.",
        agent_id: Some(&room.agent),
        template: Template::General,
        waits_for: &[],
        terms: Terms::default(),
    };
    let task = app.create_task(&project, &draft("Laporkan chat di Editor kerja"), &new_id()).unwrap();
    app.start_task(&task, 1, None, &[], &new_id()).unwrap();
    let done =
        |board: &Board, wanted| board.tasks.iter().any(|seen| seen.id == task && seen.status == wanted);
    room.desk.until(|board| done(board, TaskStatus::Review)).await;
    let lack = || {
        let board = room.desk.look(|view| view.task_id = Some(task.clone()));
        board.detail.as_ref().unwrap().lack.clone()
    };
    assert_eq!(lack().unwrap().app, "Editor kerja");

    // Yang belum bisa dilihat tidak mengubah tugasnya.
    let refused = app.read_into_task(&task, "", &new_id()).await;
    assert!(matches!(refused, Err(AppError::NoTalks)), "{refused:?}");
    room.screen.screen().talks = vec!["Tim Gudang".into(), "Tim Toko".into()];
    app.stop_automation().unwrap();
    assert!(app.read_into_task(&task, "", &new_id()).await.is_err());
    app.release_automation(proof(Purpose::ReleaseStop)).unwrap();
    assert_eq!((room.desk.status(&task), room.desk.board().flows.len()), (TaskStatus::Review, 0));

    room.screen.screen().end = Some(Outcome::Read(TALKS.into()));
    let run = app.read_into_task(&task, "Urutkan per grup.", &new_id()).await.unwrap();
    assert_eq!(
        (room.desk.status(&task), lack().unwrap().run_id),
        (TaskStatus::RevisionRequested, Some(run.clone()))
    );
    assert_eq!(app.read_into_task(&task, "", &new_id()).await.unwrap(), run, "tidak diajukan dua kali");
    assert_eq!(room.gateway.heard.lock().unwrap().len(), 1);
    while room.flow_status(&run) != FlowStatus::Succeeded {
        if let Ok(ask) = app.ask_approval(&run) {
            app.decide(&ask, true, ask.proof.clone().map(proof)).unwrap();
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    room.desk.until(|board| done(board, TaskStatus::Review)).await;
    let sent = room.gateway.heard.lock().unwrap().last().unwrap().clone();
    assert!(sent.prompt.contains("EDC rusak sejak pagi") && sent.prompt.contains("Urutkan per grup."));
    assert_eq!((room.desk.board().tasks.len(), lack()), (1, None));

    // Rencana yang disetujui dari desktop: lanjutannya tahu bahwa aplikasinya harus dibaca dulu.
    let other = app.create_task(&project, &draft("Laporkan isi Editor kerja"), &new_id()).unwrap();
    let first = app.start_task(&other, 1, None, &[], &new_id()).unwrap();
    room.desk
        .until(|board| board.tasks.iter().any(|seen| seen.id == other && seen.status == TaskStatus::Review))
        .await;
    let expected_version = room.desk.version(&other);
    let review = NewReview { run_id: &first, expected_version, decision: Decision::Approved, note: "" };
    let next = app.accept_and_go_on(&review).unwrap();
    assert!(next.reads_first && next.task_id != other);
    assert_eq!(room.desk.status(&next.task_id), TaskStatus::Ready);
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(room.gateway.heard.lock().unwrap().len(), 3, "lanjutannya tidak bekerja tanpa bahan");
}

#[tokio::test]
async fn a_report_needs_a_reading_step_an_agent_and_words() {
    let room = Room::new(true).await;
    let control = control(ControlKind::TextField, "Judul");
    let write = StepDraft::new(&room.chat, Action::SetText { control, value: "x".into() });
    let bad = [
        Definition::new(vec![write]).reporting(Some(room.report())),
        room.tour().reporting(Some(Report { instructions: " ".into(), ..room.report() })),
        room.tour().reporting(Some(Report { agent_id: String::new(), ..room.report() })),
    ];
    for definition in bad {
        assert_eq!(definition.check(), Err(FlowError::BadReport));
    }
    let tour = room.tour();
    assert_eq!(Definition::read(&tour.to_json()).unwrap(), tour);
    assert_ne!(tour.digest(), tour.clone().reporting(None).digest());
}
