//! Mengelola tim agen dari chat Telegram: memberi tugas, menerima dan merevisi hasil, menyetujui, mengirim ke cloud,
//! dan agen yang menugaskan agen lain. AC-07, AC-18, AC-20, AC-23, AC-32. T112 sampai T116, T118, T119, dan
//! T121.

mod alat;

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::Duration,
};

use alat::{
    Desk, Device, code,
    layar::{control, editor},
    lokal::penyedia::{Provider as Fake, Script},
    telegram::{FakeTelegram, OWNER, TOKEN},
};
use cosmus_ai_gateway::{Counted, InferenceGateway, Model, Reply, Request, Simulator};
use cosmus_app_core::{
    Allowance, AppService, Confirmation, Flow, LockReason, Needed, NewModel, NewReview, Planned, Repeat,
    Task, TaskDraft, Terms, Timing,
    automation::{ActionKey, FlowStatus},
    cost::CostLimits,
    cost_limits_act, managing_team, new_id, whole_workspace,
};
use cosmus_approval::{Action, ControlKind, Way};
use cosmus_domain::work::{Decision, Provider, TaskStatus, Template};
use cosmus_platform_bridge::{BridgeError, OsSession, Outcome, Permission};
use cosmus_presence::{Act, Proof, Purpose};
use cosmus_workflow_engine::{Definition, Report, StepDraft};

fn proof(act: impl Into<Act>) -> Confirmation {
    Confirmation::Os(Proof::for_test(act, Duration::ZERO))
}

/// Model yang jawabannya ditentukan tes dan mengingat yang diminta darinya.
struct Writer {
    inner: Simulator,
    has_model: bool,
    answers: Mutex<VecDeque<String>>,
    /// Putusan pemeriksa. Yang tidak ditentukan selalu layak.
    verdicts: Mutex<VecDeque<String>>,
    heard: Mutex<Vec<Request>>,
}

fn is_check(request: &Request) -> bool {
    request.prompt.contains("Hasil yang harus diperiksa")
}

impl InferenceGateway for Writer {
    fn models(&self) -> Vec<Model> {
        if self.has_model { self.inner.models() } else { Vec::new() }
    }
    fn count_tokens<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Counted<'a> {
        self.inner.count_tokens(model_ref, request)
    }
    fn generate<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Reply<'a> {
        self.heard.lock().unwrap().push(request.clone());
        let answer = if is_check(request) {
            Some(self.verdicts.lock().unwrap().pop_front().unwrap_or_else(|| "LAYAK".into()))
        } else {
            self.answers.lock().unwrap().pop_front()
        };
        let made = self.inner.generate(model_ref, request);
        Box::pin(async move {
            let mut made = made.await;
            if let Some(answer) = answer {
                made.text = Ok(answer);
            }
            made
        })
    }
}

struct Room {
    desk: Desk,
    telegram: FakeTelegram,
    writer: Arc<Writer>,
}

impl Room {
    async fn with(has_model: bool, provider: Option<url::Url>, answers: &[&str]) -> Self {
        let telegram = FakeTelegram::start();
        let writer = Arc::new(Writer {
            inner: Simulator::new(Duration::ZERO),
            has_model,
            answers: Mutex::new(answers.iter().map(|text| (*text).to_owned()).collect()),
            verdicts: Mutex::default(),
            heard: Mutex::default(),
        });
        let device = Device::with_team(writer.clone(), telegram.base(), provider).await;
        let desk = Desk::on(device).await;
        desk.project();
        let room = Self { desk, telegram, writer };
        let app = room.app();
        app.connect_bot(&TOKEN.into()).await.unwrap();
        let bot = room.desk.board().telegram.bot.clone().unwrap().id;
        app.begin_pairing(&bot, proof(Act::on(Purpose::PairTelegram, &bot))).unwrap();
        let pairing = room.desk.board().telegram.pairing.clone().unwrap();
        room.say(&format!("/start {}", pairing.code));
        let is_there =
            |t: &cosmus_app_core::Telegram| t.pairing.as_ref().is_some_and(|p| p.candidate.is_some());
        room.desk.until(|board| is_there(&board.telegram)).await;
        app.confirm_pairing(OWNER).unwrap();
        room.told("terpasang").await;
        room
    }

    /// Chat-nya sudah boleh mengelola tim, dan otomasi diizinkan.
    async fn new(answers: &[&str]) -> Self {
        let room = Self::with(true, None, answers).await;
        room.put_in_charge().await;
        room
    }

    async fn put_in_charge(&self) {
        let chat = self.chat();
        self.app().allow_chat_team(&chat, proof(managing_team(&chat))).unwrap();
        self.app().release_automation(proof(Purpose::ReleaseStop)).unwrap();
        self.told("boleh mengelola tim").await;
    }

    fn app(&self) -> &AppService {
        &self.desk.device.app
    }

    fn chat(&self) -> String {
        self.desk.board().telegram.bot.clone().unwrap().chat.unwrap().id
    }

    fn say(&self, text: &str) {
        self.telegram.say(OWNER, text, self.app().now_ms());
    }

    /// Menunggu pesan yang memuat teks ini, dan mengembalikan yang terbaru.
    async fn told(&self, text: &str) -> String {
        self.told_times(text, 1).await
    }

    /// Seperti [`Room::told`], setelah pesan seperti itu datang sebanyak ini.
    async fn told_times(&self, text: &str, times: usize) -> String {
        for _ in 0..3_000 {
            let sent = self.telegram.texts(OWNER);
            let mut found = sent.iter().rev().filter(|sent| sent.contains(text));
            if let (Some(last), true) = (found.next(), found.count() + 1 >= times) {
                return last.clone();
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("“{text}” tidak pernah dikirim {times} kali: {:#?}", self.telegram.texts(OWNER));
    }

    async fn ask(&self, command: &str, text: &str) -> String {
        self.say(command);
        self.told(text).await
    }

    /// Menekan tombol dengan tulisan ini di pesan terakhir yang memuat `text`.
    async fn press(&self, text: &str, label: &str) {
        self.told(text).await;
        let keys = self.telegram.keys(text);
        let Some((_, data)) = keys.iter().find(|(known, _)| known == label) else {
            panic!("tidak ada tombol {label} di {text}: {keys:?}")
        };
        self.telegram.press(OWNER, data);
    }

    async fn nothing_told_of(&self, text: &str) {
        tokio::time::sleep(Duration::from_millis(1_000)).await;
        assert!(!self.telegram.texts(OWNER).concat().contains(text));
    }

    async fn nothing_new(&self) {
        let before = self.telegram.texts(OWNER).len();
        tokio::time::sleep(Duration::from_millis(2_500)).await;
        let texts = self.telegram.texts(OWNER);
        assert_eq!(texts.len(), before, "{texts:#?}");
    }

    async fn task(&self, title: &str, status: TaskStatus) -> Task {
        let is_meant = |task: &&Task| task.title.starts_with(title) && task.status == status;
        self.find(|board| board.tasks.iter().find(is_meant).cloned()).await
    }

    /// Semua tugas di proyek dari chat.
    async fn find<T>(&self, wanted: impl Fn(&cosmus_app_core::Board) -> Option<T>) -> T {
        for _ in 0..3_000 {
            let board = self.desk.board();
            let chat = board.projects.iter().find(|project| project.name == "Dari Telegram");
            if let Some(chat) = chat {
                let id = chat.id.clone();
                let board = self.desk.look(|view| view.project_id = Some(id));
                if let Some(found) = wanted(&board) {
                    return found;
                }
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("tidak pernah ada: {:?}", self.desk.board().tasks);
    }

    /// Yang diminta dari pelaksananya.
    fn prompts(&self) -> Vec<String> {
        let heard = self.writer.heard.lock().unwrap();
        heard.iter().filter(|request| !is_check(request)).map(|request| request.prompt.clone()).collect()
    }

    /// Yang diminta dari pemeriksanya.
    fn checks(&self) -> Vec<Request> {
        self.writer.heard.lock().unwrap().iter().filter(|request| is_check(request)).cloned().collect()
    }

    fn judge(&self, verdicts: &[&str]) {
        *self.writer.verdicts.lock().unwrap() = verdicts.iter().map(|text| (*text).to_owned()).collect();
    }

    async fn target(&self) -> String {
        let id = self.app().register_app(&editor().id).await.unwrap();
        let act = proof(Act::on(Purpose::GrantTarget, &id));
        self.app().enable_target(&id, 1, ActionKey::PLANNABLE, act).await.unwrap();
        id
    }

    async fn workflow(&self, title: &str, steps: Vec<Action>, report: Option<Report>) -> String {
        let target = self.target().await;
        let app = self.app();
        let project = self.desk.board().projects[0].id.clone();
        let id = app.create_workflow(&project, title, &new_id()).unwrap();
        let steps = steps.into_iter().map(|action| StepDraft::new(&target, action)).collect();
        let version = app.save_workflow(&id, 1, &Definition::new(steps).reporting(report)).unwrap();
        app.activate_workflow(&id, 2, &version).unwrap();
        self.desk.board().workflows.iter().find(|workflow| workflow.id == id).unwrap().slug.clone()
    }

    async fn flow(&self, status: FlowStatus) -> Flow {
        let board = self.desk.until(|board| board.flows.iter().any(|flow| flow.status == status)).await;
        board.flows.iter().find(|flow| flow.status == status).unwrap().clone()
    }

    fn effects(&self) -> usize {
        self.desk.device.screen.effects().len()
    }

    fn run(&self, sql: &str) {
        self.desk.storage().connection().execute_batch(sql).unwrap();
    }

    fn text(&self, sql: &str) -> String {
        self.desk.storage().connection().query_row(sql, [], |row| row.get(0)).unwrap()
    }
}

fn reference(id: &str) -> &str {
    &id[id.len() - 8..]
}

fn write(value: &str) -> Action {
    Action::SetText { control: control(ControlKind::TextField, "Judul"), value: value.into() }
}

fn read() -> Action {
    Action::Read { control: control(ControlKind::TextArea, "Isi") }
}

// Izin

#[tokio::test]
async fn only_a_chat_with_its_own_proof_manages_the_team() {
    let room = Room::with(true, None, &[]).await;
    for command in ["/agents", "/task Raka rangkum", "@Raka rangkum", "/result 1a2b3c4d", "/work 1a2b3c4d"] {
        let before = room.telegram.texts(OWNER).len();
        room.say(command);
        room.told_times("", before + 1).await;
        let texts = room.telegram.texts(OWNER);
        assert!(texts[before].contains("belum boleh mengelola tim"), "{command}: {}", texts[before]);
    }
    let chat = room.chat();
    let for_reading = proof(Act::on(Purpose::PairTelegram, &chat));
    assert_eq!(code(room.app().allow_chat_team(&chat, for_reading)), "PRESENCE_REQUIRED");
    assert!(!room.desk.board().telegram.bot.clone().unwrap().chat.unwrap().manages_team);

    room.put_in_charge().await;
    let agents = room.ask("/agents", "Tim Anda").await;
    assert!(agents.contains("Raka · ") && agents.contains("Mira · "), "{agents}");
    room.app().forbid_chat_team(&chat).unwrap();
    room.ask("/agents", "belum boleh mengelola tim").await;
}

// Tugas, hasil, dan revisi

#[tokio::test]
async fn a_task_is_given_reported_revised_and_accepted_from_the_chat() {
    let first = "Rangkuman pertama.\n".repeat(300);
    let room = Room::new(&[&first, "Rangkuman kedua, dengan angka."]).await;
    room.ask("/task Orang Lain rangkum", "Tidak ada agen dengan nama itu").await;
    room.say("/task Mira: rangkum penjualan minggu ini\nPakai bahasa yang singkat.");
    let given = room.told("Menerima “rangkum penjualan minggu ini”").await;
    assert!(given.starts_with("Raka · Planner") && given.contains("Mira meneruskannya"), "{given}");
    let task = room.task("rangkum penjualan minggu ini", TaskStatus::Review).await;
    room.told("Setujui menutup tugas ini").await;
    let whole = room.telegram.texts(OWNER).concat();
    assert_eq!(whole.matches("Rangkuman pertama.").count(), 300, "hasilnya sampai seluruhnya");
    assert!(room.prompts()[0].contains("Pakai bahasa yang singkat."));

    let code = reference(&task.id);
    room.ask("/revise", "Tulis catatannya sesudah /revise").await;
    room.say(&format!("/revise {code} tambahkan angka tiap toko"));
    room.told("Menerima catatan revisi").await;
    room.told("Rangkuman kedua, dengan angka.").await;
    let prompt = room.prompts()[1].clone();
    assert!(
        prompt.contains("tambahkan angka tiap toko") && prompt.contains("Rangkuman pertama."),
        "{prompt}"
    );

    room.press("Rangkuman kedua", "Setujui").await;
    room.told("sudah disetujui").await;
    room.task("rangkum penjualan", TaskStatus::Approved).await;
    room.ask(&format!("/revise {code} lagi"), "tidak di tahap yang cocok").await;
    room.ask("/accept 00000000", "Tidak ada tugas dengan kode itu").await;
    room.nothing_new().await;
}

/// AC-58: seluruh pesannya sebuah frasa, jadi yang dikerjakan tulisan panjangnya. Sebagian pesan bukan frasa.
#[tokio::test]
async fn a_phrase_stands_for_what_the_person_wrote_before() {
    let room = Room::new(&["Rangkuman mingguan."]).await;
    let long = "Mira: rangkum penjualan minggu ini\nPakai bahasa yang singkat.";
    room.app().save_phrase("Laporan mingguan", &format!("@{long}")).unwrap();
    room.say(" laporan MINGGUAN! ");
    room.told("Menerima “rangkum penjualan minggu ini”").await;
    room.task("rangkum penjualan minggu ini", TaskStatus::Review).await;
    assert!(room.prompts()[0].contains("Pakai bahasa yang singkat."), "{}", room.prompts()[0]);

    // Frasa tidak pernah menjadi perintah, dan orang yang salah tidak bisa menyimpannya.
    for (phrase, meaning) in
        [("/run", "apa saja"), ("jalankan", "/run laporan"), ("jalankan", " \n/accept 1")]
    {
        assert_eq!(code(room.app().save_phrase(phrase, meaning)), "INVALID_INPUT", "{phrase} {meaning}");
    }
    let id = room.desk.board().phrases[0].id.clone();
    room.app().remove_phrase(&id).unwrap();
    assert!(room.desk.board().phrases.is_empty());
}

/// T169: chat yang belum boleh mengelola tim tidak mendapat apa pun dari sebuah frasa.
#[tokio::test]
async fn a_chat_that_does_not_manage_the_team_has_no_phrases() {
    let room = Room::with(true, None, &[]).await;
    room.app().save_phrase("laporan", "@Mira: rangkum penjualan rahasia").unwrap();
    room.say("laporan");
    room.nothing_told_of("rahasia").await;
    assert!(room.prompts().is_empty());
}

/// AC-32: pekerjaan di perangkat ini jalan terus selagi COSMUS terkunci, seperti jadwal.
#[tokio::test]
async fn a_locked_app_still_works_on_this_device_and_reports() {
    let room = Room::new(&["Selesai selagi terkunci."]).await;
    room.app().lock();
    room.say("/task Raka susun rencana");
    room.told("Selesai selagi terkunci.").await;
    room.press("Selesai selagi terkunci.", "Setujui").await;
    room.told("sudah disetujui").await;
}

#[tokio::test]
async fn an_approved_result_puts_other_agents_to_work() {
    let plan = "Rencananya siap.\nTUGASKAN @Nara: tulis naskah promosi\nTUGASKAN @Sari: periksa harga";
    // Sari pemeriksa, jadi planner memilih pelaksananya dan Sari tetap yang memeriksa.
    let room = Room::new(&[plan, "Naskahnya selesai.", "Harganya benar."]).await;
    room.say("@Raka susun promosi kopi");
    room.press("2 tugas untuk agen lain", "Setujui dan tugaskan").await;
    let given = room.told("Menerima “tulis naskah promosi”").await;
    assert!(given.starts_with("Raka · Planner") && given.contains("Nara meneruskannya"), "{given}");
    let naskah = room.told("Naskahnya selesai.").await;
    assert!(naskah.starts_with("Nara · ") && naskah.contains("Sudah diperiksa Sari"), "{naskah}");
    let harga = room.told("Harganya benar.").await;
    assert!(harga.starts_with("Mira · ") && harga.contains("Sudah diperiksa Sari"), "{harga}");
    assert!(room.prompts()[1].contains("Rencananya siap."), "hasil yang disetujui menjadi bahannya");
    assert_eq!(room.text("SELECT count(*) || '' FROM delegations"), "2");
}

/// Permintaan 27 Desember 2026: planner, pelaksana, QA, lalu hasil.
#[tokio::test]
async fn every_order_goes_through_the_planner_a_worker_and_a_checker() {
    let room = Room::new(&["Penjualan naik 5 persen."]).await;
    room.say("/task Raka rangkum penjualan");
    let report = room.told("Penjualan naik 5 persen.").await;
    assert!(report.starts_with("Mira · ") && report.contains("Sudah diperiksa Sari: layak."), "{report}");
    let texts = room.telegram.texts(OWNER);
    let at = |part: &str| {
        texts.iter().position(|text| text.contains(part)).unwrap_or_else(|| panic!("{part}: {texts:#?}"))
    };
    let order = [
        at("Rencana:\n1. Mira mengerjakannya\n2. Sari memeriksa hasilnya"),
        at("Mulai mengerjakan “rangkum penjualan”"),
        at("Berikutnya diperiksa Sari."),
        at("Penjualan naik 5 persen."),
    ];
    assert!(order.is_sorted(), "{texts:#?}");
    let checks = room.checks();
    assert_eq!((room.prompts().len(), checks.len()), (1, 1));
    assert!(checks[0].system.contains("Anda Sari") && checks[0].prompt.contains("Penjualan naik 5 persen."));

    // Yang diputuskan orangnya adalah kerjanya, dan XP-nya milik yang mengerjakan.
    room.press("Penjualan naik 5 persen.", "Setujui").await;
    room.told("sudah disetujui").await;
    let earned = "SELECT group_concat(a.display_name) FROM xp_events x JOIN agents a ON a.id = x.agent_id";
    assert_eq!(room.text(earned), "Mira");
}

#[tokio::test]
async fn the_checker_sends_the_work_back_once_and_then_the_person_decides() {
    let room = Room::new(&["Totalnya 41.", "Totalnya 42.", "Totalnya 40, per toko."]).await;
    room.judge(&["PERBAIKI: totalnya 40", "PERBAIKI: masih bukan 40", "LAYAK"]);
    room.say("/task Mira rangkum penjualan");
    let returned = room.told("Meminta perbaikan untuk").await;
    // Yang dicari kalimatnya, bukan "40" saja: nomor tugasnya acak dan bisa memuat angka itu.
    assert!(returned.starts_with("Sari · QA") && !returned.contains("totalnya 40"), "{returned}");
    let report = room.told("Totalnya 42.").await;
    assert!(report.contains("Catatan Sari yang belum diperbaiki:\nmasih bukan 40"), "{report}");
    let again = room.prompts()[1].clone();
    assert!(again.contains("Catatan peninjau: totalnya 40") && again.contains("Totalnya 41."), "{again}");
    room.nothing_new().await;
    assert_eq!((room.prompts().len(), room.checks().len()), (2, 2), "tidak berputar terus");
    assert!(!room.telegram.texts(OWNER).concat().contains("Totalnya 41."), "yang ditolak QA tidak dikirim");

    // Catatan orangnya memulai putaran baru, dan hasilnya diperiksa lagi.
    let task = room.task("rangkum penjualan", TaskStatus::Review).await;
    room.say(&format!("/revise {} pisahkan per toko", reference(&task.id)));
    let done = room.told("Totalnya 40, per toko.").await;
    assert!(done.contains("Sudah diperiksa Sari: layak."), "{done}");
    assert!(room.prompts()[2].contains("Totalnya 42.") && room.prompts()[2].contains("pisahkan per toko"));
}

/// Tanpa pemeriksa yang aktif tidak ada alur yang dijanjikan, dan tugasnya tetap selesai.
#[tokio::test]
async fn without_a_checker_the_named_agent_works_alone() {
    let room = Room::new(&["Selesai sendiri."]).await;
    for agent in
        room.app().opened().unwrap().unwrap().office.agents.iter().filter(|agent| agent.role_key == "qa")
    {
        room.app().set_agent_active(&agent.id, agent.version, false).unwrap();
    }
    room.say("/task Mira rangkum penjualan");
    let given = room.told("Menerima “rangkum penjualan”").await;
    assert!(given.starts_with("Mira · ") && !given.contains("Rencana:"), "{given}");
    let report = room.told("Selesai sendiri.").await;
    assert!(!report.contains("iperiksa"), "{report}");
    assert!(room.checks().is_empty());
}

// Kalimat biasa

/// Keluhan 27 Desember 2026: agennya minta keterangan, lalu jawabannya dijawab "Perintah ini tidak dikenal".
#[tokio::test]
async fn a_plain_sentence_answers_the_agent_that_waits_for_it() {
    let room = Room::new(&["BELUM BISA: harga kopinya belum disebutkan.", "Kopi 18.000 per cangkir."]).await;
    room.say("Harganya 18.000");
    room.told("Belum ada tugas yang menunggu jawaban Anda").await;
    room.say("/task Raka tulis daftar harga");
    room.told("harga kopinya belum disebutkan").await;
    room.say("Harganya 18.000 per cangkir");
    room.told("Kopi 18.000 per cangkir.").await;
    assert!(room.prompts()[1].contains("Harganya 18.000 per cangkir"), "{}", room.prompts()[1]);
    let texts = room.telegram.texts(OWNER).concat();
    assert!(!texts.contains("Perintah ini tidak dikenal"), "{texts}");
    assert_eq!(room.count("tasks WHERE title <> ''"), "1");

    // Setuju tidak pernah dibaca dari kalimat. Itu selalu tombolnya.
    room.say("ok");
    room.nothing_told_of("sudah disetujui").await;
    room.task("tulis daftar harga", TaskStatus::Review).await;
}

// Aplikasi lain

/// AC-18 dan AC-20: menulis di aplikasi lain disetujui dari chat, dengan nilainya terlihat utuh.
#[tokio::test]
async fn a_writing_run_is_approved_step_by_step_from_the_chat() {
    let room = Room::new(&[]).await;
    let slug = room.workflow("Isi judul", vec![read(), write("Stok aman")], None).await;
    room.say(&format!("/run {slug}"));
    let plan = room.told("Setujui rencana run").await;
    assert!(plan.contains("Isi judul") && plan.contains("“Stok aman”"), "{plan}");
    assert_eq!(room.effects(), 0);
    room.press("Setujui rencana run", "Setujui").await;
    let step = room.told("Setujui langkah 2 dari 2").await;
    assert!(step.contains("“Stok aman”"), "{step}");
    assert_eq!(room.effects(), 1, "baru yang membaca");
    room.press("Setujui langkah 2 dari 2", "Setujui").await;
    room.told("selesai.").await;
    room.flow(FlowStatus::Succeeded).await;
    assert_eq!(room.effects(), 2);
    let decided = "SELECT group_concat(DISTINCT decision || ' ' || channel) FROM approval_decisions";
    assert_eq!(room.text(decided), "approve telegram");

    // Yang ditolak tidak berjalan.
    room.say(&format!("/run {slug}"));
    room.flow(FlowStatus::PendingApproval).await;
    room.told_times("Setujui rencana run", 2).await;
    room.press("Setujui rencana run", "Tolak").await;
    room.told("dibatalkan").await;
    room.flow(FlowStatus::Cancelled).await;
    assert_eq!(room.effects(), 2);
}

/// Mengunci COSMUS menghentikan otomasi. Orangnya diberi tahu apa yang harus dilakukan, bukan dibiarkan menunggu.
#[tokio::test]
async fn what_waits_behind_a_lock_is_told_and_asked_afterwards() {
    let room = Room::new(&[]).await;
    let slug = room.workflow("Isi judul", vec![write("a")], None).await;
    room.say(&format!("/run {slug}"));
    room.told("Setujui rencana run").await;
    let old = room.telegram.keys("Setujui rencana run")[0].1.clone();
    room.app().lock();
    room.telegram.press(OWNER, &old);
    room.told("sedang terkunci").await;
    assert_eq!(room.effects(), 0);

    room.desk.device.unlock();
    room.telegram.press(OWNER, &old);
    room.told("Otomasi sedang dihentikan").await;
    room.app().release_automation(proof(Purpose::ReleaseStop)).unwrap();
    room.telegram.press(OWNER, &old);
    room.told("Tombol ini tidak berlaku lagi").await;
    assert_eq!(room.effects(), 0);
    room.say("/approvals");
    room.told_times("Setujui rencana run", 2).await;
    room.press("Setujui rencana run", "Setujui").await;
    room.press("Setujui langkah 1", "Setujui").await;
    room.flow(FlowStatus::Succeeded).await;
}

/// Jadwal boleh mengajukan run selagi terkunci. Pertanyaannya menunggu kunci dan otomasinya dibuka.
#[tokio::test]
async fn a_run_proposed_behind_a_lock_is_told_then_asked() {
    let room = Room::new(&[]).await;
    room.workflow("Isi judul", vec![write("a")], None).await;
    let (project, id) = {
        let board = room.desk.board();
        (board.projects[0].id.clone(), board.workflows[0].id.clone())
    };
    let work = Planned::Workflow { id, values: Vec::new() };
    let minute = (room.app().now_ms() / 60_000 + 3) % 1_440;
    let (hour, minute) = (i8::try_from(minute / 60).unwrap(), i8::try_from(minute % 60).unwrap());
    let timing = Timing::new(Repeat::Daily, hour, minute, "UTC").unwrap();
    room.app().create_schedule(&project, &work, &timing, true, &new_id()).unwrap();
    room.app().lock();
    room.desk.device.verify_after(4 * 60_000).await;
    room.told("COSMUS sedang terkunci. Buka kuncinya").await;
    room.desk.device.unlock();
    room.told("otomasi sedang dihentikan").await;
    room.nothing_new().await;
    assert!(room.telegram.keys("Setujui rencana run").is_empty());
    room.app().release_automation(proof(Purpose::ReleaseStop)).unwrap();
    room.told("Setujui rencana run").await;
}

/// Laporan dari aplikasi lain diumumkan dulu. Isinya baru keluar setelah orangnya memintanya.
#[tokio::test]
async fn a_report_from_an_app_waits_for_its_button() {
    let room = Room::new(&["Budi menawar 45 ribu."]).await;
    let agent = room.app().opened().unwrap().unwrap().office.agents[1].id.clone();
    let tour = Action::ScreenTour { window: None, names: vec!["Tim Toko".into()], way: Way::Up, pages: 2 };
    let report = Report::new("Rangkum isinya.", agent);
    let slug = room.workflow("Baca grup", vec![tour], Some(report)).await;
    room.desk.device.screen.screen().end = Some(Outcome::Read("## Tim Toko\nBudi: 45 ribu ya".into()));
    room.say(&format!("/run {slug}"));
    let plan = room.told("Setujui rencana run").await;
    assert!(plan.contains("Tim Toko") && plan.contains("Mira") && plan.contains("Rangkum isinya."), "{plan}");
    room.press("Setujui rencana run", "Setujui").await;
    room.press("Setujui langkah 1", "Setujui").await;
    let held = room.told("Bahannya berasal dari aplikasi lain").await;
    assert!(held.starts_with("Mira · "), "{held}");
    room.nothing_new().await;
    assert!(!room.telegram.texts(OWNER).concat().contains("45 ribu"));

    // Selagi terkunci isinya tidak keluar, dan tombolnya belum terpakai.
    room.app().lock();
    room.told("COSMUS di komputer terkunci.").await;
    room.press("Bahannya berasal dari aplikasi lain", "Kirim isi").await;
    room.told("COSMUS sedang terkunci").await;
    room.nothing_new().await;
    assert!(!room.telegram.texts(OWNER).concat().contains("45 ribu"));
    room.desk.device.unlock();

    room.press("Bahannya berasal dari aplikasi lain", "Kirim isi").await;
    room.told("Budi menawar 45 ribu.").await;
    let audit = "SELECT count(*) || '' FROM audit_events WHERE action = 'telegram.show_result'";
    assert_eq!(room.text(audit), "1");
}

// Membaca aplikasi yang disebut tugasnya

/// Keluhan 27 Desember 2026: agen diminta merangkum grup, lalu bekerja tanpa isi percakapannya.
#[tokio::test]
async fn a_task_about_an_app_reads_it_before_the_agent_writes() {
    let room = Room::new(&["Stok kopi tinggal 40 kg."]).await;
    room.target().await;
    room.desk.device.screen.screen().talks = vec!["Tim Gudang".into(), "Tim Toko".into()];
    room.desk.device.screen.screen().end = Some(Outcome::Read("## Tim Gudang\nBudi: kopi 40 kg".into()));
    room.say("/task Mira rangkum semua chat grup di Editor kerja lalu laporkan");
    let plan = room.told("Setujui rencana run").await;
    for part in ["Tim Gudang", "Tim Toko", "Mira", "Baca Editor kerja untuk tugas", "Langsung baca"] {
        assert!(plan.contains(part), "{part}: {plan}");
    }
    // Sebelum disetujui jendelanya hanya dilihat, dan agennya belum bekerja.
    assert_eq!((room.effects(), room.prompts().len()), (0, 0));
    room.press("Setujui rencana run", "Setujui").await;
    room.press("Setujui langkah 1", "Setujui").await;
    let held = room.told("Bahannya berasal dari aplikasi lain").await;
    assert!(held.starts_with("Mira · "), "{held}");
    assert!(room.prompts()[0].contains("Budi: kopi 40 kg"), "{}", room.prompts()[0]);
    room.press("Bahannya berasal dari aplikasi lain", "Kirim isi").await;
    room.told("Stok kopi tinggal 40 kg.").await;
    assert_eq!((room.effects(), room.prompts().len()), (1, 1));
}

#[tokio::test]
async fn only_the_talks_that_were_named_are_opened() {
    let room = Room::new(&[]).await;
    room.target().await;
    room.desk.device.screen.screen().talks = ["Ibu", "Tim Gudang", "Tim Toko"].map(Into::into).into();
    let plan = room.ask("/task Mira rangkum chat Tim Toko di Editor kerja", "Setujui rencana run").await;
    assert!(plan.contains("Tim Toko") && !plan.contains("Ibu") && !plan.contains("Tim Gudang"), "{plan}");
}

// Langsung baca

/// Percakapan yang ada di layar tiruannya, dan isi yang terbaca dari sana.
const SEEN: &str = "## Tim Gudang\nBudi: kopi 40 kg";
const ORDER: &str = "/task Mira rangkum semua chat grup di Editor kerja lalu laporkan";
const REPORT: &str = "Stok kopi tinggal 40 kg.";

impl Room {
    /// Aplikasinya sudah menampilkan percakapan, dan modelnya siap menulis laporannya.
    async fn with_talks() -> Self {
        let room = Self::new(&[REPORT]).await;
        room.show_talks();
        room
    }

    fn show_talks(&self) {
        let mut screen = self.desk.device.screen.screen();
        screen.talks = vec!["Tim Gudang".into()];
        screen.end = Some(Outcome::Read(SEEN.into()));
    }

    fn looks(&self) -> usize {
        self.desk.device.screen.screen().looks
    }

    /// Mengizinkan aplikasinya dengan Langsung baca, seperti yang dipilihkan di desktop.
    async fn let_read(&self) -> String {
        let id = self.app().register_app(&editor().id).await.unwrap();
        self.allow(&id, 1, true).await;
        id
    }

    async fn allow(&self, id: &str, version: u32, reads_on_request: bool) {
        let allowance = Allowance { actions: ActionKey::PLANNABLE, reads_on_request };
        let act = proof(Act::on(Purpose::GrantTarget, id));
        self.app().enable_target(id, version, allowance, act).await.unwrap();
    }

    fn was_asked(&self) -> bool {
        self.telegram.texts(OWNER).iter().any(|text| text.contains("Setujui rencana"))
    }
}

/// Keluhan 27 Desember 2026: "seharusnya agen bisa langsung bekerja dan melaporkannya". Satu perintah, tanpa satu
/// tombol pun, sampai isinya ada di chat. Juga selagi COSMUS terkunci. T121.
#[tokio::test]
async fn one_order_is_read_and_reported_without_any_button() {
    let room = Room::with_talks().await;
    room.let_read().await;
    room.app().lock();
    room.told("COSMUS di komputer terkunci.").await;
    room.say(ORDER);
    let report = room.told(REPORT).await;
    assert!(report.starts_with("Mira · ") && report.contains("Hasil “rangkum semua chat grup"), "{report}");
    assert!(room.prompts()[0].contains("Budi: kopi 40 kg"), "{}", room.prompts()[0]);
    assert!(!room.was_asked(), "{:#?}", room.telegram.texts(OWNER));
    assert_eq!((room.effects(), room.count("tasks")), (1, "1".into()));
    // Jurnalnya tetap mencatat siapa yang memutuskan, dan lewat apa.
    let decided = "SELECT group_concat(DISTINCT decision || ' ' || channel) FROM approval_decisions";
    assert_eq!(room.text(decided), "approve telegram");
    let ordered = "SELECT min(count(*), 2) || '' FROM audit_events WHERE action = 'approval.by_order'";
    assert_eq!(room.text(ordered), "2", "rencana dan langkahnya");

    let texts = room.telegram.texts(OWNER);
    let at = |part: &str| texts.iter().position(|text| text.contains(part)).unwrap();
    assert!(at("Menerima “rangkum") < at(REPORT), "{texts:#?}");
    room.nothing_new().await;
    assert_eq!((room.effects(), room.prompts().len()), (1, 1), "satu perintah dibaca satu kali");
}

/// Perintahnya datang sebelum aplikasinya diizinkan. Sesudah diizinkan di komputer, tidak ada yang dikirim ulang.
#[tokio::test]
async fn an_order_waits_for_the_permission_and_goes_on_by_itself() {
    let room = Room::with_talks().await;
    room.say(ORDER);
    let held = room.told("Menyimpan “rangkum semua chat grup").await;
    for part in ["belum diizinkan", "tekan Izinkan", "tidak perlu dikirim ulang"] {
        assert!(held.contains(part), "{part}: {held}");
    }
    let board = room.desk.until(|board| !board.telegram.unmet.is_empty()).await;
    assert_eq!((board.telegram.unmet.len(), board.telegram.unmet[0].needed), (1, Needed::App));
    room.nothing_new().await;
    assert_eq!((room.effects(), room.prompts().len(), room.count("workflow_runs")), (0, 0, "0".into()));

    room.let_read().await;
    room.told(REPORT).await;
    room.desk.until(|board| board.telegram.unmet.is_empty()).await;
    assert!(!room.was_asked());
    assert_eq!((room.effects(), room.count("tasks")), (1, "1".into()));
}

/// WhatsApp dikenali walaupun belum terdaftar dan tidak terbuka, dan kartunya di komputer menyebut namanya.
#[tokio::test]
async fn a_known_talk_app_is_named_while_its_permission_is_missing() {
    let room = Room::new(&[]).await;
    room.say("/task Mira coba buka aplikasi whatsapp dan periksa semua chat pada semua group");
    room.told("belum diizinkan").await;
    let board = room.desk.until(|board| !board.telegram.unmet.is_empty()).await;
    let unmet = &board.telegram.unmet[0];
    assert_eq!((unmet.app.as_deref(), &unmet.target_id), (Some("WhatsApp"), &None));
    assert_eq!(room.app().register_named("WhatsApp").await.unwrap(), None, "belum terbuka");
    let id = room.app().register_named("Editor kerja").await.unwrap().expect("yang terbuka didaftarkan");
    let target = room.desk.board().targets.iter().find(|target| target.id == id).cloned().unwrap();
    assert!(!target.is_enabled && !target.reads_on_request, "mendaftarkan belum mengizinkan apa pun");
}

/// Nama WhatsApp di macOS yang sebenarnya, dengan karakter tak terlihat di depannya.
const WHATSAPP: &str = "\u{200E}WhatsApp";
const TO_WHATSAPP: &str = "/task Mira coba buka aplikasi whatsapp dan periksa semua chat pada semua group";

/// Keluhan 27 Desember 2026: "sudah saya izinkan namun alertnya tidak pernah hilang".
#[tokio::test]
async fn whatsapp_is_recognised_by_the_name_macos_really_gives_it() {
    let room = Room::with_talks().await;
    room.desk.device.screen.screen().editor_name = WHATSAPP.into();
    room.say(TO_WHATSAPP);
    room.told("belum diizinkan").await;
    room.desk.until(|board| !board.telegram.unmet.is_empty()).await;
    let id = room.app().register_named("WhatsApp").await.unwrap().expect("sedang terbuka");
    // Kartunya langsung menunjuk aplikasi yang baru didaftarkan itu.
    let board = room.desk.until(|board| board.telegram.unmet.iter().any(|u| u.target_id.is_some())).await;
    assert_eq!(board.telegram.unmet[0].target_id.as_ref(), Some(&id));
    assert_eq!(board.targets.iter().find(|target| target.id == id).unwrap().name, "WhatsApp");
    room.allow(&id, 1, true).await;
    room.told(REPORT).await;
    room.desk.until(|board| board.telegram.unmet.is_empty()).await;
}

/// Yang terlanjur tersimpan dengan ID-nya sebagai nama mendapat namanya sendiri, tanpa diizinkan ulang.
#[tokio::test]
async fn an_app_that_was_saved_under_its_id_goes_on_without_another_press() {
    let room = Room::with_talks().await;
    let id = room.let_read().await;
    room.desk.device.screen.screen().editor_name = WHATSAPP.into();
    room.run("UPDATE automation_targets SET display_name = app_identity");
    room.say(TO_WHATSAPP);
    room.told(REPORT).await;
    let board = room.desk.until(|board| board.telegram.unmet.is_empty()).await;
    let target = board.targets.iter().find(|target| target.id == id).unwrap();
    assert_eq!((target.name.as_str(), target.is_enabled, target.reads_on_request), ("WhatsApp", true, true));
}

/// Aplikasi lain yang berganti nama menjadi WhatsApp tidak mewarisi izin apa pun.
#[tokio::test]
async fn only_the_same_app_gets_its_name_back() {
    let room = Room::with_talks().await;
    room.let_read().await;
    let other = "'com.contoh.lain'";
    room.run(&format!(
        "UPDATE automation_targets SET display_name = {other}, app_identity = {other}, \
                       grant_version = grant_version + 1"
    ));
    room.desk.device.screen.screen().editor_name = WHATSAPP.into();
    room.say(TO_WHATSAPP);
    room.told("belum diizinkan").await;
    room.nothing_new().await;
    assert_eq!((room.effects(), room.prompts().len()), (0, 0));
    assert_eq!(room.desk.board().targets[0].name, "com.contoh.lain");
}

/// Kartunya hilang bersama tugasnya, atau begitu chatnya tidak lagi mengelola tim.
#[tokio::test]
async fn the_card_goes_away_with_what_it_was_waiting_for() {
    let room = Room::with_talks().await;
    room.say(ORDER);
    room.desk.until(|board| !board.telegram.unmet.is_empty()).await;
    let task = room.task("rangkum", TaskStatus::Ready).await;
    room.app().delete_task(&task.id, task.version, &[]).unwrap();
    room.desk.until(|board| board.telegram.unmet.is_empty()).await;

    room.say(ORDER);
    room.desk.until(|board| !board.telegram.unmet.is_empty()).await;
    room.app().forbid_chat_team(&room.chat()).unwrap();
    room.desk.until(|board| board.telegram.unmet.is_empty()).await;
}

/// Aplikasi yang berkasnya baru diganti sudah diizinkan, jadi orangnya tidak disuruh mengizinkannya lagi.
#[tokio::test]
async fn an_app_that_was_just_updated_is_not_called_forbidden() {
    let room = Room::with_talks().await;
    room.let_read().await;
    let signer = room.desk.device.screen.screen().signer.take();
    room.say(ORDER);
    let held = room.told("baru diperbarui").await;
    assert!(held.contains("buka lagi") && !held.contains("belum diizinkan"), "{held}");
    assert!(room.desk.board().telegram.unmet.is_empty());
    assert_eq!((room.effects(), room.prompts().len()), (0, 0));
    room.desk.device.screen.screen().signer = signer;
    room.desk.device.verify_after(60_000).await;
    room.told(REPORT).await;
}

/// 27 Desember 2026, di Mac pengguna: pengenal tulisan macOS berhenti bekerja, dan yang sampai ke chat hanya "gagal
/// dijalankan". Sebabnya disebut, dan perintahnya berlanjut sendiri begitu layarnya terbaca lagi.
#[tokio::test]
async fn an_order_says_that_the_screen_reader_is_broken_and_goes_on_later() {
    let room = Room::with_talks().await;
    room.let_read().await;
    room.desk.device.screen.screen().is_unreadable = true;
    room.say(ORDER);
    let held = room.told("pembaca layar milik sistem").await;
    assert!(held.contains("mencobanya lagi sendiri") && !held.contains("gagal dijalankan"), "{held}");
    // Yang diketahui sebabnya tidak memenuhi catatan kerja.
    assert!(!room.app().diagnosis().contains("order.failed"));
    room.desk.device.screen.screen().is_unreadable = false;
    room.desk.device.verify_after(60_000).await;
    room.told(REPORT).await;
}

/// Kegagalan yang tidak punya kalimat sendiri tetap bisa dicari sebabnya, dan tidak menghentikan perintahnya.
#[tokio::test]
async fn an_unnamed_failure_is_written_down_and_tried_again() {
    let room = Room::with_talks().await;
    room.let_read().await;
    room.run(
        "CREATE TRIGGER penuh BEFORE INSERT ON workflow_versions BEGIN SELECT RAISE(ABORT, 'penuh'); END",
    );
    room.say(ORDER);
    let held = room.told("belum bisa disiapkan").await;
    assert!(held.contains("mencobanya lagi sendiri") && held.contains("Catatan kerja"), "{held}");
    assert!(room.app().diagnosis().contains("order.failed"), "{}", room.app().diagnosis());
    room.run("DROP TRIGGER penuh");
    room.desk.device.verify_after(60_000).await;
    room.told(REPORT).await;
}

/// Agen tidak pernah bekerja tanpa bahannya. Orangnya tahu apa yang kurang, satu kali untuk tiap sebab, dan perintah
/// yang sama berlanjut begitu yang kurang itu ada.
#[tokio::test]
async fn every_missing_piece_is_told_once_and_then_the_order_goes_on() {
    let room = Room::new(&[REPORT]).await;
    let later = async || {
        room.desk.device.verify_after(60_000).await;
    };
    let screen = || room.desk.device.screen.screen();
    let id = room.let_read().await;
    room.say(ORDER);
    room.told("daftar percakapannya tidak terbaca").await;
    room.show_talks();
    screen().screen_permission = Permission::Missing;
    later().await;
    room.told("belum mendapat izin Perekaman Layar").await;
    room.desk.until(|board| board.telegram.unmet.iter().any(|unmet| unmet.needed == Needed::Screen)).await;
    screen().screen_permission = Permission::Granted;
    screen().input_permission = Permission::Missing;
    later().await;
    room.told("belum mendapat izin Aksesibilitas").await;
    room.desk.until(|board| board.telegram.unmet.iter().any(|unmet| unmet.needed == Needed::Controls)).await;
    screen().input_permission = Permission::Granted;
    screen().copies = 0;
    later().await;
    room.told("tidak terbuka atau jendelanya tidak terlihat").await;
    screen().copies = 1;
    room.app().disable_target(&id, 2).unwrap();
    later().await;
    room.told("aplikasinya belum diizinkan").await;
    screen().session = OsSession::Locked;
    room.allow(&id, 3, true).await;
    later().await;
    room.told("komputernya terkunci atau sedang tidur").await;
    let looks = room.looks();
    later().await;
    room.nothing_new().await;
    assert_eq!(room.looks(), looks, "komputer yang terkunci tidak pernah dilihat");
    assert_eq!((room.effects(), room.prompts().len(), room.count("workflow_runs")), (0, 0, "0".into()));

    screen().session = OsSession::Interactive;
    later().await;
    room.told(REPORT).await;
    let texts = room.telegram.texts(OWNER);
    let held = texts.iter().filter(|text| text.contains("Menyimpan “")).count();
    assert_eq!((held, room.effects(), room.count("tasks")), (6, 1, "1".into()), "{texts:#?}");
}

/// Menghentikan otomasi selalu menang atas perintah dari chat, sampai orangnya sendiri mengizinkannya lagi.
#[tokio::test]
async fn an_order_never_gets_past_the_person_who_stopped_automation() {
    let room = Room::with_talks().await;
    room.let_read().await;
    room.app().stop_automation().unwrap();
    room.told("Otomasi dihentikan.").await;
    let looks = room.looks();
    room.say(ORDER);
    room.told("otomasi sedang dihentikan").await;
    room.nothing_new().await;
    assert_eq!((room.looks(), room.effects(), room.count("workflow_runs")), (looks, 0, "0".into()));
    room.app().release_automation(proof(Purpose::ReleaseStop)).unwrap();
    room.told(REPORT).await;
    assert_eq!(room.effects(), 1);
}

// Sesudah COSMUS dibuka lagi

impl Room {
    fn lock_reason(&self) -> Option<LockReason> {
        self.app().status().unwrap().lock
    }

    /// Memberi pekerjaan latar waktu yang cukup untuk membuka ruang kerjanya, bila memang boleh.
    async fn stays_closed(&self) {
        for _ in 0..3 {
            self.desk.device.verify_after(60_000).await;
            tokio::time::sleep(Duration::from_millis(400)).await;
        }
        assert!(!self.app().holds_open_workspace());
        assert_eq!(self.lock_reason(), Some(LockReason::Started));
    }
}

/// Keluhan 27 Desember 2026: perintahnya tersimpan selagi komputernya terkunci, lalu COSMUS diperbarui dan dibuka lagi.
/// Sejak itu tidak ada yang berjalan sampai Touch ID dipakai. T122.
#[tokio::test]
async fn an_order_goes_on_after_cosmus_is_opened_again_without_anyone_unlocking_it() {
    let mut room = Room::with_talks().await;
    room.let_read().await;
    room.desk.device.screen.screen().session = OsSession::Locked;
    room.say(ORDER);
    room.told("komputernya terkunci atau sedang tidur").await;
    room.desk.restart_unattended();
    room.stays_closed().await;
    assert_eq!((room.looks(), room.effects()), (0, 0), "komputernya masih terkunci");

    room.desk.device.screen.screen().session = OsSession::Interactive;
    room.told(REPORT).await;
    assert!(!room.was_asked(), "{:#?}", room.telegram.texts(OWNER));
    assert_eq!((room.effects(), room.prompts().len()), (1, 1));
    // Layarnya sendiri tidak ikut terbuka.
    assert_eq!(room.lock_reason(), Some(LockReason::Started));
    assert_eq!(code(room.app().opened()), "APP_LOCKED");

    // Perintah berikutnya juga dilayani, tanpa membuka apa pun.
    room.say("/status");
    room.told("COSMUS menyala dan terkunci.").await;
}

/// Yang tidak pernah boleh berjalan selagi terkunci tetap menunggu orangnya, juga sesudah COSMUS dibuka lagi.
#[tokio::test]
async fn opening_cosmus_again_approves_nothing_else() {
    let mut room = Room::with_talks().await;
    let id = room.app().register_app(&editor().id).await.unwrap();
    room.allow(&id, 1, false).await;
    room.desk.restart_unattended();
    let looks = room.looks();
    room.say(ORDER);
    let held = room.told("Menyimpan “rangkum").await;
    assert!(held.contains("COSMUS di komputer terkunci"), "{held}");
    room.nothing_new().await;
    assert_eq!((room.looks(), room.effects(), room.prompts().len()), (looks, 0, 0));
}

#[tokio::test]
async fn a_person_who_stopped_automation_is_still_obeyed_after_a_restart() {
    let mut room = Room::with_talks().await;
    room.let_read().await;
    room.app().stop_automation().unwrap();
    room.told("Otomasi dihentikan.").await;
    room.desk.restart_unattended();
    let looks = room.looks();
    room.say(ORDER);
    room.told("otomasi sedang dihentikan").await;
    room.nothing_new().await;
    assert_eq!((room.looks(), room.effects()), (looks, 0));
}

/// Tanpa chat yang mengelola tim, ruang kerjanya menunggu orangnya seperti sebelumnya.
#[tokio::test]
async fn a_workspace_is_only_opened_for_a_chat_in_charge() {
    let mut room = Room::with_talks().await;
    room.app().forbid_chat_team(&room.chat()).unwrap();
    room.desk.restart_unattended();
    room.stays_closed().await;
}

/// Ruang kerja yang ditutup orangnya sendiri tidak dibuka lagi di belakangnya.
#[tokio::test]
async fn a_workspace_that_was_closed_by_hand_stays_closed() {
    let mut room = Room::with_talks().await;
    room.desk.restart();
    room.app().close_workspace();
    room.app().lock();
    room.desk.device.verify_after(60_000).await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    assert!(!room.app().holds_open_workspace());
}

/// Tanpa Langsung baca, perintah yang sama tetap ditanyakan, dan selagi terkunci aplikasinya tidak dilihat.
#[tokio::test]
async fn an_app_without_direct_reading_is_still_asked_first() {
    let room = Room::with_talks().await;
    let id = room.app().register_app(&editor().id).await.unwrap();
    room.allow(&id, 1, false).await;
    room.app().lock();
    room.told("COSMUS di komputer terkunci.").await;
    let looks = room.looks();
    room.say(ORDER);
    let held = room.told("Menyimpan “rangkum").await;
    assert!(held.contains("COSMUS di komputer terkunci") && held.contains("Langsung baca"), "{held}");
    room.nothing_new().await;
    assert_eq!(room.looks(), looks);
    // Sesudah terkunci, otomasinya masih berhenti sampai orangnya mengizinkannya berjalan lagi.
    room.desk.device.unlock();
    room.desk.device.verify_after(2_000).await;
    room.told_times("Menyimpan “rangkum", 2).await;
    room.nothing_new().await;
    assert_eq!(room.looks(), looks);
    room.app().release_automation(proof(Purpose::ReleaseStop)).unwrap();
    let asked = room.told("Setujui rencana run").await;
    assert!(asked.contains("Langsung baca"), "{asked}");
    room.nothing_new().await;
    assert_eq!((room.effects(), room.prompts().len()), (0, 0));
}

/// Yang dicabut selagi perintahnya menunggu tidak pernah dikerjakan.
#[tokio::test]
async fn an_order_ends_with_the_chat_that_gave_it() {
    let room = Room::with_talks().await;
    room.say(ORDER);
    room.told("Menyimpan “rangkum").await;
    room.app().forbid_chat_team(&room.chat()).unwrap();
    assert_eq!(room.count("chat_orders"), "0");
    room.let_read().await;
    room.nothing_new().await;
    // Mengizinkan chat itu lagi tidak menghidupkan perintah lamanya.
    let chat = room.chat();
    room.app().allow_chat_team(&chat, proof(managing_team(&chat))).unwrap();
    room.told_times("boleh mengelola tim", 2).await;
    room.nothing_new().await;
    assert_eq!((room.looks(), room.effects(), room.prompts().len()), (0, 0, 0));
}

/// Yang menulis, menekan, atau membuka tidak pernah ikut Langsung baca.
#[tokio::test]
async fn direct_reading_never_covers_a_run_that_writes() {
    let room = Room::new(&[]).await;
    let slug = room.workflow("Isi judul", vec![read(), write("a")], None).await;
    let target = room.desk.board().targets[0].clone();
    room.allow(&target.id, target.version, true).await;
    room.say(&format!("/run {slug}"));
    room.told("Setujui rencana run").await;
    room.nothing_new().await;
    assert_eq!(room.effects(), 0);
}

// Membalas percakapan

const ANSWER: &str = "/task Raka coba balas pesan whatsapp untuk Tim Gudang";
const DRAFT: &str = "BALASAN: Stoknya 40 kg, saya kirim besok pagi 🙏\n\nCatatan: angkanya dari pesan Budi.";
const WORDS: &str = "Stoknya 40 kg, saya kirim besok pagi 🙏";
const SHOWN: &str = "Balasan untuk Tim Gudang di WhatsApp";

impl Room {
    /// Balasannya sudah ditulis, diperiksa, dan tampil di chat. Aplikasinya siap menerimanya.
    async fn with_a_draft(answers: &[&str]) -> Self {
        let room = Self::new(answers).await;
        room.show_whatsapp();
        room.let_read().await;
        room.say(ANSWER);
        room.told(SHOWN).await;
        room.ends_with(None);
        room
    }

    fn show_whatsapp(&self) {
        self.show_talks();
        self.desk.device.screen.screen().editor_name = "\u{200E}WhatsApp".into();
    }

    fn ends_with(&self, end: Option<Outcome>) {
        self.desk.device.screen.screen().end = end;
    }

    /// Balasan yang benar-benar dikirim ke aplikasinya.
    fn sent(&self) -> Vec<Action> {
        let mut effects = self.desk.device.screen.effects();
        effects.retain(|action| matches!(action, Action::ScreenReply { .. }));
        effects
    }

    /// Tombol di pesan balasan yang terakhir.
    fn draft_keys(&self) -> Vec<String> {
        self.telegram.keys(SHOWN).into_iter().map(|(label, _)| label).collect()
    }
}

fn to_the_team(value: &str) -> Action {
    Action::ScreenReply { window: None, name: "Tim Gudang".into(), value: value.into() }
}

/// Keluhan 27 Desember 2026: `/task Raka coba balas pesan …` dijawab tanpa membalas apa pun. Planner membaginya,
/// percakapannya dibaca, pelaksananya menulis, QA memeriksa, lalu satu tombol mengirim persis yang tampil. Juga selagi
/// COSMUS terkunci. T124.
#[tokio::test]
async fn a_reply_is_written_checked_shown_and_sent_by_one_press() {
    let room = Room::new(&[DRAFT]).await;
    room.show_whatsapp();
    room.let_read().await;
    room.app().lock();
    room.told("COSMUS di komputer terkunci.").await;
    room.say(ANSWER);
    let plan = room.told("Rencana:").await;
    assert!(plan.contains("menulis balasannya") && plan.contains("bila Anda menekan Kirim"), "{plan}");
    let shown = room.told(SHOWN).await;
    assert!(shown.contains(&format!(":\n\n{WORDS}\n\n—")) && !shown.contains("Catatan"), "{shown}");
    assert!(shown.contains("Sudah diperiksa Sari: layak."), "{shown}");
    assert_eq!(room.draft_keys(), ["Kirim", "Jangan kirim"]);
    room.nothing_new().await;
    assert_eq!((room.sent(), room.checks().len()), (vec![], 1), "belum ada yang dikirim sebelum ditekan");

    room.ends_with(None);
    room.press(SHOWN, "Kirim").await;
    room.told("Mengirim balasan ke Tim Gudang di WhatsApp").await;
    room.told("Balasan terkirim ke Tim Gudang di WhatsApp.").await;
    assert_eq!(room.sent(), [to_the_team(WORDS)]);
    assert_eq!(room.text("SELECT status FROM tasks"), "approved");
    assert!(!room.was_asked(), "{:#?}", room.telegram.texts(OWNER));
    let decided = "SELECT group_concat(DISTINCT decision || ' ' || channel) FROM approval_decisions";
    assert_eq!(room.text(decided), "approve telegram");
    let left =
        "SELECT count(*) || '' FROM automation_workflows WHERE title LIKE 'Balasan%' AND state = 'active'";
    assert_eq!(room.text(left), "0", "tidak ada workflow yang bisa mengirimnya lagi");

    room.press(SHOWN, "Kirim").await;
    room.told("Tombol ini tidak berlaku lagi").await;
    room.nothing_new().await;
    assert_eq!(room.sent().len(), 1, "satu tekanan mengirim satu kali");
}

/// Izin membaca tidak pernah berarti boleh mengirim. Balasannya menunggu satu izin di komputer, lalu datang lagi dengan
/// tombolnya.
#[tokio::test]
async fn a_reply_waits_for_its_own_permission() {
    let room = Room::new(&[DRAFT]).await;
    room.show_whatsapp();
    let id = room.app().register_app(&editor().id).await.unwrap();
    let reading = Allowance { actions: ActionKey::ON_REQUEST, reads_on_request: true };
    room.app().enable_target(&id, 1, reading, proof(Act::on(Purpose::GrantTarget, &id))).await.unwrap();
    room.say(ANSWER);
    let shown = room.told(SHOWN).await;
    assert!(shown.contains(WORDS) && shown.contains("belum diizinkan mengirim"), "{shown}");
    assert_eq!(room.draft_keys(), [""; 0]);
    let waits = |board: &cosmus_app_core::Board| {
        let unmet = &board.telegram.unmet;
        unmet.iter().any(|next| next.needed == Needed::Sending && next.target_id.as_ref() == Some(&id))
    };
    room.desk.until(waits).await;
    room.nothing_new().await;

    room.ends_with(None);
    room.allow(&id, 2, true).await;
    room.told_times(SHOWN, 2).await;
    room.desk.until(|board| !waits(board)).await;
    assert_eq!(room.draft_keys(), ["Kirim", "Jangan kirim"]);
    room.press(SHOWN, "Kirim").await;
    room.told("Balasan terkirim").await;
    assert_eq!(room.sent(), [to_the_team(WORDS)]);
}

/// Kalimat biasa mengubah balasannya. Tombol yang lama ikut mati bersama isinya yang lama.
#[tokio::test]
async fn an_answered_reply_is_written_again_and_the_old_button_dies() {
    let room = Room::with_a_draft(&[DRAFT, "BALASAN: Stoknya 40 kg."]).await;
    let old = room.telegram.keys(SHOWN);
    room.say("lebih singkat, tanpa janji kirim");
    room.told(":\n\nStoknya 40 kg.\n\n—").await;
    room.telegram.press(OWNER, &old[0].1);
    room.told("Tombol ini tidak berlaku lagi").await;
    room.nothing_new().await;
    assert_eq!(room.sent(), []);
    room.press(SHOWN, "Kirim").await;
    room.told("Balasan terkirim").await;
    assert_eq!(room.sent(), [to_the_team("Stoknya 40 kg.")]);
}

/// Keluhan 27 Desember 2026: percakapannya tidak ketemu, dicari tiga kali, lalu tugasnya berhenti tanpa kelanjutan.
/// Sekarang dicari satu kali dan ditanyakan satu kali, lalu jawabannya melanjutkan perintah yang sama.
#[tokio::test]
async fn a_chat_that_is_not_found_is_asked_about_once() {
    for (end, asked) in [
        (BridgeError::NotFound, "tidak ketemu di daftar percakapannya"),
        (BridgeError::Ambiguous, "lebih dari satu percakapan cocok"),
    ] {
        let room = Room::new(&[DRAFT]).await;
        room.show_whatsapp();
        room.let_read().await;
        room.ends_with(Some(Outcome::NotDone(end)));
        room.say("/task Raka balas pesan whatsapp untuk toko makmur.");
        let asked = room.told(asked).await;
        assert!(asked.contains("Balas pesan ini"), "{asked}");
        room.desk.device.verify_after(60_000).await;
        room.nothing_new().await;
        assert_eq!(room.effects(), 1, "tidak dicari berulang-ulang");
        let told = room.telegram.texts(OWNER).concat();
        assert!(!told.contains("berhenti."), "{told}");

        room.ends_with(Some(Outcome::Read(SEEN.into())));
        room.say("Tim Gudang");
        room.told(SHOWN).await;
        assert_eq!(room.effects(), 2);
    }
}

/// Yang pasti tidak terkirim disebut alasannya dan ditawarkan lagi. Tidak ada yang diulang tanpa tombol baru.
#[tokio::test]
async fn a_reply_that_did_not_go_out_says_why_and_is_offered_again() {
    let room = Room::with_a_draft(&[DRAFT]).await;
    room.ends_with(Some(Outcome::NotDone(BridgeError::Occupied)));
    room.press(SHOWN, "Kirim").await;
    let why = room.told("Balasan ke Tim Gudang tidak terkirim.").await;
    assert!(why.contains("sudah berisi tulisan lain"), "{why}");
    room.told_times(SHOWN, 2).await;
    room.nothing_new().await;
    assert_eq!(room.sent().len(), 1, "tidak dicoba lagi sendiri");
    room.ends_with(None);
    room.press(SHOWN, "Kirim").await;
    room.told("Balasan terkirim").await;
    room.task("coba balas pesan", TaskStatus::Approved).await;
}

/// Yang mungkin sudah terkirim tidak pernah dikirim lagi. Orangnya yang memastikan, dan jawabannya menutup run-nya.
#[tokio::test]
async fn an_unsure_reply_is_never_sent_again_by_itself() {
    for (word, status) in [("/accept", FlowStatus::Succeeded), ("/revise", FlowStatus::Failed)] {
        let room = Room::with_a_draft(&[DRAFT, DRAFT]).await;
        room.ends_with(Some(Outcome::Uncertain));
        room.press(SHOWN, "Kirim").await;
        room.told("mungkin sudah terkirim").await;
        room.nothing_new().await;
        assert_eq!(room.telegram.texts(OWNER).iter().filter(|text| text.contains(SHOWN)).count(), 1);
        let task = room.task("coba balas pesan", TaskStatus::Review).await;
        let code = reference(&task.id);
        // Hasilnya boleh dilihat lagi, tetapi tanpa tombol yang mengirimnya.
        room.say(&format!("/result {code}"));
        room.told_times(WORDS, 2).await;
        let labels: Vec<_> = room.telegram.keys(WORDS).into_iter().map(|(label, _)| label).collect();
        assert!(!labels.is_empty() && !labels.contains(&"Kirim".to_owned()), "{labels:?}");
        room.say(&if word == "/accept" {
            format!("{word} {code}")
        } else {
            format!("{word} {code} tulis lagi")
        });
        room.desk
            .until(|board| board.flows.iter().all(|flow| flow.status != FlowStatus::NeedsConfirmation))
            .await;
        let last = "SELECT status FROM workflow_runs ORDER BY created_at_ms DESC, id DESC LIMIT 1";
        assert_eq!(room.text(last), status.as_str());
        assert_eq!(room.sent().len(), 1);
    }
}

/// Komputer yang terkunci dan orang yang menghentikan otomasi selalu menang. Tombolnya tidak terpakai karenanya.
#[tokio::test]
async fn a_reply_never_goes_out_behind_a_locked_computer_or_a_stop() {
    let room = Room::with_a_draft(&[DRAFT]).await;
    room.desk.device.screen.screen().session = OsSession::Locked;
    room.press(SHOWN, "Kirim").await;
    room.told("Komputernya terkunci atau sedang tidur").await;
    room.desk.device.screen.screen().session = OsSession::Interactive;
    room.app().stop_automation().unwrap();
    room.told("Otomasi dihentikan.").await;
    room.press(SHOWN, "Kirim").await;
    room.nothing_told_of("Mengirim balasan").await;
    assert_eq!((room.sent(), room.count("chat_replies")), (vec![], "0".into()));
    room.app().release_automation(proof(Purpose::ReleaseStop)).unwrap();
    room.press(SHOWN, "Kirim").await;
    room.told("Balasan terkirim").await;
    assert_eq!(room.sent(), [to_the_team(WORDS)]);
}

#[tokio::test]
async fn a_reply_that_is_not_wanted_stays_unsent_until_it_is_asked_for_again() {
    let room = Room::with_a_draft(&[DRAFT]).await;
    let keys = room.telegram.keys(SHOWN);
    room.press(SHOWN, "Jangan kirim").await;
    room.told("tidak dikirim. Balas pesan ini").await;
    room.telegram.press(OWNER, &keys[0].1);
    room.told("Tombol ini tidak berlaku lagi").await;
    room.nothing_new().await;
    let task = room.task("coba balas pesan", TaskStatus::Review).await;
    room.say(&format!("/result {}", reference(&task.id)));
    room.told_times(SHOWN, 2).await;
    assert_eq!((room.sent(), room.draft_keys().len()), (vec![], 2));
}

/// Izin yang dicabut sesudah tombolnya ditekan tetap menghentikannya.
#[tokio::test]
async fn a_reply_stops_when_its_permission_changes_on_the_way() {
    let room = Room::with_a_draft(&[DRAFT]).await;
    room.desk.device.screen.screen().hangs = true;
    room.press(SHOWN, "Kirim").await;
    room.told("Mengirim balasan ke Tim Gudang").await;
    let target = room.desk.board().targets[0].clone();
    room.app().disable_target(&target.id, target.version).unwrap();
    room.told("mungkin sudah terkirim").await;
    assert!(room.desk.device.screen.screen().has_let_go);
    room.nothing_new().await;
}

impl Room {
    /// Tugas dari desktop yang dikerjakan Mira tanpa aplikasinya pernah dibaca. Hasilnya tugas dan kodenya.
    async fn written_blind(&self, answer: &str) -> (String, String) {
        let app = self.app();
        let project = self.desk.board().projects[0].id.clone();
        let agent = app.opened().unwrap().unwrap().office.agents[1].id.clone();
        let draft = TaskDraft {
            title: "Laporkan chat di Editor kerja",
            instructions: "Rangkum semua grup.",
            agent_id: Some(&agent),
            template: Template::General,
            waits_for: &[],
            terms: Terms::default(),
        };
        let id = app.create_task(&project, &draft, &new_id()).unwrap();
        app.start_task(&id, 1, None, &[], &new_id()).unwrap();
        self.told(answer).await;
        let code = reference(&id).to_owned();
        (id, code)
    }

    fn count(&self, table: &str) -> String {
        self.text(&format!("SELECT count(*) || '' FROM {table}"))
    }
}

/// Keluhan 27 Desember 2026: hasil tanpa bahan disetujui, lalu tidak ada tindak lanjutnya. T118 dan T119.
#[tokio::test]
async fn a_result_without_material_is_read_then_written_again() {
    let room = Room::new(&["Laporannya belum ada.", "Stok kopi tinggal 40 kg."]).await;
    room.target().await;
    let (task, code) = room.written_blind("Laporannya belum ada.").await;
    let told = room.told("Bahan belum ada").await;
    assert!(told.contains("Editor kerja belum dibaca"), "{told}");
    let read = "Baca aplikasinya dan lanjutkan";

    // Terkunci, atau otomasinya masih berhenti: tidak ada yang dilihat. Satu tekanan tombol cukup.
    let looks = || room.desk.device.screen.screen().looks;
    let before = looks();
    room.app().lock();
    room.press("Bahan belum ada", read).await;
    room.told("karena COSMUS di komputer terkunci").await;
    room.desk.device.unlock();
    room.desk.device.verify_after(3_000).await;
    room.told("karena otomasi sedang dihentikan").await;
    assert_eq!(looks(), before);
    room.app().release_automation(proof(Purpose::ReleaseStop)).unwrap();

    // Aplikasinya belum menampilkan daftar percakapan. Orangnya tahu apa yang kurang, dan tidak mengulang apa pun.
    let unread = room.told("daftar percakapannya tidak terbaca").await;
    assert!(unread.contains(&code) && unread.contains("tidak perlu dikirim ulang"), "{unread}");
    assert_eq!((room.count("workflow_runs"), room.prompts().len()), ("0".into(), 1));

    room.desk.device.screen.screen().talks = vec!["Tim Gudang".into()];
    room.desk.device.screen.screen().end = Some(Outcome::Read("## Tim Gudang\nBudi: kopi 40 kg".into()));
    room.desk.device.verify_after(20_000).await;
    let plan = room.told("Setujui rencana run").await;
    assert!(
        plan.contains(&format!("Baca Editor kerja untuk tugas {code}")) && plan.contains("Mira"),
        "{plan}"
    );
    // Diminta lagi: pertanyaan yang sama, bukan pembacaan kedua.
    room.say(&format!("/work {code}"));
    room.told_times("Setujui rencana run", 2).await;
    assert_eq!((room.count("workflow_runs"), room.effects(), room.prompts().len()), ("1".into(), 0, 1));

    room.press("Setujui rencana run", "Setujui").await;
    room.press("Setujui langkah 1", "Setujui").await;
    let held = room.told("Bahannya berasal dari aplikasi lain").await;
    assert!(held.contains(&code), "tugas yang sama: {held}");
    let prompt = &room.prompts()[1];
    assert!(prompt.contains("Budi: kopi 40 kg") && prompt.contains("Laporannya belum ada."), "{prompt}");
    assert!(!room.telegram.texts(OWNER).concat().contains("40 kg"));
    assert_eq!((room.count("tasks"), room.count("flow_reports")), ("1".into(), "1".into()));
    room.press("Bahannya berasal dari aplikasi lain", "Kirim isi").await;
    let shown = room.told("Stok kopi tinggal 40 kg.").await;
    assert!(!shown.contains("Bahan belum ada"), "{shown}");
    assert_eq!(room.desk.status(&task), TaskStatus::Review);
}

#[tokio::test]
async fn approving_a_plan_without_material_asks_to_read_for_the_next_task() {
    let room = Room::new(&["Rencananya: baca dulu.", "Semua grup sudah dirangkum."]).await;
    room.target().await;
    let (task, _) = room.written_blind("Rencananya: baca dulu.").await;
    room.desk.device.screen.screen().talks = vec!["Tim Gudang".into()];
    room.desk.device.screen.screen().end = Some(Outcome::Read("## Tim Gudang\nBudi: kopi 40 kg".into()));
    room.press("Bahan belum ada", "Setujui dan kerjakan").await;
    room.told("Setujui rencana run").await;
    assert_eq!(room.desk.status(&task), TaskStatus::Approved);
    room.nothing_new().await;
    assert_eq!((room.effects(), room.prompts().len()), (0, 1), "menunggu persetujuannya");
    room.press("Setujui rencana run", "Setujui").await;
    room.press("Setujui langkah 1", "Setujui").await;
    room.told("Bahannya berasal dari aplikasi lain").await;
    let prompt = &room.prompts()[1];
    assert!(prompt.contains("Budi: kopi 40 kg") && prompt.contains("Rencananya: baca dulu."), "{prompt}");
    assert_eq!(room.count("tasks"), "2");
}

/// Keluhan 27 Desember 2026: "setiap tugas tidak pernah berakhir dengan hasil yang nyata". Rencana dibagikan ke rekan,
/// dan tugas rekannya tidak menyebut aplikasinya lagi. Ujungnya tetap laporan dari isi percakapan, bukan permintaan file
/// ekspor.
#[tokio::test]
async fn a_plan_handed_to_a_colleague_still_ends_with_the_real_report() {
    let plan = "Rencananya dua bagian.\nTUGASKAN @Nara: Ringkasan per grup & laporan gabungan";
    let room = Room::new(&[plan, "Gudang: kopi tinggal 40 kg. Toko: kasir rusak."]).await;
    room.target().await;
    room.desk.device.screen.screen().talks = vec!["Tim Gudang".into(), "Tim Toko".into()];
    let seen = "## Tim Gudang\nBudi: kopi 40 kg\n## Tim Toko\nAni: kasir rusak";
    room.desk.device.screen.screen().end = Some(Outcome::Read(seen.into()));
    // Hasil lama yang sudah disetujui dan ditugaskan sebelum aplikasinya pernah dibaca.
    let (first, _) = room.written_blind("Rencananya dua bagian.").await;
    let run = room.text("SELECT id FROM task_runs");
    let expected_version = room.desk.version(&first);
    let review = NewReview { run_id: &run, expected_version, decision: Decision::Approved, note: "" };
    let made = room.app().accept_and_delegate(&review).unwrap();
    let task = made.reads_first.expect("tugasnya tahu bahwa aplikasinya belum dibaca");
    assert_eq!((made.count, room.desk.status(&first)), (1, TaskStatus::Approved));
    let given = room.told("Menerima “Ringkasan per grup").await;
    assert!(given.starts_with("Raka · Planner") && given.contains("dari Mira"), "{given}");
    assert!(given.contains("Nara meneruskannya"), "{given}");
    room.nothing_new().await;
    assert_eq!(room.prompts().len(), 1, "Nara tidak mulai tanpa bahan");

    room.say(&format!("/work {}", reference(&task)));
    let asked = room.told("Setujui rencana run").await;
    assert!(asked.contains("Tim Gudang") && asked.contains("Nara"), "{asked}");
    room.press("Setujui rencana run", "Setujui").await;
    room.press("Setujui langkah 1", "Setujui").await;
    let held = room.told("Bahannya berasal dari aplikasi lain").await;
    assert!(held.starts_with("Nara · ") && held.contains(reference(&task)), "{held}");
    room.press("Bahannya berasal dari aplikasi lain", "Kirim isi").await;
    let report = room.told("kopi tinggal 40 kg").await;
    assert!(report.contains("kasir rusak") && !report.contains("Bahan belum ada"), "{report}");
    let heard = &room.prompts()[1];
    assert!(heard.contains("Budi: kopi 40 kg") && heard.contains("Ani: kasir rusak"), "{heard}");
}

/// Yang tidak bisa diselesaikan meminta bantuan. Jawabannya langsung mengerjakan tugas yang sama.
#[tokio::test]
async fn an_agent_that_is_stuck_is_helped_from_the_chat() {
    let room = Room::new(&["BELUM BISA: harga kopinya belum disebutkan.", "Kopi 18.000 per cangkir."]).await;
    room.say("@Raka tulis daftar harga");
    let stuck = room.told("harga kopinya belum disebutkan").await;
    assert!(stuck.contains("Belum bisa mengerjakan") && !stuck.contains("diperiksa"), "{stuck}");
    assert!(room.checks().is_empty(), "belum ada hasil yang bisa diperiksa");
    assert!(room.telegram.keys("harga kopinya belum disebutkan").is_empty(), "tidak ada yang disetujui");
    let task = room.task("tulis daftar harga", TaskStatus::Review).await;
    room.say(&format!("/revise {} harganya 18.000", reference(&task.id)));
    let done = room.told("Kopi 18.000 per cangkir.").await;
    assert!(done.contains("Hasil “tulis daftar harga”"), "{done}");
    let asked = room.writer.heard.lock().unwrap()[0].system.clone();
    assert!(asked.contains("BELUM BISA:") && asked.contains("hasil akhir"), "{asked}");
}

/// Keadaan komputernya terlihat dari chat, satu kali untuk tiap perubahan.
#[tokio::test]
async fn the_chat_hears_when_the_computer_locks_stops_and_runs_again() {
    let room = Room::new(&[]).await;
    room.told("Otomasi diizinkan berjalan lagi.").await;
    room.app().lock();
    room.told("COSMUS di komputer terkunci.").await;
    room.nothing_new().await;
    room.desk.device.unlock();
    room.nothing_new().await;
    room.app().release_automation(proof(Purpose::ReleaseStop)).unwrap();
    room.told_times("Otomasi diizinkan berjalan lagi.", 2).await;
    room.app().stop_automation().unwrap();
    room.told("Otomasi dihentikan.").await;
    room.nothing_new().await;
}

/// Rencana yang tidak membutuhkan aplikasi langsung dikerjakan di perangkat ini.
#[tokio::test]
async fn an_approved_plan_is_carried_out_without_another_word() {
    let room = Room::new(&["Rencananya: tulis tiga naskah.", "Ini ketiga naskahnya."]).await;
    room.say("@Nara susun promosi kopi");
    room.press("Rencananya: tulis tiga naskah.", "Setujui dan kerjakan").await;
    let given = room.told("Menerima “Kerjakan: susun promosi kopi”").await;
    assert!(given.starts_with("Raka · Planner") && !given.contains("dari Nara"), "{given}");
    room.told("Ini ketiga naskahnya.").await;
    let prompt = &room.prompts()[1];
    assert!(
        prompt.contains("Rencananya: tulis tiga naskah.") && prompt.contains("bukan rencana baru"),
        "{prompt}"
    );
}

/// Catatan revisi tidak memutar agennya tanpa bahan sekali lagi.
#[tokio::test]
async fn a_revision_without_material_reads_the_app_first() {
    let room = Room::new(&["Laporannya belum ada."]).await;
    room.target().await;
    let (task, code) = room.written_blind("Laporannya belum ada.").await;
    room.desk.device.screen.screen().talks = vec!["Tim Gudang".into()];
    room.say(&format!("/revise {code} urutkan per grup"));
    room.told("Setujui rencana run").await;
    assert_eq!((room.desk.status(&task), room.prompts().len()), (TaskStatus::RevisionRequested, 1));
    assert_eq!(room.text("SELECT note FROM task_reviews"), "urutkan per grup");
}

/// Aplikasi yang hanya menjadi tujuan tidak dibaca, dan tugasnya dikerjakan seperti biasa.
#[tokio::test]
async fn a_task_that_only_mentions_where_to_send_is_just_done() {
    let room = Room::new(&["Ringkasannya."]).await;
    room.target().await;
    room.say("/task Mira ringkas angka ini untuk Editor kerja: 5, 6, 7");
    room.told("Ringkasannya.").await;
    assert_eq!(room.desk.device.screen.screen().looks, 0);
}

// Cloud

struct Cloud {
    room: Room,
    fake: Fake,
}

impl Cloud {
    async fn new() -> Self {
        let answer = Script::stream(&[include_str!("../../ai_gateway/tests/fixture/openai.sse")]);
        let fake = Fake::answering([answer]);
        let room = Room::with(false, Some(fake.base()), &[]).await;
        let app = room.app();
        let key = "kunci-uji-rahasia-123".into();
        let new = NewModel::new(Provider::OpenAi, None, None, "model-uji", &key, alat::PRICE).unwrap();
        app.connect_model(&new, proof(new.act())).unwrap();
        app.allow_cloud(proof(whole_workspace())).unwrap();
        room.put_in_charge().await;
        Self { room, fake }
    }
}

#[tokio::test]
async fn a_cloud_run_starts_only_from_its_button() {
    let Cloud { room, fake } = Cloud::new().await;
    room.say("/task Mira rangkum penjualan");
    let asked = room.told("Minta izin mengirim").await;
    assert!(asked.contains("model-uji") && asked.contains("Tujuan: "), "{asked}");
    assert!(asked.contains("Biaya paling banyak US$0,0"), "{asked}");
    room.nothing_new().await;
    assert_eq!(fake.connections(), 0, "menunggu tombolnya");

    room.press("Minta izin mengirim", "Jangan kirim").await;
    room.told("Tidak mengirim").await;
    let task = room.task("rangkum penjualan", TaskStatus::Ready).await;
    room.nothing_new().await;
    assert_eq!(fake.connections(), 0);

    let again = format!("/work {}", reference(&task.id));
    room.say(&again);
    room.told_times("Minta izin mengirim", 2).await;
    // Isi yang berubah sesudah ditanyakan tidak ikut terkirim.
    room.desk
        .storage()
        .connection()
        .execute_batch("UPDATE agent_roles SET work_instructions = 'Lain.'")
        .unwrap();
    room.press("Minta izin mengirim", "Kirim ke cloud").await;
    room.told("Isinya berubah sejak ditanyakan").await;
    assert_eq!(fake.connections(), 0);

    room.say(&again);
    room.told_times("Minta izin mengirim", 3).await;
    room.press("Minta izin mengirim", "Kirim ke cloud").await;
    // Pemeriksaannya pengiriman lain, jadi ditanyakan sendiri dan tidak ikut persetujuan yang pertama.
    let check = room.told("ke model cloud untuk diperiksa").await;
    assert!(check.starts_with("Sari · QA") && check.contains("1 hasil tugas sebelumnya"), "{check}");
    room.nothing_new().await;
    assert_eq!(fake.seen().len(), 1);
    room.press("ke model cloud untuk diperiksa", "Kirim ke cloud").await;
    room.told("Setujui menutup tugas ini").await;
    assert_eq!(fake.seen().len(), 2);
    let approved = "SELECT count(*) || '' FROM egress_approvals WHERE proof_id IS NULL";
    assert_eq!(room.text(approved), "2");
}

/// D2: batas biaya juga berlaku di chat, sebelum ditanyakan dan saat tombolnya ditekan.
#[tokio::test]
async fn a_cost_limit_is_told_in_the_chat() {
    let Cloud { room, fake } = Cloud::new().await;
    let limit = |daily| {
        let limits = CostLimits { daily, monthly: None };
        room.app().set_cost_limits(limits, proof(cost_limits_act(limits))).unwrap();
    };
    room.say("/task Mira rangkum penjualan");
    room.told("Minta izin mengirim").await;
    limit(Some(1));
    room.press("Minta izin mengirim", "Kirim ke cloud").await;
    room.told("Batas biaya model cloud tidak cukup").await;
    let task = room.task("rangkum penjualan", TaskStatus::Ready).await;
    room.say(&format!("/work {}", reference(&task.id)));
    room.told_times("Batas biaya model cloud tidak cukup", 2).await;
    room.nothing_new().await;
    assert_eq!(fake.connections(), 0);
}

/// Hasil kerjanya tidak pernah tertahan karena pemeriksaannya tidak jadi dikirim. Orangnya tahu itu belum diperiksa.
#[tokio::test]
async fn work_reaches_the_person_when_its_check_is_not_sent() {
    for is_declined in [true, false] {
        let Cloud { room, fake } = Cloud::new().await;
        room.say("/task Mira rangkum penjualan");
        room.press("Minta izin mengirim", "Kirim ke cloud").await;
        room.told("untuk diperiksa").await;
        if is_declined {
            room.press("untuk diperiksa", "Jangan kirim").await;
        } else {
            room.desk.device.verify_after(4 * 60_000).await;
            room.nothing_new().await;
            room.desk.device.verify_after(2 * 60_000).await;
        }
        let told = room.told("Setujui menutup tugas ini").await;
        assert!(told.starts_with("Mira · ") && told.contains("Belum diperiksa QA"), "{told}");
        room.nothing_new().await;
        assert_eq!(fake.seen().len(), 1);
        room.press("Setujui menutup tugas ini", "Setujui").await;
        room.told("sudah disetujui").await;
    }
}

#[tokio::test]
async fn the_cloud_is_answered_behind_the_lock_but_never_while_the_computer_is_locked() {
    let Cloud { room, fake } = Cloud::new().await;
    let screen = |session| room.desk.device.screen.screen().session = session;
    room.app().lock();
    screen(OsSession::Locked);
    room.say("/task Mira rangkum penjualan");
    room.told("komputernya terkunci atau sedang tidur").await;
    room.nothing_new().await;
    screen(OsSession::Interactive);
    room.told("Minta izin mengirim").await;

    // Komputernya terkunci lagi sebelum dijawab. Tombolnya tidak terpakai.
    screen(OsSession::Locked);
    let before = room.telegram.texts(OWNER).len();
    room.press("Minta izin mengirim", "Kirim ke cloud").await;
    room.told_times("", before + 1).await;
    assert!(room.telegram.texts(OWNER)[before].contains("komputernya terkunci"));
    room.nothing_new().await;
    assert_eq!(fake.connections(), 0);

    screen(OsSession::Interactive);
    room.press("Minta izin mengirim", "Kirim ke cloud").await;
    room.told("untuk diperiksa").await;
    assert_eq!(fake.seen().len(), 1, "COSMUS sendiri tetap terkunci");
    assert!(room.app().status().unwrap().lock.is_some());
}

#[tokio::test]
async fn without_any_model_the_person_hears_what_to_do() {
    let room = Room::with(false, None, &[]).await;
    room.put_in_charge().await;
    room.say("/task Mira rangkum penjualan");
    let told = room.told("belum ada model AI").await;
    assert!(told.contains("/work"), "{told}");
    room.nothing_new().await;
}
