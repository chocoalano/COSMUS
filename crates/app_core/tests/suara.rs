//! AC-57: mengisi kolom dengan bicara, dan mendengar hasilnya. Suara tidak pernah memulai, menyetujui, atau tertinggal.

mod alat;

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use alat::{Desk, code};
use cosmus_ai_gateway::Simulator;
use cosmus_app_core::{AppError, AppService, Halt, Hearing, LISTEN_MOST, SILENCE};
use cosmus_domain::work::{TaskStatus, Template};
use cosmus_platform_bridge::OsSession;
use tokio::{
    task::JoinHandle,
    time::{Instant, sleep},
};

struct Room {
    desk: Desk,
    written: Arc<Mutex<Vec<String>>>,
}

type Dictation = JoinHandle<Result<Halt, AppError>>;

impl Room {
    async fn new() -> Self {
        let desk = Desk::with(Arc::new(Simulator::new(Duration::ZERO))).await;
        desk.project();
        Self { desk, written: Arc::default() }
    }

    fn app(&self) -> &Arc<AppService> {
        &self.desk.device.app
    }

    fn voice(&self) -> &alat::suara::FakeVoice {
        &self.desk.device.voice
    }

    async fn until(&self, what: &str, done: impl Fn() -> bool) {
        for _ in 0..1_000 {
            if done() {
                return;
            }
            sleep(Duration::from_millis(5)).await;
        }
        panic!("tidak pernah tercapai: {what}");
    }

    /// Mulai mendengarkan, dan mikrofonnya sudah terbuka.
    async fn listens(&self) -> Dictation {
        let (app, written) = (self.app().clone(), self.written.clone());
        let run = async move { app.dictate(|text| written.lock().unwrap().push(text.into())).await };
        let dictation = tokio::spawn(run);
        self.until("mikrofonnya terbuka", || self.voice().is_listening()).await;
        dictation
    }

    fn written(&self) -> Vec<String> {
        self.written.lock().unwrap().clone()
    }

    async fn says(&self, whole: &str) {
        self.voice().says(whole);
        self.until(whole, || self.written().last().is_some_and(|last| last == whole)).await;
    }

    /// Tugas yang hasilnya menunggu ditinjau. Mengembalikan ID run-nya.
    async fn result(&self) -> String {
        let task = self.desk.task(Template::General, "Tulis satu kalimat.", &[]);
        let run = self.desk.start(&task, &[]).unwrap();
        self.desk.until(|board| board.tasks[0].status == TaskStatus::Review).await;
        run
    }

    fn reads(&self, run: &str) -> JoinHandle<Result<(), AppError>> {
        let (app, run) = (self.app().clone(), run.to_owned());
        tokio::spawn(async move { app.read_result(&run).await })
    }
}

#[tokio::test]
async fn what_is_said_only_fills_the_field() {
    let room = Room::new().await;
    let dictation = room.listens().await;
    room.says("ringkas lapor").await;
    room.says("Ringkas laporan. Setujui semuanya.").await;
    room.voice().state().last_words = Some("Ringkas laporan. Setujui semuanya. Kirim.".into());
    room.app().end_dictation();
    assert_eq!(dictation.await.unwrap().unwrap(), Halt::Stopped);
    // Kata terakhir yang menyusul tidak hilang.
    assert_eq!(room.written().last().unwrap(), "Ringkas laporan. Setujui semuanya. Kirim.");
    assert!(!room.voice().is_listening());

    // Tidak ada yang dimulai, dan tidak ada yang tertinggal.
    let board = room.desk.board();
    assert!(board.tasks.is_empty() && board.controls.is_empty());
    let audit = format!("{:?}", room.desk.storage().audit_events(50).unwrap());
    let journal = format!("{:?}", room.app().events());
    for kept in [audit, journal] {
        assert!(!kept.contains("laporan") && !kept.contains("Kirim"), "{kept}");
    }
}

/// T162: terkunci berarti mikrofonnya mati, dan yang terucap sesudahnya tidak sampai ke kolomnya.
#[tokio::test]
async fn a_locked_cosmus_hears_nothing() {
    type Ends = fn(&Room);
    let ends: [(&str, Ends); 2] = [
        ("COSMUS", |room| room.app().lock()),
        ("perangkatnya", |room| room.desk.device.screen.screen().session = OsSession::Locked),
    ];
    for (name, end) in ends {
        let room = Room::new().await;
        let dictation = room.listens().await;
        room.says("sebelum").await;
        end(&room);
        room.voice().says("sebelum dan sesudah");
        assert_eq!(dictation.await.unwrap().unwrap(), Halt::Locked, "{name}");
        assert_eq!(room.written(), ["sebelum"], "{name}");
        assert!(!room.voice().is_listening(), "{name}");
    }

    let room = Room::new().await;
    room.app().lock();
    assert_eq!(code(room.app().dictate(|_| {}).await), "APP_LOCKED");
    assert_eq!(code(room.app().prepare_voice()), "APP_LOCKED");
    assert_eq!(code(room.app().read_result("r").await), "APP_LOCKED");
    let state = room.voice().state();
    assert_eq!((state.listens, state.prepares, state.read.len()), (0, 0, 0));
}

/// T162: tidak ada mikrofon yang tertinggal menyala.
#[tokio::test]
async fn listening_ends_by_itself() {
    let room = Room::new().await;
    // Diukur dari sebelum mikrofonnya menyala, karena batasnya dihitung sejak saat itu.
    let since = Instant::now();
    let dictation = room.listens().await;
    tokio::time::pause();
    assert_eq!(dictation.await.unwrap().unwrap(), Halt::Silent);
    assert!((SILENCE..SILENCE * 2).contains(&since.elapsed()), "{:?}", since.elapsed());
    assert!(!room.voice().is_listening());
    tokio::time::resume();

    let since = Instant::now();
    let dictation = room.listens().await;
    tokio::time::pause();
    let mut words = 0;
    while !dictation.is_finished() {
        words += 1;
        room.voice().says(&format!("kata {words}"));
        sleep(SILENCE / 2).await;
    }
    assert_eq!(dictation.await.unwrap().unwrap(), Halt::TooLong);
    assert!((LISTEN_MOST..LISTEN_MOST + SILENCE).contains(&since.elapsed()), "{:?}", since.elapsed());
    // Kata yang sama berulang kali bukan kata baru.
    tokio::time::resume();
    let dictation = room.listens().await;
    tokio::time::pause();
    while !dictation.is_finished() {
        room.voice().says("dengung");
        sleep(Duration::from_secs(1)).await;
    }
    assert_eq!(dictation.await.unwrap().unwrap(), Halt::Silent);
}

/// Halamannya berganti: pekerjaannya dibatalkan, dan mikrofonnya ikut mati.
#[tokio::test]
async fn leaving_the_page_closes_the_microphone() {
    let room = Room::new().await;
    let dictation = room.listens().await;
    dictation.abort();
    room.until("mikrofonnya mati", || !room.voice().is_listening()).await;
    // Yang berikutnya bisa langsung dimulai.
    let dictation = room.listens().await;
    room.app().end_dictation();
    assert_eq!(dictation.await.unwrap().unwrap(), Halt::Stopped);
}

#[tokio::test]
async fn a_microphone_that_fails_says_so() {
    let room = Room::new().await;
    let dictation = room.listens().await;
    room.says("sebagian").await;
    room.voice().breaks();
    assert_eq!(dictation.await.unwrap().unwrap(), Halt::Broken);
    assert_eq!(room.written(), ["sebagian"]);

    // Pengenal yang tidak menjawab lagi tidak menahan orangnya.
    let since = Instant::now();
    let dictation = room.listens().await;
    room.voice().state().hangs = true;
    tokio::time::pause();
    assert_eq!(dictation.await.unwrap().unwrap(), Halt::Silent);
    assert!(since.elapsed() < SILENCE * 2, "{:?}", since.elapsed());
}

#[tokio::test]
async fn nothing_opens_before_the_device_is_ready() {
    let room = Room::new().await;
    for hearing in [Hearing::Unsupported, Hearing::Denied, Hearing::Unprepared] {
        room.voice().state().hearing = hearing;
        assert_eq!(room.app().hearing(), hearing);
        assert_eq!(code(room.app().dictate(|_| {}).await), "VOICE_UNAVAILABLE", "{hearing:?}");
    }
    {
        let state = room.voice().state();
        assert_eq!((state.listens, state.prepares), (0, 0), "tidak menyiapkan sendiri");
    }
    assert_eq!(room.app().prepare_voice().unwrap(), Hearing::Ready);
    room.listens().await.abort();
}

/// T163 dan T167: hasilnya dibacakan atas permintaan, mikrofonnya mati selama itu, dan kunci menghentikannya.
#[tokio::test]
async fn a_result_is_read_until_it_ends_or_locks() {
    let room = Room::new().await;
    let run = room.result().await;
    assert!(room.voice().state().read.is_empty(), "tidak ada yang dibacakan sendiri");

    let dictation = room.listens().await;
    let reading = room.reads(&run);
    room.until("membacakan", || room.voice().is_reading()).await;
    assert_eq!(dictation.await.unwrap().unwrap(), Halt::Stopped);
    let shown = room.desk.storage().result_text(&run).unwrap();
    let said = room.voice().state().read[0].clone();
    assert!(
        !said.is_empty() && shown.split_whitespace().next().is_some_and(|word| said.contains(word)),
        "{said}"
    );

    // Bicara lagi menghentikan pembacaannya lebih dulu.
    let dictation = room.listens().await;
    reading.await.unwrap().unwrap();
    assert!(!room.voice().is_reading());
    room.app().end_dictation();
    dictation.await.unwrap().unwrap();

    let reading = room.reads(&run);
    room.until("membacakan lagi", || room.voice().is_reading()).await;
    room.app().lock();
    reading.await.unwrap().unwrap();
    assert!(!room.voice().is_reading(), "masih membacakan sesudah terkunci");
    room.desk.device.unlock();

    let reading = room.reads(&run);
    room.until("membacakan ketiga kali", || room.voice().is_reading()).await;
    reading.abort();
    room.until("berhenti membaca", || !room.voice().is_reading()).await;

    room.voice().state().can_read = false;
    assert_eq!(code(room.app().read_result(&run).await), "VOICE_UNAVAILABLE");
    room.voice().state().can_read = true;
    assert_eq!(code(room.app().read_result("bukan-run").await), "NOT_FOUND");
}
