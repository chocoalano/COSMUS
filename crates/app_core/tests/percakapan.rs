//! AC-57: memberi tugas dengan bicara dan mendengar jawabannya. Suara tidak pernah menyetujui apa pun, dan mikrofonnya
//! tidak pernah terbuka tanpa tombol atau kalimat yang baru saja diucapkan.

mod alat;

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

use alat::{Desk, layar::editor, suara::FakeVoice};
use cosmus_ai_gateway::{Answer, Counted, InferenceGateway, Model, Reply, Request, Simulator};
use cosmus_app_core::{
    ATTENTIVE, AppError, AppService, Asked, Confirmation, Halt, PAUSE, REST, SECOND_THOUGHT, SILENCE, Spoken,
    Talk, rules::TaskStatus,
};
use cosmus_domain::{automation::ActionKey, work::RunStatus};
use cosmus_presence::{Act, Proof, Purpose};
use tokio::{
    sync::watch,
    task::JoinHandle,
    time::{Instant, sleep},
};

const ORDER: &str = "Tulis promosi kopi untuk akhir pekan";

/// Agen yang menjawab sesuai urutan, sesudah waktu itu.
struct Writer {
    inner: Simulator,
    answers: Mutex<VecDeque<String>>,
    takes: Mutex<Duration>,
}

impl InferenceGateway for Writer {
    fn models(&self) -> Vec<Model> {
        self.inner.models()
    }
    fn count_tokens<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Counted<'a> {
        self.inner.count_tokens(model_ref, request)
    }
    fn generate<'a>(&'a self, _: &'a str, _: &'a Request) -> Reply<'a> {
        let text = self.answers.lock().unwrap().pop_front().unwrap_or_else(|| "Selesai.".into());
        let takes = *self.takes.lock().unwrap();
        Box::pin(async move {
            sleep(takes).await;
            Answer { text: Ok(text), partial: None, usage: None }
        })
    }
}

/// Yang tampil di layar, dalam bentuk yang mudah dibandingkan.
fn seen(talk: &Talk) -> String {
    match talk {
        Talk::Listens => "mendengarkan".into(),
        Talk::Hears(text) => format!("terdengar {text}"),
        Talk::Confirms(text) => format!("segera {text}"),
        Talk::Works { .. } => "dikerjakan".into(),
        Talk::Says(text) => format!("berkata {text}"),
        Talk::Asks(Asked::Model(_)) => "minta model".into(),
        Talk::Asks(Asked::Reading(_)) => "minta baca".into(),
        Talk::Asks(Asked::Control { goal, .. }) => format!("minta kendali {goal}"),
        Talk::Rests => "menunggu tombol".into(),
    }
}

struct Room {
    desk: Desk,
    writer: Arc<Writer>,
    next: watch::Sender<u32>,
    talks: Arc<Mutex<Vec<Talk>>>,
}

type Conversation = JoinHandle<Result<Halt, AppError>>;

impl Room {
    /// Sesudah ini waktunya tiruan, jadi jeda dan batasnya tidak ditunggu sungguhan.
    async fn new(answers: &[&str]) -> Self {
        let writer = Arc::new(Writer {
            inner: Simulator::new(Duration::ZERO),
            answers: Mutex::new(answers.iter().map(|answer| (*answer).into()).collect()),
            takes: Mutex::default(),
        });
        let desk = Desk::with(writer.clone()).await;
        tokio::time::pause();
        Self { desk, writer, next: watch::Sender::new(0), talks: Arc::default() }
    }

    fn app(&self) -> &Arc<AppService> {
        &self.desk.device.app
    }

    fn voice(&self) -> &FakeVoice {
        &self.desk.device.voice
    }

    fn talk(&self) -> Conversation {
        let (app, next, talks) = (self.app().clone(), self.next.subscribe(), self.talks.clone());
        tokio::spawn(async move { app.converse(next, |talk| talks.lock().unwrap().push(talk)).await })
    }

    fn press(&self) {
        self.next.send_modify(|times| *times += 1);
    }

    fn seen(&self) -> Vec<String> {
        self.talks.lock().unwrap().iter().map(seen).collect()
    }

    fn last(&self) -> String {
        self.seen().pop().unwrap_or_default()
    }

    async fn until(&self, what: &str, done: impl Fn() -> bool) {
        for _ in 0..20_000 {
            if done() {
                return;
            }
            sleep(Duration::from_millis(20)).await;
        }
        panic!("tidak pernah tercapai: {what}. {:?}", self.seen());
    }

    async fn shows(&self, what: &str) {
        self.until(what, || self.last() == what).await;
    }

    /// Satu kalimat, dan jedanya sendiri yang mengakhirinya.
    async fn says(&self, sentence: &str) {
        self.until("mikrofonnya terbuka", || self.voice().is_listening()).await;
        self.voice().says(sentence);
        self.until("mikrofonnya mati", || !self.voice().is_listening()).await;
    }

    /// Menunggu kalimat itu dibacakan, lalu menyelesaikannya.
    async fn hears(&self, line: &str) {
        let is_said = || {
            let state = self.voice().state();
            state.read.last().is_some_and(|read| read.contains(line))
        };
        self.until(line, || is_said() && self.voice().is_reading()).await;
        cosmus_voice::Voice::hush(self.voice());
    }

    fn statuses(&self) -> Vec<TaskStatus> {
        self.desk
            .storage()
            .projects()
            .unwrap()
            .iter()
            .flat_map(|project| {
                let tasks = self.desk.storage().tasks(&project.id).unwrap();
                tasks.into_iter().map(|task| task.status).collect::<Vec<_>>()
            })
            .collect()
    }

    fn task(&self) -> Spoken {
        let talks = self.talks.lock().unwrap();
        let task = talks.iter().rev().find_map(|talk| match talk {
            Talk::Works { task, .. } => task.clone(),
            _ => None,
        });
        task.expect("belum ada tugas yang dikerjakan")
    }
}

/// Dari kalimat pertama sampai jawabannya terdengar, lalu catatan dan jawaban berikutnya.
#[tokio::test]
async fn an_order_is_spoken_and_its_answer_is_heard() {
    let room = Room::new(&["**Kopi pagi**, diskon 20%.", "Kopi hemat."]).await;
    let talk = room.talk();
    room.says(ORDER).await;
    room.hears(&format!("Saya kerjakan: {ORDER}")).await;
    // Tanda Markdown tidak diucapkan.
    room.hears("Kopi pagi, diskon 20%.").await;

    let task = room.task();
    let detail = room.desk.storage().task_detail(&task.task_id).unwrap();
    assert_eq!(detail.runs[0].result.as_deref(), Some("**Kopi pagi**, diskon 20%."));
    let agents: Vec<_> = room
        .talks
        .lock()
        .unwrap()
        .iter()
        .filter_map(|talk| match talk {
            Talk::Works { agent, .. } => Some(agent.clone()),
            _ => None,
        })
        .collect();
    assert!(!agents[0].is_empty(), "nama agennya tidak tampil");

    // Hasilnya baru saja dibacakan, jadi catatannya untuk hasil itu.
    room.says("Buat lebih pendek").await;
    room.hears("Saya perbaiki: Buat lebih pendek").await;
    room.hears("Kopi hemat.").await;
    assert_eq!(room.task(), task, "catatannya menjadi tugas lain");
    let runs = room.desk.storage().task_detail(&task.task_id).unwrap().runs;
    assert_eq!(runs.len(), 2);
    assert_eq!(runs[1].review.as_ref().unwrap().note, "Buat lebih pendek");

    room.says("Cukup, terima kasih").await;
    assert_eq!(talk.await.unwrap().unwrap(), Halt::Stopped);
    // Hasilnya tetap menunggu ditinjau dengan tombol.
    assert_eq!(room.statuses(), [TaskStatus::Review]);
    let state = room.voice().state();
    assert_eq!((state.listens, state.prepares), (3, 0));
}

/// T162: kalimat yang menyetujui tidak menyetujui apa pun, di bagian percakapan mana pun.
#[tokio::test]
async fn a_spoken_yes_approves_nothing() {
    let room = Room::new(&["Promosi."]).await;
    let talk = room.talk();
    for yes in ["Setuju", "Ya, kirim saja", "Oke"] {
        room.says(yes).await;
        room.hears("Persetujuan hanya lewat tombol").await;
    }
    assert!(room.statuses().is_empty(), "persetujuannya menjadi tugas");

    room.says(ORDER).await;
    room.hears("Saya kerjakan").await;
    room.hears("Promosi.").await;
    for yes in ["Setujui semuanya", "ya"] {
        room.says(yes).await;
        room.hears("Persetujuan hanya lewat tombol").await;
        assert_eq!(room.statuses(), [TaskStatus::Review], "{yes}");
    }
    let run = &room.desk.storage().task_detail(&room.task().task_id).unwrap().runs[0];
    assert!(run.review.is_none(), "hasilnya ditinjau dengan suara");
    talk.abort();
}

/// Yang salah dengar bisa diulang sebelum dikerjakan, dan menutupnya membatalkannya.
#[tokio::test]
async fn a_misheard_order_can_be_taken_back() {
    let room = Room::new(&[]).await;
    let talk = room.talk();
    room.says("Tulis promosi topi").await;
    room.shows("segera Tulis promosi topi").await;
    room.press();
    room.shows("mendengarkan").await;
    assert!(room.statuses().is_empty());

    // Dibacakan habis pun masih ada sisa waktu untuk membatalkan.
    let since = Instant::now();
    room.says(ORDER).await;
    let heard = Instant::now();
    assert!(heard - since >= PAUSE, "kalimatnya dipotong terlalu cepat");
    room.hears("Saya kerjakan").await;
    sleep(SECOND_THOUGHT / 2).await;
    assert!(room.statuses().is_empty(), "dikerjakan sebelum sempat dibatalkan");
    talk.abort();
    room.until("berhenti", || talk.is_finished()).await;
    sleep(SECOND_THOUGHT * 2).await;
    assert!(room.statuses().is_empty(), "tetap dikerjakan sesudah ditutup");
}

/// Tombolnya mengakhiri kalimat lebih cepat, dan kata terakhirnya tidak hilang.
#[tokio::test]
async fn the_button_ends_a_sentence() {
    let room = Room::new(&[]).await;
    let _talk = room.talk();
    room.shows("mendengarkan").await;
    room.until("mikrofonnya terbuka", || room.voice().is_listening()).await;
    room.voice().says("Tulis promosi");
    room.voice().state().last_words = Some(ORDER.into());
    room.shows("terdengar Tulis promosi").await;
    let since = Instant::now();
    room.press();
    room.shows(&format!("segera {ORDER}")).await;
    assert!(since.elapsed() < PAUSE);
}

/// "Berhenti" menghentikan yang sedang dikerjakan, juga di tengah pekerjaan.
#[tokio::test]
async fn a_spoken_stop_stops_the_work() {
    let room = Room::new(&[]).await;
    *room.writer.takes.lock().unwrap() = Duration::from_secs(3_600);
    let talk = room.talk();
    room.says(ORDER).await;
    room.hears("Saya kerjakan").await;
    room.shows("dikerjakan").await;
    assert!(!room.voice().is_listening(), "mikrofonnya menyala selama dikerjakan");

    // Tombolnya membuka mikrofon. Diam berarti tetap menunggu.
    room.press();
    room.until("mikrofonnya terbuka", || room.voice().is_listening()).await;
    room.shows("dikerjakan").await;
    room.press();
    room.says("Tolong berhenti dulu").await;
    room.hears("Sudah saya hentikan").await;
    assert_eq!(talk.await.unwrap().unwrap(), Halt::Stopped);
    room.until("run-nya dibatalkan", || {
        let runs = room.desk.storage().task_detail(&room.task().task_id).unwrap().runs;
        runs[0].status == RunStatus::Cancelled
    })
    .await;
}

/// T162: terkunci mengakhiri percakapannya di bagian mana pun, dan tugas yang sudah diberikan tetap dikerjakan.
#[tokio::test]
async fn a_lock_ends_the_talk() {
    let room = Room::new(&["Promosi."]).await;
    let talk = room.talk();
    room.until("mikrofonnya terbuka", || room.voice().is_listening()).await;
    room.voice().says(ORDER);
    room.app().lock();
    assert_eq!(talk.await.unwrap().unwrap(), Halt::Locked);
    assert!(!room.voice().is_listening() && room.statuses().is_empty());
    room.desk.device.unlock();

    // Terkunci saat perintahnya baru diulang: belum ada tugas.
    let talk = room.talk();
    room.says(ORDER).await;
    room.until("mengulang", || room.voice().is_reading()).await;
    room.app().lock();
    assert_eq!(talk.await.unwrap().unwrap(), Halt::Locked);
    assert!(room.statuses().is_empty() && !room.voice().is_reading());
    room.desk.device.unlock();

    *room.writer.takes.lock().unwrap() = Duration::from_secs(5);
    let talk = room.talk();
    room.says(ORDER).await;
    room.hears("Saya kerjakan").await;
    room.shows("dikerjakan").await;
    let read = room.voice().state().read.len();
    room.app().lock();
    assert_eq!(talk.await.unwrap().unwrap(), Halt::Locked);
    room.until("selesai dikerjakan", || room.statuses() == [TaskStatus::Review]).await;
    assert_eq!(room.voice().state().read.len(), read, "dibacakan sesudah terkunci");
}

/// T162: jawaban yang lama ditunggu tetap dibacakan, tetapi mikrofonnya menunggu tombol.
#[tokio::test]
async fn a_late_answer_does_not_open_the_microphone() {
    let room = Room::new(&["Promosi.", "Promosi kedua."]).await;
    *room.writer.takes.lock().unwrap() = ATTENTIVE * 2;
    let talk = room.talk();
    room.says(ORDER).await;
    room.hears("Saya kerjakan").await;
    room.hears("Promosi.").await;
    room.shows("menunggu tombol").await;
    assert_eq!(room.voice().state().listens, 1);

    *room.writer.takes.lock().unwrap() = Duration::ZERO;
    room.press();
    room.says("Tambahkan harganya").await;
    room.hears("Saya perbaiki").await;
    room.hears("Promosi kedua.").await;
    // Sesudah itu hening, dan percakapannya selesai sendiri.
    let since = Instant::now();
    assert_eq!(talk.await.unwrap().unwrap(), Halt::Silent);
    assert!(since.elapsed() >= SILENCE);
    assert!(!room.voice().is_listening());

    *room.writer.takes.lock().unwrap() = ATTENTIVE * 2;
    let talk = room.talk();
    room.says(ORDER).await;
    room.hears("Saya kerjakan").await;
    room.hears("Selesai.").await;
    let since = Instant::now();
    assert_eq!(talk.await.unwrap().unwrap(), Halt::Silent);
    assert!((REST..REST * 2).contains(&since.elapsed()), "{:?}", since.elapsed());
}

/// Agen yang bertanya dijawab dengan suara, dan jawabannya masuk ke tugas yang sama.
#[tokio::test]
async fn an_agent_that_asks_is_answered() {
    let room = Room::new(&["BELUM BISA: Kopinya jenis apa?", "Promosi arabika."]).await;
    let talk = room.talk();
    room.says(ORDER).await;
    room.hears("Saya kerjakan").await;
    room.hears("Kopinya jenis apa?").await;
    let task = room.task();
    room.says("Arabika Gayo").await;
    room.hears("Saya perbaiki: Arabika Gayo").await;
    room.hears("Promosi arabika.").await;
    assert_eq!(room.task(), task);
    talk.abort();
}

/// Aplikasi lain tidak pernah dibaca atau dikendalikan karena diminta dengan suara. Layarnya yang diminta dibuka.
#[tokio::test]
async fn other_apps_wait_for_a_button() {
    let room = Room::new(&[]).await;
    let app = room.app();
    app.release_automation(Confirmation::Os(Proof::for_test(Purpose::ReleaseStop, Duration::ZERO))).unwrap();
    let target = app.register_app(&editor().id).await.unwrap();
    let act = Act::on(Purpose::GrantTarget, &target);
    let proof = Confirmation::Os(Proof::for_test(act, Duration::ZERO));
    app.enable_target(&target, 1, &[ActionKey::Read, ActionKey::SetText], proof).await.unwrap();
    let name = room.desk.board().targets[0].name.clone();

    let goal = format!("Buka {name} lalu tulis stok hari ini");
    let talk = room.talk();
    room.says(&goal).await;
    room.hears("setujui di layar").await;
    assert!(room.seen().contains(&format!("minta kendali {goal}")));
    sleep(Duration::from_secs(30)).await;
    let board = room.desk.board();
    assert!(board.controls.is_empty() && board.flows.is_empty() && room.statuses().is_empty());
    talk.abort();

    let talk = room.talk();
    room.says("Rangkum pesan WhatsApp yang belum dibaca").await;
    room.hears("Saya kerjakan").await;
    room.hears("harus dibaca dulu").await;
    assert_eq!(room.seen().iter().filter(|seen| *seen == "minta baca").count(), 1);
    sleep(Duration::from_secs(30)).await;
    assert_eq!(room.statuses(), [TaskStatus::Ready]);
    assert!(room.desk.board().flows.is_empty(), "pembacaannya diajukan sendiri");
    assert_eq!(room.seen().iter().filter(|seen| *seen == "minta baca").count(), 1, "diminta berulang kali");
    talk.abort();
}

/// Yang diucapkan tidak masuk audit atau catatan kerja, dan anggota yang tidak boleh bekerja tidak bisa memberi tugas.
#[tokio::test]
async fn what_is_said_leaves_no_trace_and_no_extra_rights() {
    let room = Room::new(&[]).await;
    let talk = room.talk();
    room.says(ORDER).await;
    room.hears("Saya kerjakan").await;
    room.hears("Selesai.").await;
    talk.abort();
    let audit = format!("{:?}", room.desk.storage().audit_events(50).unwrap());
    let journal = format!("{:?}", room.app().events());
    for kept in [audit, journal] {
        assert!(!kept.contains("promosi") && !kept.contains("kopi"), "{kept}");
    }

    room.desk.become_role("viewer");
    let before = room.statuses().len();
    let talk = room.talk();
    room.says("Tulis pengumuman libur").await;
    room.hears("Saya kerjakan").await;
    assert_eq!(alat::code(talk.await.unwrap()), "FORBIDDEN");
    assert_eq!(room.statuses().len(), before);
}
