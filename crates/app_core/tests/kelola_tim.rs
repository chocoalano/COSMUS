//! Mengelola tim agen dari chat Telegram: memberi tugas, menerima dan merevisi hasil, menyetujui, mengirim ke cloud,
//! dan agen yang menugaskan agen lain. AC-07, AC-18, AC-20, AC-23, AC-32. T112 sampai T116, T118, dan T119.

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
    AppService, Confirmation, Flow, NewModel, NewReview, Planned, Repeat, Task, TaskDraft, Terms, Timing,
    automation::{ActionKey, FlowStatus},
    managing_team, new_id, whole_workspace,
};
use cosmus_approval::{Action, ControlKind, Way};
use cosmus_domain::work::{Decision, Provider, TaskStatus, Template};
use cosmus_platform_bridge::{Outcome, Permission};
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
    heard: Mutex<Vec<Request>>,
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
        let answer = self.answers.lock().unwrap().pop_front();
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

    fn prompts(&self) -> Vec<String> {
        self.writer.heard.lock().unwrap().iter().map(|request| request.prompt.clone()).collect()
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
    assert!(given.starts_with("Mira · "), "{given}");
    let task = room.task("rangkum penjualan minggu ini", TaskStatus::Review).await;
    room.told("Setujui menutup tugas ini").await;
    let whole = room.telegram.texts(OWNER).concat();
    assert_eq!(whole.matches("Rangkuman pertama.").count(), 300, "hasilnya sampai seluruhnya");
    assert!(room.prompts()[0].contains("Pakai bahasa yang singkat."));

    let code = reference(&task.id);
    room.ask("/revise", "Tulis /revise lalu kode tugas").await;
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
    let room = Room::new(&[plan, "Naskahnya selesai.", "Harganya benar."]).await;
    room.say("@Raka susun promosi kopi");
    room.press("2 tugas untuk agen lain", "Setujui dan tugaskan").await;
    let given = room.told("Menerima “tulis naskah promosi”").await;
    assert!(given.starts_with("Nara · ") && given.contains("dari Raka"), "{given}");
    assert!(room.told("Naskahnya selesai.").await.starts_with("Nara · "));
    assert!(room.told("Harganya benar.").await.starts_with("Sari · "));
    assert!(room.prompts()[1].contains("Rencananya siap."), "hasil yang disetujui menjadi bahannya");
    assert_eq!(room.text("SELECT count(*) || '' FROM delegations"), "2");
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
    for part in ["Tim Gudang", "Tim Toko", "Mira", "rangkum semua chat grup"] {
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

/// Agen tidak pernah bekerja tanpa bahannya. Orangnya langsung tahu apa yang kurang.
#[tokio::test]
async fn an_app_that_cannot_be_read_is_explained_and_nothing_runs() {
    let room = Room::new(&[]).await;
    let (order, not_ready) = ("/task Mira rangkum chat di Editor kerja", "belum bisa dibaca");
    // Sedang terbuka, tetapi belum didaftarkan. WhatsApp dikenali walaupun tertutup.
    room.ask(order, not_ready).await;
    let again = async |order: &str, text: &str| {
        let before = room.telegram.texts(OWNER).iter().filter(|sent| sent.contains(text)).count();
        room.say(order);
        room.told_times(text, before + 1).await;
    };
    again("/task Mira laporkan isi grup WA", not_ready).await;

    let id = room.target().await;
    again(order, "Daftar percakapannya tidak terbaca").await;
    room.desk.device.screen.screen().talks = vec!["Tim Toko".into()];
    room.desk.device.screen.screen().screen_permission = Permission::Missing;
    again(order, "belum mendapat izin Perekaman Layar").await;
    room.desk.device.screen.screen().screen_permission = Permission::Granted;
    room.desk.device.screen.screen().input_permission = Permission::Missing;
    again(order, "belum mendapat izin Aksesibilitas").await;
    room.desk.device.screen.screen().input_permission = Permission::Granted;
    room.desk.device.screen.screen().copies = 0;
    again(order, "tidak terbuka atau jendelanya tidak terlihat").await;
    room.desk.device.screen.screen().copies = 1;
    room.app().disable_target(&id, 2).unwrap();
    again(order, "karena belum diizinkan").await;

    room.app().lock();
    let looks = room.desk.device.screen.screen().looks;
    again(order, "COSMUS sedang terkunci").await;
    assert_eq!(room.desk.device.screen.screen().looks, looks, "yang terkunci tidak pernah melihat layar");
    assert_eq!((room.effects(), room.prompts().len()), (0, 0));
    assert_eq!(room.text("SELECT count(*) || '' FROM tasks"), "0");
    assert_eq!(room.text("SELECT count(*) || '' FROM workflow_runs"), "0");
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

    // Terkunci, atau otomasinya masih berhenti: tidak ada yang dilihat, dan tombolnya belum terpakai.
    let looks = || room.desk.device.screen.screen().looks;
    let before = looks();
    room.app().lock();
    room.press("Bahan belum ada", read).await;
    room.told("COSMUS sedang terkunci").await;
    room.desk.device.unlock();
    room.press("Bahan belum ada", read).await;
    room.told("Otomasi sedang dihentikan").await;
    assert_eq!((looks(), room.count("task_reviews")), (before, "0".into()));
    room.app().release_automation(proof(Purpose::ReleaseStop)).unwrap();

    // Aplikasinya belum menampilkan daftar percakapan. Orangnya tahu apa yang kurang dan cara melanjutkan.
    room.press("Bahan belum ada", read).await;
    let unread = room.told("Daftar percakapannya tidak terbaca").await;
    assert!(unread.contains("belum ada.") && unread.contains(&format!("/work {code}")), "{unread}");
    assert_eq!((room.count("workflow_runs"), room.prompts().len()), ("0".into(), 1));

    room.desk.device.screen.screen().talks = vec!["Tim Gudang".into()];
    room.desk.device.screen.screen().end = Some(Outcome::Read("## Tim Gudang\nBudi: kopi 40 kg".into()));
    room.say(&format!("/work {code}"));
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
    assert!(given.starts_with("Nara · ") && given.contains("dari Mira"), "{given}");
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
    assert!(stuck.starts_with("Raka · ") && stuck.contains("Belum bisa mengerjakan"), "{stuck}");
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
    assert!(given.starts_with("Nara · ") && !given.contains("dari Nara"), "{given}");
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
        let new = NewModel::new(Provider::OpenAi, None, None, "model-uji", &key).unwrap();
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
    room.told("Setujui menutup tugas ini").await;
    assert_eq!(fake.seen().len(), 1);
    let approved = "SELECT count(*) || '' FROM egress_approvals WHERE proof_id IS NULL";
    assert_eq!(room.text(approved), "1");
}

#[tokio::test]
async fn a_locked_app_asks_for_the_cloud_once_it_is_open() {
    let Cloud { room, fake } = Cloud::new().await;
    room.app().lock();
    room.say("/task Mira rangkum penjualan");
    room.told("sedang terkunci").await;
    room.nothing_new().await;
    room.desk.device.unlock();
    room.told("Minta izin mengirim").await;
    room.app().lock();
    room.told_times("COSMUS di komputer terkunci.", 2).await;
    let before = room.telegram.texts(OWNER).len();
    room.press("Minta izin mengirim", "Kirim ke cloud").await;
    room.told_times("", before + 1).await;
    assert!(room.telegram.texts(OWNER)[before].contains("sedang terkunci"));
    room.nothing_new().await;
    assert_eq!(fake.connections(), 0);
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
