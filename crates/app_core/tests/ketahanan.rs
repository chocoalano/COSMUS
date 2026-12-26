//! Satu pekerjaan yang gagal, macet, atau tidak bisa menulis tidak menjatuhkan yang lain. AC-11, AC-14.

mod alat;

use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

use alat::{Desk, Device, watch_with};
use cosmus_ai_gateway::{Answer, Counted, GatewayError, InferenceGateway, Model, Reply, Request, Simulator};
use cosmus_app_core::{Board, Run};
use cosmus_domain::work::{Decision, RunStatus, TaskStatus, Template};

type Act = Box<dyn Fn() -> Answer + Send>;

/// Model yang menjalankan apa pun yang disuruh tes, dan menghitung panggilannya.
struct Scripted {
    inner: Simulator,
    act: Mutex<Act>,
    calls: AtomicUsize,
    /// Kesalahan program di bagian yang dipakai semua jalur.
    is_broken: AtomicBool,
}

impl Scripted {
    fn new(act: impl Fn() -> Answer + Send + 'static) -> Arc<Self> {
        let act: Act = Box::new(act);
        Arc::new(Self {
            inner: Simulator::new(Duration::ZERO),
            act: Mutex::new(act),
            calls: AtomicUsize::new(0),
            is_broken: AtomicBool::new(false),
        })
    }

    fn becomes(&self, act: impl Fn() -> Answer + Send + 'static) {
        *self.act.lock().unwrap_or_else(std::sync::PoisonError::into_inner) = Box::new(act);
    }
}

impl InferenceGateway for Scripted {
    fn models(&self) -> Vec<Model> {
        assert!(!self.is_broken.load(SeqCst), "kesalahan program");
        self.inner.models()
    }
    fn count_tokens<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Counted<'a> {
        self.inner.count_tokens(model_ref, request)
    }
    fn generate<'a>(&'a self, _: &'a str, _: &'a Request) -> Reply<'a> {
        self.calls.fetch_add(1, SeqCst);
        Box::pin(async move { (self.act.lock().unwrap_or_else(std::sync::PoisonError::into_inner))() })
    }
}

fn says(text: &str) -> Answer {
    Answer { text: Ok(text.into()), partial: None, usage: None }
}

fn start(desk: &Desk, id: &str) -> String {
    let model = desk.board().local[0].clone();
    let app = &desk.device.app;
    app.start_task(id, desk.version(id), Some(&model.model_ref), &[], &cosmus_app_core::new_id()).unwrap()
}

fn last(board: &Board) -> &Run {
    &board.detail.as_ref().unwrap().runs[0]
}

async fn desk(gateway: &Arc<Scripted>) -> (Desk, String) {
    let desk = Desk::with(gateway.clone()).await;
    desk.project();
    let task = desk.task(Template::Brief, "Tulis brief.", &[]);
    desk.look(|view| view.task_id = Some(task.clone()));
    (desk, task)
}

#[tokio::test]
async fn a_crashing_model_fails_only_its_own_run() {
    let gateway = Scripted::new(|| panic!("kesalahan program"));
    let (desk, task) = desk(&gateway).await;
    start(&desk, &task);
    let board = desk.until(|board| last(board).status == RunStatus::Failed).await;
    assert_eq!(last(&board).error_code.as_deref(), Some("WORKER_CRASHED"));
    gateway.becomes(|| says("Brief."));
    start(&desk, &task);
    let board = desk.until(|board| last(board).status == RunStatus::Succeeded).await;
    assert_eq!(last(&board).result.as_deref(), Some("Brief."));
}

/// Bagian yang gagal dimulai lagi, dan kegagalannya terlihat.
#[tokio::test]
async fn a_crashed_part_starts_again_and_is_reported() {
    let gateway = Scripted::new(|| says("Brief."));
    let (mut desk, task) = desk(&gateway).await;
    desk.watch.abort();
    // Layarnya juga gagal terus, dan itu tidak menghentikan apa pun.
    desk.watch = watch_with(&desk.device, || false, || panic!("layar gagal"));
    start(&desk, &task);
    gateway.is_broken.store(true, SeqCst);
    let since = Instant::now();
    while !desk.device.app.troubles().contains_key("local") {
        assert!(since.elapsed() < Duration::from_secs(5), "{:?}", desk.device.app.troubles());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    gateway.is_broken.store(false, SeqCst);
    assert!(desk.device.app.troubles().contains_key("screen"));
    let second = desk.task(Template::Brief, "Tulis lagi.", &[]);
    desk.look(|view| view.task_id = Some(second.clone()));
    start(&desk, &second);
    desk.until(|board| last(board).status == RunStatus::Succeeded).await;
    assert!(desk.device.app.diagnosis().contains("part.crashed"));
}

/// Kunci otomatis punya thread sendiri, jadi pekerjaan yang memblokir tidak menundanya.
#[tokio::test]
async fn a_blocked_worker_does_not_delay_the_lock() {
    let entered = Arc::new(AtomicBool::new(false));
    let inside = entered.clone();
    let gateway = Scripted::new(move || {
        inside.store(true, SeqCst);
        std::thread::sleep(Duration::from_secs(4));
        says("Terlambat.")
    });
    let (mut desk, task) = desk(&gateway).await;
    desk.watch.abort();
    let is_os_locked = entered.clone();
    let _other = watch_with(&Device::beside(&desk.device), || false, || {});
    desk.watch = watch_with(&desk.device, move || is_os_locked.load(SeqCst), || {});
    let app = desk.device.app.clone();
    let locked = std::thread::spawn(move || {
        while !entered.load(SeqCst) {
            std::thread::sleep(Duration::from_millis(5));
        }
        let since = Instant::now();
        while app.status().unwrap().lock.is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
        since.elapsed()
    });
    start(&desk, &task);
    // Runtime tes ini hanya punya satu thread, jadi seluruhnya ikut terblokir.
    while !locked.is_finished() {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let waited = locked.join().unwrap();
    assert!(waited < Duration::from_secs(3), "terkunci sesudah {waited:?}");
}

/// Jawaban yang gagal ditulis tidak hilang, dan menyimpannya lagi tidak memanggil model.
#[tokio::test]
async fn an_answer_that_could_not_be_saved_is_saved_later_without_asking_again() {
    let gateway = Scripted::new(|| says("Brief yang mahal."));
    let (desk, task) = desk(&gateway).await;
    let storage = desk.storage();
    let other = Arc::new(Mutex::new(storage));
    let held = other.clone();
    gateway.becomes(move || {
        // Penulis lain memegang database lebih lama daripada kesabaran COSMUS.
        held.lock().unwrap().connection().execute_batch("BEGIN IMMEDIATE").unwrap();
        says("Brief yang mahal.")
    });
    let run = start(&desk, &task);
    let since = Instant::now();
    while desk.device.app.opened().unwrap().unwrap().unsaved != [run.clone()] {
        assert!(since.elapsed() < Duration::from_secs(20));
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert_eq!(last(&desk.board()).status, RunStatus::Running);
    other.lock().unwrap().connection().execute_batch("ROLLBACK").unwrap();
    assert!(desk.device.app.save_leftovers());
    let board = desk.board();
    assert_eq!(
        (last(&board).status, last(&board).result.as_deref()),
        (RunStatus::Succeeded, Some("Brief yang mahal."))
    );
    assert!(desk.device.app.opened().unwrap().unwrap().unsaved.is_empty());
    assert_eq!(gateway.calls.load(SeqCst), 1);
}

/// Bagian yang sempat diterima terlihat, tetapi bukan hasil yang bisa ditinjau.
#[tokio::test]
async fn a_cut_answer_is_kept_and_cannot_be_reviewed() {
    let gateway = Scripted::new(|| Answer {
        text: Err(GatewayError::OutputLimit),
        partial: Some("Brief separuh".into()),
        usage: None,
    });
    let (desk, task) = desk(&gateway).await;
    let run = start(&desk, &task);
    let board = desk.until(|board| last(board).status == RunStatus::Failed).await;
    assert_eq!(
        (last(&board).result.as_deref(), last(&board).partial.as_deref()),
        (None, Some("Brief separuh"))
    );
    assert_eq!(desk.status(&task), TaskStatus::Ready);
    let review = cosmus_app_core::NewReview {
        run_id: &run,
        expected_version: desk.version(&task),
        decision: Decision::Approved,
        note: "",
    };
    assert!(desk.device.app.review(&review).is_err());
}
