//! Chat yang mengelola tim: izinnya, kabarnya, hasil dari aplikasi lain, persetujuan, pengiriman ke cloud, dan tugas
//! dari agen lain. AC-07, AC-18, AC-20, AC-23. T112 sampai T116, T118, T119, dan T121.

mod common;

use common::{DAY, Studio, T0};
use cosmus_approval::{
    Action, App, ApprovedStep, Around, Control, ControlKind, Denied, Digest, Frame, Live, Lock, Plan,
    SeenApp, SeenElement, Session, Signer, Spot, Step, StepScope, Stop, Target, Until, Vigil, Way, authorize,
};
use cosmus_domain::{
    automation::{ActionKey, Channel, FlowStatus, Platform, Risk},
    cost::Price,
    new_id,
    work::{Decision, Provider, Role, TaskStatus, Template},
};
use cosmus_storage_sqlite::{
    Actor, AgentDraft, Allowance, Button, Does, EgressRefusal, Finish, HandOver, How, Limits, NewConnection,
    NewDocument, NewProof, NewReview, NewRole, RunRequest, SendEnd, Source, StepEnd, StoreError, TaskDraft,
    VigilEnd, Wanted, Workspace,
};
use cosmus_telegram_bridge::{
    Bot, Report, Sender, Team, reference,
    team::{Act, CloudQuestion, FlowEvent, TaskEvent},
};

const MINUTE: i64 = 60_000;
const HERE: NewProof<'static> = NewProof { method: "os_local_auth", age_ms: 0 };
const EPOCH: i64 = 3;
const CHAT: i64 = 5_550_001;
const SECRET: &str = "Budi: harga barunya 45 ribu";

/// Pesan yang sudah sampai di chat, dengan isi acak tiap tombolnya.
#[derive(Debug)]
struct Letter {
    text: String,
    report: Report,
    keys: Vec<(Does, String)>,
}

impl Letter {
    fn key(&self, does: Does) -> &str {
        &self.keys.iter().find(|(known, _)| *known == does).unwrap().1
    }
}

struct Room {
    studio: Studio,
    target: Target,
    version: String,
}

fn control(kind: ControlKind, label: &str) -> Control {
    Control { kind, identifier: None, label: Some(label.into()), window: None, origin: None }
}

fn read() -> Action {
    Action::Read { control: control(ControlKind::TextArea, "Isi") }
}

fn write(value: &str) -> Action {
    Action::SetText { control: control(ControlKind::TextField, "Pesan"), value: value.into() }
}

impl Room {
    /// Chat sudah dipasangkan, tetapi belum mengelola apa pun.
    fn paired() -> Self {
        let studio = Studio::new();
        let ws = &studio.ws;
        let role =
            |key, name| NewRole { key, name, description: "Peran uji", instructions: "Kerjakan tugasnya." };
        ws.ensure_roles(
            &[role("planner", "Perencana"), role("coder", "Penulis"), role("qa", "Pemeriksa")],
            T0,
        )
        .unwrap();
        let app = App {
            platform: Platform::MacOs,
            id: "com.contoh.obrolan".into(),
            signer: Signer::Team("ABCDE12345".into()),
        };
        let target = ws.add_target(&studio.at(0), &app, "Obrolan").unwrap();
        ws.enable_target(&studio.at(0), &target, 1, ActionKey::PLANNABLE, &HERE).unwrap();
        let id = ws.create_workflow(&studio.at(0), &studio.project, "Kabar toko", &new_id()).unwrap();
        let version = ws.save_workflow_version(&studio.at(0), &id, 1, r#"{"schema":1}"#).unwrap();
        ws.activate_workflow(&studio.at(0), &id, 2, &version).unwrap();
        let bot = Bot { id: 1, name: "contoh_bot".into() };
        ws.connect_bot(&studio.at(0), &new_id(), &bot, "telegram/1").unwrap();
        let person = Sender { user_id: CHAT, name: "Ani".into(), username: None };
        let link = ws.bot().unwrap().unwrap().id;
        ws.pair_chat(&studio.at(0), &link, &person, &HERE).unwrap();
        let target = Target { id: target, name: "Obrolan".into(), app, grant_version: 2 };
        let room = Self { studio, target, version };
        room.sent(0);
        room
    }

    fn in_charge() -> Self {
        let room = Self::paired();
        room.ws().allow_team(&room.at(1), &room.chat(), &HERE).unwrap();
        room.sent(1);
        room
    }

    fn ws(&self) -> &Workspace {
        &self.studio.ws
    }

    fn at(&self, after: i64) -> Actor<'_> {
        self.studio.at(after)
    }

    fn chat(&self) -> String {
        self.ws().bot().unwrap().unwrap().chat.unwrap().id
    }

    /// Mengirim semua yang antre, seolah Telegram menerima semuanya.
    fn sent(&self, after: i64) -> Vec<Letter> {
        let mut sent = Vec::new();
        while let Some(message) = self.ws().next_message(T0 + after).unwrap() {
            let keys: Vec<_> = message.keys.iter().map(|does| (*does, new_id())).collect();
            let buttons: Vec<_> = keys.iter().map(|(does, data)| Button { data, does: *does }).collect();
            self.ws().dispatch_message(&message, &buttons, T0 + after).unwrap();
            self.ws().settle_message(&message.id, SendEnd::Sent { message_id: 9 }, T0 + after).unwrap();
            sent.push(Letter { text: message.text, report: message.report, keys });
        }
        sent
    }

    /// Kabar terbaru, sesudah semuanya dikirim.
    fn news(&self, after: i64) -> Vec<Letter> {
        self.ws().tell_team(T0 + after).unwrap();
        self.sent(after)
    }

    fn plan(&self, actions: Vec<Action>) -> Plan {
        let step = |action| Step { target: self.target.clone(), action, wait_s: None, taken: None };
        Plan {
            version_id: self.version.clone(),
            definition_digest: Digest::of_text(r#"{"schema":1}"#).to_string(),
            steps: actions.into_iter().map(step).collect(),
            part: None,
        }
    }

    fn request(&self, actions: Vec<Action>, after: i64) -> String {
        self.ws().request_flow(&self.at(after), &self.plan(actions), EPOCH, &new_id()).unwrap()
    }

    /// Tugas yang selesai dengan hasil ini, dan layak menurut pemeriksanya bila tugasnya dibagi planner.
    fn finished(&self, task: &str, result: &str, after: i64) -> String {
        let run = self.answered(task, result, after);
        self.checked(task, after);
        run
    }

    fn checked(&self, task: &str, after: i64) {
        if self.status(task) == TaskStatus::Ready {
            self.answered(task, "LAYAK", after);
        }
    }

    fn answered(&self, task: &str, result: &str, after: i64) -> String {
        let run = self.studio.start(task, after);
        assert_eq!(self.ws().claim_run(T0 + after).unwrap().unwrap().run_id, run);
        self.ws().finish_run(&run, Finish::Succeeded { text: result }, T0 + after).unwrap();
        run
    }

    fn task(&self, title: &str, waits_for: &[String]) -> String {
        self.studio.task(title, Template::General, waits_for)
    }

    /// Menandai tugas ini sebagai laporan dari run yang membaca aplikasi lain.
    fn mark_as_report(&self, task: &str) {
        let run = self.request(vec![read()], 2);
        self.sql(&format!(
            "UPDATE workflow_runs SET status = 'succeeded', finished_at_ms = {T0} WHERE id = '{run}';
             INSERT INTO flow_reports (run_id, task_id, created_at_ms) VALUES ('{run}', '{task}', {T0})"
        ));
    }

    fn status(&self, task: &str) -> TaskStatus {
        self.studio.seen(task).status
    }

    fn sql(&self, sql: &str) {
        self.ws().connection().execute_batch(sql).unwrap();
    }

    fn text(&self, sql: &str) -> String {
        self.ws().connection().query_row(sql, [], |row| row.get(0)).unwrap()
    }
}

/// Keadaan komputer yang wajar, pada saat tertentu. Yang diuji hanya persetujuannya.
struct Gate<'a> {
    room: &'a Room,
    after: i64,
}

impl Live for Gate<'_> {
    fn now_ms(&self) -> i64 {
        T0 + self.after
    }
    fn stop(&self) -> Stop {
        Stop { is_engaged: false, epoch: EPOCH }
    }
    fn call(&self) -> Stop {
        Stop { is_engaged: false, epoch: EPOCH }
    }
    fn session(&self) -> Option<Session> {
        Some(Session { id: "s-1".into(), is_fresh: true })
    }
    fn lock(&self) -> Lock {
        Lock { is_os_interactive: true, is_app_unlocked: true }
    }
    fn role_of(&self, principal_id: &str) -> Option<Role> {
        self.room.ws().role_of(principal_id).unwrap().and_then(|role| Role::parse(&role))
    }
    fn app(&self, app: &App) -> Option<SeenApp> {
        Some(SeenApp { signer: Some(app.signer.clone()), copies: 1, is_developer_tool: false })
    }
    fn is_permitted(&self) -> bool {
        true
    }
    fn can_see_screen(&self) -> bool {
        true
    }
    fn element(&self, action: &Action) -> Option<SeenElement> {
        Some(SeenElement {
            matches: 1,
            is_secret: false,
            can_do: true,
            label: action.control().and_then(|control| control.label.clone()),
            window: None,
            around: Some(Around { frame: Frame::Window, texts: vec!["Obrolan".into()] }),
            spot: None,
            ..SeenElement::default()
        })
    }
    fn asked_spot(&self) -> Option<Spot> {
        None
    }
    fn other_runs(&self) -> usize {
        0
    }
    fn consume(&self, scope: &StepScope) -> Result<(), Denied> {
        self.room.ws().dispatch_step(scope, T0 + self.after).map_err(|_| Denied::ApprovalRequired)
    }
}

impl Room {
    /// Yang dilakukan pelaksana sampai tepat sebelum efeknya, melewati kedua belas gerbang. `None` bila tidak ada
    /// langkah yang boleh dicoba, misalnya karena masih menunggu persetujuan.
    fn permit(&self, after: i64) -> Option<Result<ApprovedStep, Denied>> {
        Some(authorize(self.ws().flow_case().unwrap()?, &Gate { room: self, after }))
    }
}

fn denied(result: Result<impl std::fmt::Debug, StoreError>) -> Denied {
    match result.unwrap_err() {
        StoreError::Denied(denied) => denied,
        other => panic!("ditolak alasan lain: {other}"),
    }
}

// Izin

#[test]
fn a_chat_manages_only_after_its_own_proof_and_until_it_changes() {
    let room = Room::paired();
    let chat = || room.ws().bot().unwrap().unwrap().chat.unwrap();
    assert!(!chat().manages_team);
    let task = room.task("Rangkum", &[]);
    room.finished(&task, "Isi hasil", 2);
    assert!(!room.ws().tell_team(T0 + 3).unwrap());
    assert!(!room.ws().tell_chat("uji", Team::Agents, T0 + 3).unwrap());
    assert!(room.sent(3).is_empty(), "chat biasa tidak menerima kabar tim");

    let late = NewProof { age_ms: 5 * MINUTE, ..HERE };
    assert_eq!(denied(room.ws().allow_team(&room.at(4), &chat().id, &late)), Denied::PresenceRequired);
    let other = room.studio.member("admin", "admin");
    let by = Actor { principal_id: &other.id, ..room.at(4) };
    assert!(room.ws().allow_team(&by, &chat().id, &HERE).is_err(), "bukan orang yang dipasangkan");
    assert!(!chat().manages_team);

    room.ws().allow_team(&room.at(5), &chat().id, &HERE).unwrap();
    assert!(chat().manages_team);
    let welcome = room.news(5);
    assert_eq!(welcome.len(), 1, "yang terjadi sebelum izinnya tidak menyusul: {welcome:?}");
    assert!(welcome[0].text.contains("/task") && welcome[0].text.contains("/agents"));

    room.ws().tell_chat("uji", Team::Agents, T0 + 6).unwrap();
    room.ws().forbid_team(&room.at(7), &chat().id).unwrap();
    assert!(!chat().manages_team && room.sent(7).is_empty());

    // Memasangkan chat yang sama lagi tidak mengembalikan izinnya.
    room.ws().allow_team(&room.at(8), &chat().id, &HERE).unwrap();
    let link = room.ws().bot().unwrap().unwrap().id;
    let person = Sender { user_id: CHAT, name: "Ani".into(), username: None };
    room.ws().pair_chat(&room.at(9), &link, &person, &HERE).unwrap();
    assert!(!chat().manages_team);
    room.ws().allow_team(&room.at(10), &chat().id, &HERE).unwrap();
    room.ws().disconnect_bot(&room.at(11), &link).unwrap();
    assert_eq!(room.studio.count("chat_managers"), 0);
}

// Kabar dan hasil

#[test]
fn every_step_of_a_task_is_told_and_its_result_arrives_whole() {
    let room = Room::in_charge();
    let task = room.task("Rangkum penjualan", &[]);
    let result = "Baris panjang yang tidak boleh terpotong.\n".repeat(200);
    let run = room.finished(&task, &result, 2);
    let news = room.news(3);
    let code = reference(&task);
    assert_eq!(news[0].text, format!("Raka · {}\nMenerima “Rangkum penjualan” ({code}).", room.role("Raka")));
    assert!(news[1].text.contains("Mulai mengerjakan"));
    let parts: Vec<_> = news[2..].iter().collect();
    assert!(parts.len() > 2);
    let whole: String = parts.iter().map(|letter| letter.text.clone()).collect();
    assert_eq!(whole.matches("tidak boleh terpotong").count(), 200);
    let (last, before) = parts.split_last().unwrap();
    assert!(before.iter().all(|letter| letter.keys.is_empty()));
    let keys: Vec<_> = last.keys.iter().map(|(does, _)| *does).collect();
    assert_eq!(keys, [Does::Act(Act::AcceptResult), Does::Act(Act::AcceptAndGoOn)]);
    assert!(room.news(4).is_empty(), "tidak dikirim dua kali");

    let accept = last.key(Does::Act(Act::AcceptResult));
    let stranger = room.studio.member("admin", "admin");
    let by = Actor { principal_id: &stranger.id, ..room.at(5) };
    assert!(room.ws().press(&by, accept).is_err());
    assert!(matches!(room.ws().press(&room.at(5), "tebakan"), Err(StoreError::Missing)));
    assert!(room.ws().press(&room.at(5), accept).unwrap().is_empty());
    assert_eq!(room.status(&task), TaskStatus::Approved);
    assert!(room.ws().press(&room.at(6), accept).is_err(), "sekali pakai");
    let news = room.news(6);
    assert!(news.len() == 1 && news[0].text.contains("sudah disetujui"), "{news:?}");

    // Diminta lagi: tanpa tombol, karena sudah ditinjau.
    room.ws().resend_result(&room.at(7), &run).unwrap();
    assert!(room.sent(7).iter().all(|letter| letter.keys.is_empty()));
}

impl Room {
    fn role(&self, agent: &str) -> String {
        self.text(&format!(
            "SELECT r.display_name FROM agents a JOIN agent_roles r ON r.role_key = a.role_key \
             WHERE a.display_name = '{agent}'"
        ))
    }
}

/// Layaknya grup kantor: yang bergabung, dinonaktifkan, dan keluar diberitahukan dengan namanya, juga tugas yang diubah
/// dan diarsipkan.
#[test]
fn what_changes_in_the_office_is_told() {
    let room = Room::in_charge();
    let told = |after, wanted: &str| {
        let news = room.news(after);
        assert!(news.iter().any(|letter| letter.text.contains(wanted)), "{wanted}: {news:#?}");
    };
    let draft = AgentDraft { name: "Rani", role_key: "planner", sprite: "raka" };
    let rani = room.ws().create_agent(&room.at(10), &draft, "rani").unwrap();
    told(11, "Rani · Perencana\nBergabung dengan tim.");
    room.ws().set_agent_active(&room.at(12), &rani, 1, false).unwrap();
    told(13, "Rani · Perencana\nDinonaktifkan.");
    room.ws().set_agent_active(&room.at(14), &rani, 2, true).unwrap();
    told(15, "Aktif lagi");
    room.ws().dismiss_agent(&room.at(16), &rani, 3, HandOver::Unassigned).unwrap();
    told(17, "Keluar dari tim.");

    let task = room.task("Rapikan arsip", &[]);
    told(18, "Menerima “Rapikan arsip”");
    let version = room.ws().found_task(&task).unwrap().unwrap().version;
    room.ws().archive_task(&room.at(19), &task, version, &[]).unwrap();
    told(20, "“Rapikan arsip”");
    assert!(room.news(21).is_empty(), "tiap kabar hanya sekali");
}

/// Jawaban yang bukan hasil tidak menawarkan persetujuan, dan tidak melahirkan tugas yang sama buntunya.
#[test]
fn an_answer_that_is_stuck_offers_nothing_to_approve() {
    let room = Room::in_charge();
    let task = room.task("Rangkum stok", &[]);
    let agent = room.text("SELECT display_name FROM agents WHERE active = 1 ORDER BY id LIMIT 1");
    let text = format!("BELUM BISA: angkanya tidak ada.\nTUGASKAN @{agent}: cari angkanya");
    room.finished(&task, &text, 10);
    let news = room.news(20);
    let letter = news.iter().find(|letter| letter.text.contains("Belum bisa mengerjakan")).unwrap();
    assert!(letter.keys.is_empty() && letter.text.contains("Balas pesan ini"), "{letter:?}");
    assert_eq!(room.ws().proposed_orders(&text).unwrap(), 0);
}

#[test]
fn a_failure_says_why_and_old_news_is_dropped() {
    let room = Room::in_charge();
    let task = room.task("Rangkum", &[]);
    let run = room.studio.start(&task, 2);
    room.ws().claim_run(T0 + 2).unwrap();
    room.ws().finish_run(&run, Finish::Failed { code: "MODEL_TIMEOUT", partial: None }, T0 + 2).unwrap();
    // Komputernya baru tersambung lagi sejam kemudian.
    let news = room.news(60 * MINUTE);
    assert_eq!(news.len(), 1, "{news:?}");
    assert!(news[0].text.contains("sampai batas waktu") && news[0].text.contains("/work"));

    room.finished(&task, "Akhirnya selesai", 61 * MINUTE);
    room.ws().tell_team(T0 + 61 * MINUTE).unwrap();
    let news = room.sent(5 * 60 * MINUTE);
    assert_eq!(news.len(), 1, "hanya hasilnya yang masih berguna: {news:?}");
    assert!(news[0].text.contains("Akhirnya selesai"));

    let again = room.task("Lagi", &[]);
    room.finished(&again, "Terlalu lama", 6 * 60 * MINUTE);
    assert!(room.news(6 * 60 * MINUTE + DAY).is_empty());
}

#[test]
fn what_came_from_an_app_waits_for_a_button_wherever_it_travels() {
    let room = Room::in_charge();
    let report = room.task("Laporan: Kabar toko", &[]);
    room.mark_as_report(&report);
    let first = room.finished(&report, SECRET, 3);
    let news = room.news(3);
    let held = news.last().unwrap();
    assert!(news.iter().all(|letter| !letter.text.contains("45 ribu")), "{news:?}");
    assert_eq!(held.report, Report::Team { about: Team::Held { run_id: first.clone() } });
    assert!(!held.text.contains("Kabar toko"));

    // Tugas berikutnya memakai hasil itu, walaupun hubungannya dilepas sesudahnya.
    room.studio.review(&report, &first, Decision::Approved);
    let next = room.task("Balasan", std::slice::from_ref(&report));
    let second = room.finished(&next, "Balas: 45 ribu sudah termasuk", 60);
    room.sql("DELETE FROM task_dependencies");
    assert!(room.news(60).iter().all(|letter| !letter.text.contains("45 ribu")));
    // Revisinya juga.
    room.studio.review(&next, &second, Decision::RevisionRequested);
    let third = room.finished(&next, "Balasan baru: 45 ribu", 61);
    assert!(room.news(61).iter().all(|letter| !letter.text.contains("45 ribu")));
    room.ws().resend_result(&room.at(62), &third).unwrap();
    assert!(room.sent(62).iter().all(|letter| !letter.text.contains("45 ribu")), "juga bila diminta lagi");

    assert!(room.ws().press(&room.at(63), held.key(Does::Act(Act::ShowResult))).unwrap().is_empty());
    let shown = room.sent(63);
    assert!(shown.len() == 1 && shown[0].text.contains(SECRET), "{shown:?}");
    assert_eq!(room.studio.count("audit_events WHERE action = 'telegram.show_result'"), 1);

    // Tugas biasa tidak ikut tertahan.
    let plain = room.task("Biasa", &[]);
    room.finished(&plain, "Tanpa bahan", 64);
    assert!(room.news(64).iter().any(|letter| letter.text.contains("Tanpa bahan")));
}

/// Isi tugas di tengahnya sudah dihapus, jadi asal bahannya tidak bisa diperiksa lagi.
#[test]
fn a_trail_that_was_erased_counts_as_coming_from_an_app() {
    let room = Room::in_charge();
    let report = room.task("Laporan: Kabar toko", &[]);
    room.mark_as_report(&report);
    let first = room.finished(&report, SECRET, 3);
    room.studio.review(&report, &first, Decision::Approved);
    let middle = room.task("Ringkasan", std::slice::from_ref(&report));
    let second = room.finished(&middle, "Diringkas", 60);
    room.studio.review(&middle, &second, Decision::Approved);
    let last = room.task("Balasan", std::slice::from_ref(&middle));
    room.news(61);
    room.finished(&last, "Balas: 45 ribu sudah termasuk", 62);
    room.sql("DELETE FROM task_dependencies");
    let version = room.studio.seen(&middle).version;
    room.ws().archive_task(&room.at(63), &middle, version, &[]).unwrap();
    room.ws().delete_task(&room.at(64), &middle, version + 1, &[]).unwrap();
    let news = room.news(65);
    assert!(news.iter().any(|letter| matches!(&letter.report, Report::Team { about: Team::Held { .. } })));
    assert!(news.iter().all(|letter| !letter.text.contains("45 ribu")), "{news:?}");
}

#[test]
fn a_deleted_task_is_never_sent() {
    let room = Room::in_charge();
    let task = room.task("Rahasia", &[]);
    let run = room.finished(&task, "Isi rahasia", 2);
    room.ws().tell_team(T0 + 2).unwrap();
    room.studio.review(&task, &run, Decision::Approved);
    let version = room.studio.seen(&task).version;
    room.ws().archive_task(&room.at(51), &task, version, &[]).unwrap();
    room.ws().delete_task(&room.at(52), &task, version + 1, &[]).unwrap();
    let sent = room.sent(53);
    assert!(sent.iter().all(|letter| !letter.text.contains("ahasia")), "{sent:?}");
}

// Persetujuan

#[test]
fn a_write_is_approved_in_the_chat_with_every_value_in_sight() {
    let room = Room::in_charge();
    let run = room.request(vec![read(), write("Stok aman, kirim besok")], 2);
    assert_eq!(room.ws().unasked_flows(T0 + 2).unwrap(), std::slice::from_ref(&run));
    let ask = room.ws().ask_in_chat(&room.at(2), &run).unwrap().unwrap();
    assert_eq!((ask.ordinal, ask.proof), (None, None));
    assert!(room.ws().unasked_flows(T0 + 3).unwrap().is_empty(), "cukup sekali");
    let sent = room.sent(3);
    let plan = &sent[0];
    for part in ["Kabar toko", "“Stok aman, kirim besok”", "kolom “Pesan”", "Obrolan", "1. Membaca"] {
        assert!(plan.text.contains(part), "{part} tidak ada di {}", plan.text);
    }
    assert_eq!(
        room.ws().decide_from_chat(&room.at(4), plan.key(Does::Approve)).unwrap(),
        (run.clone(), true)
    );

    // Langkah tulisnya ditanyakan sendiri, sesudah langkah baca selesai.
    let first = room.permit(5).unwrap().unwrap();
    let verified = StepEnd::Verified { read: Some("isi") };
    room.ws().settle_step(&first.scope().step_run_id, verified, T0 + 5).unwrap();
    assert!(room.permit(5).is_none(), "langkah tulisnya belum disetujui");
    assert_eq!(room.ws().unasked_flows(T0 + 6).unwrap(), std::slice::from_ref(&run));
    let ask = room.ws().ask_in_chat(&room.at(6), &run).unwrap().unwrap();
    assert_eq!((ask.ordinal, ask.risk), (Some(2), Risk::UiWrite));
    let sent = room.sent(6);
    let step = sent.last().unwrap();
    assert!(step.text.contains("langkah 2 dari 2") && step.text.contains("Stok aman, kirim besok"));
    room.ws().decide_from_chat(&room.at(7), step.key(Does::Approve)).unwrap();
    let decided = || room.ws().flow_case().unwrap().unwrap().step_approval.unwrap().decided.unwrap();
    assert!(decided().is_chat_in_charge && decided().channel == Channel::Telegram);
    assert!(decided().proof.is_none());

    assert_eq!(room.permit(8).unwrap().unwrap().scope().step.action, write("Stok aman, kirim besok"));
}

/// Izin yang dicabut membuat langkah yang sudah disetujui, tetapi belum berjalan, ditolak gerbang.
#[test]
fn a_step_approved_by_a_chat_that_lost_its_say_does_not_run() {
    let room = Room::in_charge();
    let run = room.request(vec![write("Stok aman")], 2);
    for after in [2, 3] {
        room.ws().ask_in_chat(&room.at(after), &run).unwrap().unwrap();
        let sent = room.sent(after);
        room.ws().decide_from_chat(&room.at(after), sent.last().unwrap().key(Does::Approve)).unwrap();
        if after == 2 {
            assert!(room.permit(2).is_none(), "isinya belum disetujui");
        }
    }
    room.ws().forbid_team(&room.at(4), &room.chat()).unwrap();
    assert_eq!(room.permit(5).unwrap().unwrap_err(), Denied::ApprovalRequired);
    assert_ne!(room.text("SELECT status FROM workflow_step_runs"), "dispatching");
    // Mengizinkan lagi tidak menghidupkan persetujuan yang lama.
    room.ws().allow_team(&room.at(6), &room.chat(), &HERE).unwrap();
    assert_eq!(room.permit(7).unwrap().unwrap_err(), Denied::ApprovalRequired);
}

#[test]
fn a_question_that_does_not_fit_stays_at_the_desk() {
    let room = Room::in_charge();
    let run = room.request(vec![write(&"nilai ".repeat(700))], 2);
    assert_eq!(room.ws().ask_in_chat(&room.at(2), &run).unwrap(), None);
    assert_eq!(room.studio.count("approval_requests"), 0);
    let sent = room.sent(3);
    assert!(sent.len() == 1 && sent[0].keys.is_empty() && sent[0].text.contains("Jawab di komputer"));
    assert!(room.ws().unasked_flows(T0 + 3).unwrap().is_empty());
}

#[test]
fn a_question_open_at_the_desk_is_left_there() {
    let room = Room::in_charge();
    let run = room.request(vec![write("a")], 2);
    room.ws().ask_approval(&room.at(2), &run).unwrap();
    assert!(room.ws().unasked_flows(T0 + 3).unwrap().is_empty());
    assert!(matches!(room.ws().ask_in_chat(&room.at(3), &run), Err(StoreError::InvalidState)));
    // Yang lewat waktunya boleh ditanyakan di chat, dan desktop tetap bisa mengambil alih.
    let later = 6 * MINUTE;
    assert_eq!(room.ws().unasked_flows(T0 + later).unwrap(), std::slice::from_ref(&run));
    room.ws().ask_in_chat(&room.at(later), &run).unwrap().unwrap();
    let sent = room.sent(later);
    room.ws().ask_approval(&room.at(later + 1), &run).unwrap();
    assert!(room.ws().decide_from_chat(&room.at(later + 2), sent[0].key(Does::Approve)).is_err());
    assert_eq!(room.ws().flow(&run).unwrap().unwrap().status, FlowStatus::PendingApproval);
}

#[test]
fn a_locked_app_says_once_that_something_waits() {
    let room = Room::in_charge();
    let run = room.request(vec![write("a")], 2);
    assert!(room.ws().tell_waiting(&run, FlowEvent::WaitingLocked, T0 + 2).unwrap());
    assert!(!room.ws().tell_waiting(&run, FlowEvent::WaitingLocked, T0 + 3).unwrap());
    let sent = room.sent(3);
    let waiting = Team::Flow { run_id: run.clone(), event: FlowEvent::WaitingLocked, code: None };
    assert!(sent.len() == 1 && sent[0].report == Report::Team { about: waiting });
    room.ws().cancel_flow(&room.at(4), &run).unwrap();
    let news = room.news(4);
    assert!(news.len() == 1 && news[0].text.contains("dibatalkan"), "{news:?}");
}

// Cloud

const LIMITS: Limits = Limits { input_tokens: 1_000, output_tokens: 500, model_calls: 1 };

struct Offer {
    room: Room,
    question: CloudQuestion,
}

impl Offer {
    fn new() -> Self {
        let room = Room::in_charge();
        let connection = NewConnection {
            provider: Provider::Anthropic,
            region: None,
            base: None,
            model_ref: "model-uji",
            secret_ref: "provider/acak",
            price: Price { input: 1_000_000, output: 2_000_000 },
        };
        let profile_id = room.ws().connect_model(&room.at(1), &connection, &HERE).unwrap();
        room.ws().allow_cloud(&room.at(1), &HERE).unwrap();
        let profile = room.ws().profiles().unwrap().into_iter().find(|known| known.id == profile_id).unwrap();
        let task_id = room.task("Rangkum", &[]);
        let question = CloudQuestion {
            run_id: new_id(),
            task_version: room.studio.seen(&task_id).version,
            task_id,
            profile_id,
            profile_version: profile.version,
            digest: "a".repeat(64),
            is_check: false,
            host: "api.contoh.test".into(),
            model: "model-uji".into(),
            results: 0,
            excerpts: 0,
            readings: 0,
            characters: 120,
            input_ceiling: 300,
            cost: None,
            output_tokens: 500,
        };
        room.news(1);
        Self { room, question }
    }

    /// Pertanyaannya sampai di chat. Hasilnya tombol kirim dan tombol jangan kirim.
    fn asked(&self, after: i64) -> (String, String) {
        self.room.ws().tell_chat(&new_id(), Team::Cloud(self.question.clone()), T0 + after).unwrap();
        let sent = self.room.sent(after);
        assert!(sent[0].text.contains("api.contoh.test"));
        let key = |act| sent[0].key(Does::Act(act)).to_owned();
        (key(Act::SendCloud), key(Act::DeclineCloud))
    }

    fn start(&self, digest: &str, data: &str, after: i64) -> Result<String, StoreError> {
        let question = &self.question;
        let request = RunRequest {
            task_id: &question.task_id,
            expected_version: question.task_version,
            how: How::Cloud {
                run_id: &question.run_id,
                profile_id: &question.profile_id,
                profile_version: question.profile_version,
                limits: LIMITS,
                digest,
            },
            sources: &[],
            request_key: &question.run_id,
        };
        self.room.ws().start_cloud_from_chat(&self.room.at(after), &request, data)
    }
}

#[test]
fn a_cloud_run_leaves_only_with_its_own_button_and_contents() {
    let offer = Offer::new();
    let (room, digest) = (&offer.room, offer.question.digest.as_str());
    let (send, decline) = offer.asked(2);
    assert!(matches!(offer.start(digest, &decline, 3), Err(StoreError::Egress(EgressRefusal::Changed))));
    let other = "b".repeat(64);
    assert!(matches!(offer.start(&other, &send, 3), Err(StoreError::Egress(EgressRefusal::Changed))));
    assert_eq!(denied(offer.start(digest, &send, 2 + 5 * MINUTE)), Denied::ApprovalExpired);
    assert_eq!(room.studio.count("task_runs"), 0);

    let run = offer.start(digest, &send, 4).unwrap();
    assert!(offer.start(digest, &send, 5).is_err() && room.ws().press(&room.at(5), &decline).is_err());
    assert_eq!(room.studio.count("egress_approvals WHERE proof_id IS NULL"), 1);
    let job = room.ws().claim_cloud_run(&room.at(6), false).unwrap().unwrap();
    assert_eq!(job.run_id, run);
    room.ws().dispatch_cloud_call(&room.at(7), &run, digest, 300, false).unwrap();
}

#[test]
fn a_chat_that_lost_its_say_sends_nothing() {
    let offer = Offer::new();
    let (room, digest) = (&offer.room, offer.question.digest.as_str());
    let (send, _) = offer.asked(2);
    let run = offer.start(digest, &send, 3).unwrap();
    room.ws().claim_cloud_run(&room.at(4), false).unwrap().unwrap();
    room.ws().forbid_team(&room.at(5), &room.chat()).unwrap();
    let refused = room.ws().dispatch_cloud_call(&room.at(6), &run, digest, 300, false);
    assert!(matches!(refused, Err(StoreError::Egress(EgressRefusal::NotApproved))), "{refused:?}");

    let offer = Offer::new();
    let (_, decline) = offer.asked(2);
    assert!(offer.room.ws().press(&offer.room.at(3), &decline).unwrap().is_empty());
    // Tugasnya berubah sebelum pertanyaannya terkirim.
    let (room, task) = (&offer.room, &offer.question.task_id);
    room.ws().tell_chat("lama", Team::Cloud(offer.question.clone()), T0 + 4).unwrap();
    let draft = room.studio.draft("Rangkum lagi", Template::General, &[]);
    room.ws().update_task(&room.at(5), task, offer.question.task_version, &draft).unwrap();
    assert!(room.sent(6).is_empty());
}

/// Laporan mulai sendiri, dan yang mulai sendiri tidak pernah lewat cloud, juga selagi cloud diizinkan.
#[test]
fn only_a_finished_run_is_reported_and_never_in_the_cloud_by_itself() {
    let mut offer = Offer::new();
    let workflow = offer.room.text("SELECT id FROM automation_workflows");
    let (ws, at) = (offer.room.ws(), offer.room.at(1));
    let definition = r#"{"schema":1,"report":{}}"#;
    let version = ws.save_workflow_version(&at, &workflow, 3, definition).unwrap();
    ws.activate_workflow(&at, &workflow, 4, &version).unwrap();
    offer.room.version = version;
    let (room, question) = (&offer.room, &offer.question);
    let plan = Plan { definition_digest: Digest::of_text(definition).to_string(), ..room.plan(vec![read()]) };
    let ask = || room.ws().request_flow(&room.at(2), &plan, EPOCH, &new_id()).unwrap();
    // Yang dibatalkan atau gagal di tengah tidak dilaporkan, walaupun sudah berakhir.
    for ended in ["cancelled", "failed"] {
        let run = ask();
        room.sql(&format!(
            "UPDATE workflow_runs SET status = '{ended}', finished_at_ms = {T0} WHERE id = '{run}'"
        ));
    }
    let run = ask();
    assert!(room.ws().due_reports(T0 + 3).unwrap().is_empty(), "belum selesai");
    room.sql(&format!(
        "UPDATE workflow_runs SET status = 'succeeded', finished_at_ms = {T0} WHERE id = '{run}'"
    ));
    let due = room.ws().due_reports(T0 + 3).unwrap();
    assert_eq!(due.iter().map(|due| due.run_id.as_str()).collect::<Vec<_>>(), [run.as_str()]);
    let how = How::Cloud {
        run_id: &question.run_id,
        profile_id: &question.profile_id,
        profile_version: question.profile_version,
        limits: LIMITS,
        digest: &question.digest,
    };
    let agent = room.studio.agents[0].as_str();
    let wanted = Wanted { instructions: "Rangkum.", agent_id: agent, task_id: None };
    let refused = room.ws().create_report(&due[0], wanted, Some(&how), T0 + 3);
    assert_eq!(denied(refused), Denied::PresenceRequired);
    assert_eq!((room.studio.count("flow_reports"), room.studio.count("task_runs")), (0, 0));
    room.ws().create_report(&due[0], wanted, None, T0 + 4).unwrap();
    assert_eq!((room.studio.count("flow_reports"), room.studio.count("task_runs")), (1, 0));
}

// Agen menugaskan agen lain

#[test]
fn an_approved_result_hands_work_to_other_agents() {
    let room = Room::in_charge();
    let task = room.task("Rencana promosi", &[]);
    let result = "Rencananya siap.\n\nTUGASKAN @Nara: tulis naskah promosi kopi\n\
                  TUGASKAN @Sari: periksa harga di naskah\nTUGASKAN @Tidak Ada: abaikan";
    let run = room.finished(&task, result, 2);
    let news = room.news(2);
    let last = news.last().unwrap();
    assert!(last.text.contains("2 tugas untuk agen lain"));
    assert_eq!(room.studio.count("tasks"), 1, "belum ada yang dibuat sebelum disetujui");
    assert_eq!(room.ws().proposed_orders(result).unwrap(), 2);

    room.ws().press(&room.at(3), last.key(Does::Act(Act::AcceptAndDelegate))).unwrap();
    let news = room.news(3);
    let texts: Vec<_> = news.iter().map(|letter| letter.text.as_str()).collect();
    let given: Vec<_> = texts.iter().filter(|text| text.contains("dari Raka")).collect();
    assert_eq!(given.len(), 2, "{texts:?}");
    for text in given {
        assert!(text.starts_with("Raka · Planner") && text.contains("Sari memeriksa hasilnya"), "{text}");
        assert!(!text.contains("COSMUS membaca aplikasinya"), "tidak ada aplikasi yang akan dibaca: {text}");
    }
    let ready = room.ws().followers(&room.studio.owner.id).unwrap();
    assert_eq!(ready.len(), 2, "langsung bisa dikerjakan, karena hasilnya sudah disetujui");
    assert_eq!(room.ws().unoffered_tasks(&room.at(3)).unwrap().len(), 2);
    let offered = &ready[0].task_id;
    let key = format!("offer:{offered}:{}", room.studio.seen(offered).version);
    let news = Team::Task { task_id: offered.clone(), event: TaskEvent::NoModel, code: None };
    assert!(room.ws().tell_chat(&key, news, T0 + 4).unwrap());
    assert_eq!(room.ws().unoffered_tasks(&room.at(4)).unwrap().len(), 1);

    // Hasil yang sama tidak bisa menugaskan dua kali.
    let version = room.studio.seen(&task).version;
    let review =
        NewReview { run_id: &run, expected_version: version, decision: Decision::Approved, note: "" };
    assert!(room.ws().accept_and_delegate(&room.at(5), &review).is_err());
    assert_eq!(room.studio.count("tasks"), 3);
}

/// Usulan dari hasil yang diminta diperbaiki tidak menjadi tugas.
#[test]
fn only_an_approved_result_hands_out_work() {
    let room = Room::in_charge();
    let task = room.task("Rencana promosi", &[]);
    let run = room.finished(&task, "TUGASKAN @Nara: tulis naskah promosi kopi", 2);
    let expected_version = room.studio.seen(&task).version;
    let decision = Decision::RevisionRequested;
    let review = NewReview { run_id: &run, expected_version, decision, note: "Tambahkan harga." };
    let refused = room.ws().accept_and_delegate(&room.at(3), &review);
    assert!(matches!(refused, Err(StoreError::InvalidState)), "{refused:?}");
    assert_eq!((room.studio.count("tasks"), room.studio.count("delegations")), (1, 0));
    assert_eq!(room.status(&task), TaskStatus::Review);
}

/// Tulisan dari aplikasi lain bisa sampai ke hasil. Judul tugas yang lahir darinya tidak ikut ke Telegram.
#[test]
fn work_handed_out_from_an_app_report_hides_its_words() {
    let room = Room::in_charge();
    let report = room.task("Laporan: Kabar toko", &[]);
    room.mark_as_report(&report);
    let run = room.finished(&report, &format!("TUGASKAN @Nara: balas {SECRET}"), 3);
    room.news(3);
    let version = room.studio.seen(&report).version;
    let review =
        NewReview { run_id: &run, expected_version: version, decision: Decision::Approved, note: "" };
    assert_eq!(room.ws().accept_and_delegate(&room.at(4), &review).unwrap().len(), 1);
    let id = room.text("SELECT task_id FROM delegations");
    // Hubungannya dilepas, jadi yang tersisa hanya catatan siapa yang menugaskannya.
    room.sql("DELETE FROM task_dependencies");
    room.finished(&id, &format!("Balasan untuk {SECRET}"), 5);
    let news = room.news(5);
    assert!(news.len() >= 4);
    assert!(news.iter().all(|letter| !letter.text.contains("45 ribu")), "{news:?}");
    room.ws().tell_chat("daftar", Team::Tasks, T0 + 6).unwrap();
    assert!(room.sent(6).iter().all(|letter| !letter.text.contains("45 ribu")));
}

#[test]
fn the_lists_show_who_does_what() {
    let room = Room::in_charge();
    let (busy, done) = (room.task("Naskah", &[]), room.task("Brief", &[]));
    room.finished(&done, "Selesai", 2);
    room.studio.start(&busy, 3);
    room.ws().claim_run(T0 + 3).unwrap().unwrap();
    room.news(3);
    room.ws().tell_chat("agen", Team::Agents, T0 + 4).unwrap();
    room.ws().tell_chat("tugas", Team::Tasks, T0 + 4).unwrap();
    let sent = room.sent(4);
    assert!(sent[0].text.contains("Raka · ") && sent[0].text.contains("Mengerjakan “Naskah”"));
    assert!(sent[0].text.contains("1 perlu ditinjau") && sent[0].text.contains("Sari · "));
    assert!(sent[1].text.contains("Brief") && sent[1].text.contains(reference(&busy)));
}

// Melanjutkan tugas

impl Letter {
    fn acts(&self) -> Vec<Act> {
        let act = |(does, _): &(Does, String)| if let Does::Act(act) = does { Some(*act) } else { None };
        self.keys.iter().filter_map(act).collect()
    }

    fn act(&self, act: Act) -> &str {
        self.key(Does::Act(act))
    }
}

impl Room {
    /// Pembacaan aplikasi yang diajukan untuk melanjutkan `task`.
    fn reading_for(&mut self, task: &str, after: i64) -> String {
        let plan = self.plan_for(task, vec![read()]);
        self.ws().request_flow(&self.at(after), &plan, EPOCH, &new_id()).unwrap()
    }

    /// Rencana yang laporannya melanjutkan tugas ini.
    fn plan_for(&mut self, task: &str, actions: Vec<Action>) -> Plan {
        let workflow =
            self.ws().create_workflow(&self.at(0), &self.studio.project, "Baca", &new_id()).unwrap();
        let definition = format!(r#"{{"schema":1,"report":{{"task_id":"{task}"}}}}"#);
        let version = self.ws().save_workflow_version(&self.at(0), &workflow, 1, &definition).unwrap();
        self.ws().activate_workflow(&self.at(0), &workflow, 2, &version).unwrap();
        self.version = version;
        Plan { definition_digest: Digest::of_text(&definition).to_string(), ..self.plan(actions) }
    }

    /// Pembacaannya selesai, dan bacaannya diberikan. Hasilnya tugas yang menerimanya.
    fn read_out(&self, run: &str, task: &str, after: i64) -> String {
        let at = T0 + after;
        self.sql(&format!(
            "UPDATE workflow_runs SET status = 'succeeded', finished_at_ms = {at} \
             WHERE id = '{run}' AND finished_at_ms IS NULL"
        ));
        let due = self.ws().due_reports(at).unwrap();
        let agent_id = self.studio.agents[1].as_str();
        let wanted = Wanted { instructions: "Tulis hasilnya.", agent_id, task_id: Some(task) };
        self.ws().create_report(&due[0], wanted, None, at).unwrap()
    }

    fn unoffered(&self, after: i64) -> Vec<String> {
        let tasks = self.ws().unoffered_tasks(&self.at(after)).unwrap();
        tasks.into_iter().map(|task| task.id).collect()
    }

    fn followers(&self) -> Vec<String> {
        let ready = self.ws().followers(&self.studio.owner.id).unwrap();
        ready.into_iter().map(|task| task.task_id).collect()
    }
}

/// Keluhan yang melahirkannya: rencana yang disetujui tidak pernah dikerjakan. Yang ditulis planner dikerjakan agen lain.
#[test]
fn an_approved_plan_is_carried_out() {
    let room = Room::in_charge();
    let task = room.task("Rencana promosi", &[]);
    let run = room.finished(&task, "Rencananya: tulis tiga naskah kopi.", 2);
    let news = room.news(2);
    let last = news.last().unwrap();
    assert!(last.text.contains("Setujui dan kerjakan juga membuat tugas lanjutan"), "{}", last.text);
    let next = room.ws().press(&room.at(3), last.act(Act::AcceptAndGoOn)).unwrap().remove(0);
    assert_eq!((room.status(&task), room.status(&next)), (TaskStatus::Approved, TaskStatus::Ready));
    let (old, new) = (room.studio.seen(&task), room.studio.seen(&next));
    let nara = Some(room.studio.agents[1].clone());
    assert_eq!((new.title.as_str(), &new.agent_id), ("Kerjakan: Rencana promosi", &nara));
    assert!(new.instructions.ends_with(&old.instructions) && new.instructions.contains("bukan rencana baru"));
    assert_eq!(
        room.followers(),
        std::slice::from_ref(&next),
        "langsung dikerjakan bila modelnya ada di perangkat ini"
    );
    assert_eq!(room.unoffered(3), std::slice::from_ref(&next), "atau ditawarkan ke cloud");
    let code = reference(&next);
    let told = format!("Raka · Planner\nMenerima “Kerjakan: Rencana promosi” ({code})");
    assert!(room.news(4).iter().any(|letter| letter.text.starts_with(&told)));

    room.studio.start(&next, 5);
    let job = room.ws().claim_run(T0 + 5).unwrap().unwrap();
    assert_eq!(job.inputs[0].text, "Rencananya: tulis tiga naskah kopi.");
    room.ws().finish_run(&job.run_id, Finish::Succeeded { text: "Tiga naskahnya." }, T0 + 5).unwrap();
    room.checked(&next, 5);

    // Satu hasil dilanjutkan satu kali, dan judulnya tidak bertumpuk.
    assert!(!room.ws().task_detail(&task).unwrap().can_go_on);
    assert!(matches!(room.ws().go_on(&room.at(6), &run), Err(StoreError::InvalidState)));
    room.studio.review(&next, &job.run_id, Decision::Approved);
    assert!(room.ws().task_detail(&next).unwrap().can_go_on);
    let third = room.ws().go_on(&room.at(60), &job.run_id).unwrap();
    let third = room.studio.seen(&third);
    assert_eq!((third.title, third.instructions), (new.title, new.instructions));
    assert_eq!(room.studio.count("audit_events WHERE action = 'task.go_on'"), 2);
}

#[test]
fn only_an_approved_result_goes_on() {
    let room = Room::in_charge();
    let task = room.task("Rencana promosi", &[]);
    let run = room.finished(&task, "Rencananya.", 2);
    let expected_version = room.studio.seen(&task).version;
    let decision = Decision::RevisionRequested;
    let review = NewReview { run_id: &run, expected_version, decision, note: "Tambahkan harga." };
    assert!(matches!(room.ws().accept_and_go_on(&room.at(3), &review), Err(StoreError::InvalidState)));
    assert!(matches!(room.ws().go_on(&room.at(3), &run), Err(StoreError::InvalidState)));
    assert_eq!((room.studio.count("tasks"), room.status(&task)), (1, TaskStatus::Review));

    // Laporan dari aplikasi sudah berisi hasil akhirnya.
    let report = room.task("Laporan: Kabar toko", &[]);
    room.mark_as_report(&report);
    let run = room.finished(&report, SECRET, 4);
    room.studio.review(&report, &run, Decision::Approved);
    assert!(!room.ws().task_detail(&report).unwrap().can_go_on);
    assert!(matches!(room.ws().go_on(&room.at(60), &run), Err(StoreError::InvalidState)));
}

/// T118. Hasil tanpa bahan mengakuinya, dan lanjutannya tidak mulai sendiri sebelum aplikasinya dibaca.
#[test]
fn a_result_written_without_its_app_says_so_and_waits_for_reading() {
    let mut room = Room::in_charge();
    let task = room.task("Rangkum semua isi Obrolan", &[]);
    let lack = room.ws().lack_of(&task).unwrap().unwrap();
    assert_eq!((lack.app.as_str(), &lack.target_id), ("Obrolan", &Some(room.target.id.clone())));
    room.finished(&task, "Laporannya belum ada, karena isi obrolannya tidak ada di bahan.", 2);
    let news = room.news(2);
    let last = news.last().unwrap();
    assert!(last.text.contains("Bahan belum ada: Obrolan belum dibaca untuk tugas ini."), "{}", last.text);
    assert_eq!(last.acts(), [Act::ReadAndGoOn, Act::AcceptResult, Act::AcceptAndGoOn]);

    let next = room.ws().press(&room.at(3), last.act(Act::AcceptAndGoOn)).unwrap().remove(0);
    assert!(room.ws().lack_of(&next).unwrap().is_some_and(|lack| lack.run_id.is_none()));
    assert!(room.followers().is_empty() && room.unoffered(3).is_empty(), "tidak bekerja tanpa bahan");
    let run = room.reading_for(&next, 4);
    assert_eq!(
        room.ws().lack_of(&next).unwrap().unwrap().run_id,
        Some(run.clone()),
        "tidak diajukan dua kali"
    );
    assert_eq!(room.read_out(&run, &next, 5), next, "bacaannya masuk ke tugas yang sama");
    assert_eq!((room.studio.count("tasks"), room.ws().lack_of(&next).unwrap()), (2, None));
    assert_eq!(room.unoffered(6), std::slice::from_ref(&next));
    room.finished(&next, SECRET, 7);
    let news = room.news(7);
    assert!(news.iter().all(|letter| !letter.text.contains("45 ribu")), "{news:?}");
    assert_eq!(news.last().unwrap().acts(), [Act::ShowResult]);
}

/// Tugas yang sama dikerjakan lagi dengan isinya, tanpa menyetujui hasil yang belum punya bahan.
#[test]
fn reading_the_app_later_reopens_the_same_task() {
    let mut room = Room::in_charge();
    let task = room.task("Rangkum semua isi Obrolan", &[]);
    room.finished(&task, "Belum bisa dikerjakan.", 2);
    let news = room.news(2);
    let read = news.last().unwrap().act(Act::ReadAndGoOn);
    assert_eq!(room.ws().press(&room.at(3), read).unwrap(), std::slice::from_ref(&task));
    assert_eq!((room.status(&task), room.studio.count("tasks")), (TaskStatus::RevisionRequested, 1));
    assert_eq!(room.studio.count("xp_events"), 0);
    assert!(room.unoffered(3).is_empty(), "menunggu bacaannya");
    let run = room.reading_for(&task, 4);
    assert_eq!(room.read_out(&run, &task, 5), task);
    assert_eq!(room.unoffered(6), std::slice::from_ref(&task));
    room.studio.start(&task, 7);
    let job = room.ws().claim_run(T0 + 7).unwrap().unwrap();
    assert!(job.revision.unwrap().note.contains("Tulis hasil lengkapnya"));
    room.ws().finish_run(&job.run_id, Finish::Succeeded { text: SECRET }, T0 + 7).unwrap();
    assert!(room.unoffered(8).is_empty(), "bacaannya sudah dipakai");

    // Catatan orangnya ikut, dan yang bahannya sudah ada tidak bisa dibuka lagi lewat jalan ini.
    assert!(matches!(room.ws().reopen_for_reading(&room.at(8), &task, ""), Err(StoreError::InvalidState)));
    let other = room.task("Laporkan isi Obrolan", &[]);
    let first = room.finished(&other, "Belum ada.", 9);
    room.ws().reopen_for_reading(&room.at(10), &other, "Urutkan per orang.").unwrap();
    let detail = room.ws().task_detail(&other).unwrap();
    let note = &detail.runs.iter().find(|run| run.id == first).unwrap().review.as_ref().unwrap().note;
    assert!(note.starts_with("Urutkan per orang.\n\n") && note.contains("dari isi yang dibaca"), "{note}");
}

/// Bacaan untuk tugas yang sudah berubah nasibnya tetap menjadi laporan, bukan hilang atau masuk ke tempat lain.
#[test]
fn a_reading_never_lands_in_a_task_that_cannot_take_it() {
    for fate in ["deleted", "approved", "elsewhere", "running"] {
        let mut room = Room::in_charge();
        let task = room.task("Rangkum semua isi Obrolan", &[]);
        let run = room.reading_for(&task, 2);
        match fate {
            "deleted" => {
                let version = room.studio.seen(&task).version;
                room.ws().archive_task(&room.at(3), &task, version, &[]).unwrap();
                room.ws().delete_task(&room.at(4), &task, version + 1, &[]).unwrap();
            }
            "approved" => {
                let done = room.finished(&task, "Belum ada.", 3);
                room.studio.review(&task, &done, Decision::Approved);
            }
            "elsewhere" => {
                let other = room.ws().create_project(&room.at(3), "Lain", &new_id()).unwrap();
                room.sql(&format!("UPDATE tasks SET project_id = '{other}' WHERE id = '{task}'"));
            }
            _ => {
                room.studio.start(&task, 3);
            }
        }
        let made = room.read_out(&run, &task, 60);
        assert_ne!(made, task, "{fate}");
        let title = room.text(&format!("SELECT title FROM tasks WHERE id = '{made}'"));
        assert_eq!((title.as_str(), room.studio.count("flow_reports")), ("Laporan: Baca", 1), "{fate}");
    }
}

/// Keluhan 27 Desember 2026: rencana untuk merangkum WhatsApp dipecah menjadi tugas yang tidak menyebut WhatsApp lagi,
/// lalu tiap agen menjawab bahwa bahannya belum ada.
#[test]
fn work_born_of_an_unread_request_still_knows_its_app() {
    let mut room = Room::in_charge();
    let task = room.task("Rangkum semua isi Obrolan Tim Gudang", &[]);
    let plan = "Rencananya enam langkah.\n\nTUGASKAN @Nara: rapikan bahannya\nTUGASKAN @Sari: kerjakan langkah 5 dan 6";
    let run = room.finished(&task, plan, 2);
    let news = room.news(2);
    let last = news.last().unwrap();
    assert_eq!(
        last.acts(),
        [Act::ReadAndGoOn, Act::AcceptResult, Act::AcceptAndGoOn],
        "usulannya tanpa bahan"
    );
    assert!(!last.text.contains("tugas untuk agen lain"), "{}", last.text);

    // Tombol dari sebelum pembaruan ini, atau rencana yang sudah terlanjur dibagi.
    let expected_version = room.studio.seen(&task).version;
    let review = NewReview { run_id: &run, expected_version, decision: Decision::Approved, note: "" };
    let made = room.ws().accept_and_delegate(&room.at(3), &review).unwrap();
    assert_eq!(made.len(), 2);
    assert!(room.followers().is_empty() && room.unoffered(3).is_empty(), "tidak bekerja tanpa bahan");
    for id in &made {
        let lack = room.ws().lack_of(id).unwrap().unwrap();
        assert_eq!((lack.app.as_str(), &lack.target_id), ("Obrolan", &Some(room.target.id.clone())));
        assert!(
            lack.text.contains("Tim Gudang"),
            "nama percakapannya dari permintaan asalnya: {}",
            lack.text
        );
    }

    // Cucunya juga, dan hanya sampai bahannya benar-benar ada.
    let second = room.finished(&made[1], "Belum bisa.\nTUGASKAN @Nara: selesaikan sisanya", 60);
    let expected_version = room.studio.seen(&made[1]).version;
    let review = NewReview { run_id: &second, expected_version, decision: Decision::Approved, note: "" };
    let grandchild = room.ws().accept_and_delegate(&room.at(61), &review).unwrap().remove(0);
    assert!(room.ws().lack_of(&grandchild).unwrap().is_some());
    let reading = room.reading_for(&made[0], 62);
    assert_eq!(room.read_out(&reading, &made[0], 63), made[0]);
    assert_eq!(room.ws().lack_of(&made[0]).unwrap(), None);
    let third = room.finished(&made[0], "Rapi.\nTUGASKAN @Sari: tulis laporannya", 64);
    let expected_version = room.studio.seen(&made[0]).version;
    let review = NewReview { run_id: &third, expected_version, decision: Decision::Approved, note: "" };
    let last = room.ws().accept_and_delegate(&room.at(65), &review).unwrap().remove(0);
    assert_eq!(room.ws().lack_of(&last).unwrap(), None, "bahannya datang dari tugas yang sudah membaca");
    assert!(room.followers().contains(&last));
}

/// Agen boleh mengusulkan tugas yang membaca aplikasi, walaupun permintaan asalnya tidak menyebutnya.
#[test]
fn a_proposed_reading_does_not_start_blind() {
    let room = Room::in_charge();
    let task = room.task("Siapkan rapat mingguan", &[]);
    room.finished(
        &task,
        "Agendanya.\nTUGASKAN @Nara: rangkum isi Obrolan\nTUGASKAN @Sari: tulis undangan",
        2,
    );
    let news = room.news(2);
    let made = room.ws().press(&room.at(3), news.last().unwrap().act(Act::AcceptAndDelegate)).unwrap();
    assert!(room.ws().lack_of(&made[0]).unwrap().is_some());
    assert_eq!(room.ws().lack_of(&made[1]).unwrap(), None);
    assert_eq!(room.followers(), [made[1].clone()], "yang tidak butuh aplikasi tetap langsung dikerjakan");
}

/// Tanpa izin aplikasinya, yang ditawarkan hanya yang tidak buntu.
#[test]
fn an_app_that_is_not_allowed_yet_offers_no_dead_end() {
    let room = Room::in_charge();
    let task = room.task("Rangkum grup Slack hari ini", &[]);
    let lack = room.ws().lack_of(&task).unwrap().unwrap();
    assert_eq!((lack.app.as_str(), lack.target_id), ("Slack", None));
    room.finished(&task, "Belum ada bahannya.", 2);
    let news = room.news(2);
    let last = news.last().unwrap();
    assert!(last.text.contains("Izinkan Slack dulu di halaman Workflow di komputer"), "{}", last.text);
    assert_eq!(last.acts(), [Act::AcceptResult]);
}

#[test]
fn material_that_is_there_or_on_its_way_is_not_missing() {
    let room = Room::in_charge();
    // Tidak meminta apa pun dibaca, atau menyebut aplikasinya hanya sebagai tujuan.
    for title in ["Tulis caption untuk Obrolan", "Rangkum penjualan lalu kirim ke Obrolan", "Rangkum rapat"] {
        assert_eq!(room.ws().lack_of(&room.task(title, &[])).unwrap(), None, "{title}");
    }
    // Hasil tugas sebelumnya masih ditunggu, lalu datang dari aplikasi.
    let report = room.task("Laporan: Kabar toko", &[]);
    room.mark_as_report(&report);
    let next = room.task("Rangkum isi Obrolan", std::slice::from_ref(&report));
    assert_eq!(room.ws().lack_of(&next).unwrap(), None);
    let run = room.finished(&report, SECRET, 3);
    room.studio.review(&report, &run, Decision::Approved);
    assert_eq!(room.ws().lack_of(&next).unwrap(), None);
    // Hasil sebelumnya datang, tetapi juga tanpa bahan.
    let empty = room.task("Rencana", &[]);
    let after = room.task("Rangkum isi Obrolan", std::slice::from_ref(&empty));
    let run = room.finished(&empty, "Belum ada.", 60);
    room.studio.review(&empty, &run, Decision::Approved);
    assert!(room.ws().lack_of(&after).unwrap().is_some());
    // Orangnya memilih dokumen sebagai bahannya.
    let copy = NewDocument { title: "Salinan obrolan", kind: "text", text: "Budi: harga 45 ribu" };
    room.ws().import_document(&room.at(61), &room.studio.project, &copy, &new_id()).unwrap();
    let version_id = room.ws().documents(&room.studio.project).unwrap().remove(0).latest.id;
    let source = Source { version_id, start: 0, end: 4 };
    room.studio.try_start(&after, 61, &[source], &new_id()).unwrap();
    let run = room.ws().claim_run(T0 + 61).unwrap().unwrap().run_id;
    room.ws().finish_run(&run, Finish::Succeeded { text: "Rangkumannya." }, T0 + 61).unwrap();
    assert_eq!(room.ws().lack_of(&after).unwrap(), None);
}

/// Lanjutannya tetap tahu asal bahannya, walaupun hubungannya dilepas.
#[test]
fn work_that_goes_on_from_an_app_keeps_hiding_its_words() {
    let room = Room::in_charge();
    let report = room.task("Laporan: Kabar toko", &[]);
    room.mark_as_report(&report);
    let run = room.finished(&report, SECRET, 3);
    room.studio.review(&report, &run, Decision::Approved);
    let plan = room.task("Rencana balasan", std::slice::from_ref(&report));
    let run = room.finished(&plan, "Rencana: balas 45 ribu", 60);
    room.news(60);
    room.studio.review(&plan, &run, Decision::Approved);
    let next = room.ws().go_on(&room.at(61), &run).unwrap();
    room.sql("DELETE FROM task_dependencies");
    room.finished(&next, "Balasan: 45 ribu", 62);
    let news = room.news(62);
    assert!(news.iter().all(|letter| !letter.text.contains("45 ribu")), "{news:?}");
    assert_eq!(news.last().unwrap().acts(), [Act::ShowResult]);
}

// Mencari tugas

#[test]
fn a_task_is_found_by_its_short_code_only_when_it_is_the_only_one() {
    let room = Room::in_charge();
    let task = room.task("Rangkum", &[]);
    let found = room.ws().task_by_reference(reference(&task)).unwrap().unwrap();
    assert_eq!((found.id.as_str(), found.status, found.result_of), (task.as_str(), TaskStatus::Ready, None));
    let run = room.finished(&task, "Hasil", 2);
    let found = room.ws().found_task(&task).unwrap().unwrap();
    assert_eq!((found.result_of.as_deref(), found.was_cloud), (Some(run.as_str()), false));
    assert_eq!(room.ws().task_by_reference("00000000").unwrap(), None);
    let draft = TaskDraft { title: "Kembar", ..room.studio.draft("Kembar", Template::General, &[]) };
    let twin = room.ws().create_task(&room.at(3), &room.studio.project, &draft, &new_id()).unwrap();
    room.sql("PRAGMA foreign_keys = OFF");
    room.sql(&format!("UPDATE tasks SET id = 'kembar-{}' WHERE id = '{twin}'", reference(&task)));
    assert_eq!(room.ws().task_by_reference(reference(&task)).unwrap(), None);
}

// Langsung baca

const ASKED: &str = "Rangkum semua isi Obrolan";

impl Room {
    /// Chat-nya mengelola tim, dan aplikasinya boleh langsung dibaca.
    fn direct() -> Self {
        let mut room = Self::in_charge();
        room.regrant(true, 1);
        room
    }

    fn regrant(&mut self, reads_on_request: bool, after: i64) {
        let allowance = Allowance { actions: ActionKey::PLANNABLE, reads_on_request };
        let version = self.target.grant_version;
        self.ws().enable_target(&self.at(after), &self.target.id, version, allowance, &HERE).unwrap();
        self.target.grant_version += 1;
    }

    /// Tugas dari chat dengan perintah membacanya, dan run-nya.
    fn ordered(&mut self, actions: Vec<Action>, after: i64) -> (String, String) {
        let task = self.task(ASKED, &[]);
        let run = self.carry_out(&task, actions, after);
        (task, run)
    }

    fn carry_out(&mut self, task: &str, actions: Vec<Action>, after: i64) -> String {
        self.ws().order_reading(&self.at(after), task).unwrap();
        self.retry(task, actions, after)
    }

    fn retry(&mut self, task: &str, actions: Vec<Action>, after: i64) -> String {
        let plan = self.plan_for(task, actions);
        let orders = self.ws().waiting_orders(&self.at(after)).unwrap();
        let order = orders.iter().find(|order| order.task_id == *task).expect("perintahnya menunggu");
        self.ws().request_ordered(&self.at(after), order, &plan, EPOCH).unwrap()
    }

    fn waiting(&self, after: i64) -> Vec<String> {
        let orders = self.ws().waiting_orders(&self.at(after)).unwrap();
        orders.into_iter().map(|order| order.task_id).collect()
    }

    /// Run-nya berhenti dengan sebab ini.
    fn ended(&self, run: &str, status: &str, code: &str) {
        self.sql(&format!(
            "UPDATE workflow_step_runs SET status = 'cancelled' WHERE workflow_run_id = '{run}';
             UPDATE workflow_runs SET status = '{status}', error_code = '{code}', finished_at_ms = {T0} WHERE id = '{run}'"
        ));
    }

    /// Perintahnya bukan persetujuan untuk run ini, dan tidak ada langkah yang lolos.
    fn is_refused(&self, run: &str, after: i64) {
        assert!(!self.ws().is_ordered(run).unwrap());
        assert!(!self.ws().ordered_flows().unwrap().contains(&run.to_owned()));
        assert_eq!(denied(self.ws().go_ahead(&self.at(after), run)), Denied::ApprovalRequired);
        assert_eq!(self.studio.count("approval_decisions"), 0);
        assert!(self.permit(after).is_none());
    }
}

/// T121. Perintah orangnya menjadi persetujuannya, dengan jurnal yang sama seperti tombolnya.
#[test]
fn an_order_from_the_chat_is_the_approval_for_reading() {
    let mut room = Room::direct();
    let (_, run) = room.ordered(vec![read()], 2);
    assert_eq!(room.ws().ordered_flows().unwrap(), std::slice::from_ref(&run));
    assert!(room.permit(2).is_none(), "belum disetujui apa pun");
    room.ws().go_ahead(&room.at(2), &run).unwrap();
    assert!(room.permit(3).expect("langkahnya siap").is_ok(), "lolos semua gerbang");
    assert_eq!(room.text("SELECT group_concat(DISTINCT channel) FROM approval_decisions"), "telegram");
    assert_eq!(room.text("SELECT count(*) || '' FROM audit_events WHERE action = 'approval.by_order'"), "1");
    assert_eq!(room.studio.count("telegram_callback_grants"), 0, "tidak ada tombol yang ikut dibuat");
}

/// T121. Selain membaca, tidak ada yang ikut. Juga bila hanya satu dari langkahnya yang menulis.
#[test]
fn an_order_never_approves_more_than_reading() {
    let mut room = Room::direct();
    let send = Action::Invoke { control: control(ControlKind::Button, "Kirim"), expect: None };
    for actions in [vec![read(), write("a")], vec![Action::Launch, read()], vec![send]] {
        let (_, run) = room.ordered(actions, 2);
        room.is_refused(&run, 2);
    }
}

/// T121. Aplikasi yang tidak dinyalakan, atau yang izinnya berubah sesudah perintahnya, tetap ditanyakan.
#[test]
fn an_order_counts_only_for_an_app_that_was_switched_on() {
    let mut room = Room::in_charge();
    let (_, asked) = room.ordered(vec![read()], 2);
    room.is_refused(&asked, 2);

    let mut room = Room::direct();
    let (_, run) = room.ordered(vec![read()], 2);
    assert!(room.ws().is_ordered(&run).unwrap());
    room.regrant(true, 3);
    assert!(!room.ws().is_ordered(&run).unwrap(), "izin yang lain dari saat diajukan");

    // Mencabut izinnya mematikannya, dan memberi izin lagi tidak menyalakannya kembali.
    room.ws().disable_target(&room.at(4), &room.target.id, room.target.grant_version).unwrap();
    assert!(!room.ws().targets().unwrap()[0].reads_on_request);
    room.target.grant_version += 1;
    room.regrant(false, 5);
    assert!(!room.ws().targets().unwrap()[0].reads_on_request);
    // Database menolak menyalakannya tanpa bukti kehadiran yang baru.
    let silently = "UPDATE automation_targets SET reads_on_request = 1";
    assert!(room.ws().connection().execute_batch(silently).is_err());
}

/// T121. Hanya kata-kata orangnya sendiri. Tugas yang lahir dari hasil agen bisa berasal dari isi yang dibacanya.
#[test]
fn work_that_an_agent_handed_out_is_still_asked() {
    let mut room = Room::direct();
    let task = room.task("Rencana promosi", &[]);
    room.finished(&task, "Bagiannya.\nTUGASKAN @Nara: rangkum isi Obrolan", 2);
    let news = room.news(2);
    let made =
        room.ws().press(&room.at(3), news.last().unwrap().act(Act::AcceptAndDelegate)).unwrap().remove(0);
    let run = room.carry_out(&made, vec![read()], 4);
    room.is_refused(&run, 4);
    // Yang ditanyakan di chat tetap bisa disetujui dengan tombolnya.
    assert!(room.ws().ask_in_chat(&room.at(4), &run).unwrap().is_some());
}

/// T121. Run yang tidak diminta lewat perintah tidak ikut, walaupun membaca aplikasi yang sama.
#[test]
fn a_run_without_an_order_is_still_asked() {
    let mut room = Room::direct();
    let task = room.task(ASKED, &[]);
    let run = room.reading_for(&task, 2);
    room.is_refused(&run, 2);
    // Menempelkan perintah pada run dari desktop ditolak databasenya.
    room.ws().order_reading(&room.at(2), &task).unwrap();
    let glue = format!("UPDATE chat_orders SET run_id = '{run}' WHERE task_id = '{task}'");
    assert!(room.ws().connection().execute_batch(&glue).is_err());
}

/// T121. Izin chat-nya dicabut: perintah yang menunggu hilang, dan yang sudah diajukan tidak berjalan.
#[test]
fn an_order_lives_only_as_long_as_the_chat_that_gave_it() {
    let mut room = Room::direct();
    let (_, run) = room.ordered(vec![read()], 2);
    let waiting = room.task(ASKED, &[]);
    room.ws().order_reading(&room.at(2), &waiting).unwrap();
    room.ws().forbid_team(&room.at(3), &room.chat()).unwrap();
    assert_eq!(room.studio.count("chat_orders"), 0);
    room.is_refused(&run, 3);
    let gone = room.ws().order_reading(&room.at(4), &waiting);
    assert!(gone.is_err(), "chat yang tidak mengelola tim tidak memberi perintah");
    room.ws().allow_team(&room.at(5), &room.chat(), &HERE).unwrap();
    assert!(room.waiting(5).is_empty());
    assert!(!room.ws().is_ordered(&run).unwrap());
}

/// Sebab yang bisa hilang sendiri dicoba lagi, paling banyak tiga kali. Keputusan orangnya tidak dilawan.
#[test]
fn an_order_is_tried_again_only_for_what_passes() {
    let mut room = Room::direct();
    let (task, mut run) = room.ordered(vec![read()], 2);
    assert!(room.waiting(2).is_empty(), "sedang dikerjakan");
    for (after, code) in [(3, "target_moved"), (4, "device_locked")] {
        room.ended(&run, "failed", code);
        assert_eq!(room.waiting(after), std::slice::from_ref(&task));
        run = room.retry(&task, vec![read()], after);
    }
    room.ended(&run, "failed", "target_moved");
    assert!(room.waiting(5).is_empty(), "sudah tiga kali");

    for (status, code) in [("cancelled", "rejected"), ("blocked", "stopped"), ("failed", "prohibited")] {
        let (_, run) = room.ordered(vec![read()], 6);
        room.ended(&run, status, code);
        assert!(room.waiting(7).is_empty(), "{status} {code}");
    }
    // Perintah yang diberikan lagi mulai dari awal, dan yang lama sekali tidak dikerjakan tiba-tiba.
    room.ws().order_reading(&room.at(8), &task).unwrap();
    assert_eq!(room.waiting(8), [task]);
    assert!(room.waiting(8 + DAY).is_empty());
}

// Membalas percakapan

const REPLY: &str = "Stoknya 40 kg.";

fn reply(name: &str, value: &str) -> Action {
    Action::ScreenReply { window: None, name: name.into(), value: value.into() }
}

impl Room {
    /// Balasan yang ditulis agen, layak menurut pemeriksanya, dan sampai di chat. Hasilnya tugasnya dan pesannya.
    fn with_a_draft() -> (Self, String, Letter) {
        let mut room = Self::direct();
        let task = room.task("Balas pesan WhatsApp untuk Tim Gudang", &[]);
        let names = vec!["Tim Gudang".to_owned()];
        let tour = Action::ScreenTour { window: None, names, way: Way::Up, pages: 2 };
        let run = room.carry_out(&task, vec![tour], 2);
        room.approve_by_order(&run, 2);
        let step = room.permit(3).unwrap().unwrap();
        let seen = StepEnd::Verified { read: Some("Budi: stoknya berapa?") };
        room.ws().settle_step(&step.scope().step_run_id, seen, T0 + 3).unwrap();
        room.read_out(&run, &task, 4);
        room.finished(&task, &format!("BALASAN: {REPLY}"), 5);
        let shown = room.news(5).pop().unwrap();
        (room, task, shown)
    }

    /// Rencananya, lalu langkahnya. Keduanya dari perintah atau tekanan yang sama.
    fn approve_by_order(&self, run: &str, after: i64) {
        for what in ["rencana", "langkah"] {
            assert_eq!(self.ws().ordered_flows().unwrap(), [run], "{what} masih menunggu");
            self.ws().go_ahead(&self.at(after), run).unwrap();
        }
    }

    fn press_send(&self, shown: &Letter, act: Act, plan: &Plan, after: i64) -> Result<String, StoreError> {
        self.ws().send_reply(&self.at(after), shown.act(act), plan, EPOCH)
    }
}

/// T126. Tombolnya hanya untuk yang tampil di pesannya. Yang ditolak tidak meninggalkan run dan tidak memakai tombolnya.
#[test]
fn a_button_sends_only_what_its_message_shows() {
    let (mut room, task, shown) = Room::with_a_draft();
    assert!(shown.text.contains("Balasan untuk Tim Gudang di Obrolan") && shown.text.contains(REPLY));
    let flows = room.studio.count("workflow_runs");
    for actions in [
        vec![reply("Tim Gudang", "Stoknya 40 kg. Transfer dulu.")],
        vec![reply("Tim Gudang 2", REPLY)],
        vec![reply("Tim Gudang", REPLY), reply("Tim Gudang", REPLY)],
        vec![read()],
    ] {
        let plan = room.plan_for(&task, actions);
        assert_eq!(denied(room.press_send(&shown, Act::SendReply, &plan, 6)), Denied::StepChanged);
    }
    let plan = room.plan_for(&task, vec![reply("Tim Gudang", REPLY)]);
    assert_eq!(denied(room.press_send(&shown, Act::DropReply, &plan, 6)), Denied::PlanChanged);
    assert_eq!((room.studio.count("workflow_runs"), room.studio.count("chat_replies")), (flows, 0));

    let run = room.press_send(&shown, Act::SendReply, &plan, 7).unwrap();
    assert_eq!(room.ws().ordered_flows().unwrap(), std::slice::from_ref(&run));
    assert!(matches!(room.press_send(&shown, Act::SendReply, &plan, 8), Err(StoreError::Missing)));
    room.approve_by_order(&run, 8);
    let step = room.permit(9).expect("langkahnya siap").expect("lolos semua gerbang");
    assert_eq!(step.scope().step.action, reply("Tim Gudang", REPLY));
}

/// Tekanan yang tidak sempat dikerjakan dalam lima menit, atau yang izinnya berubah, tidak pernah berjalan belakangan.
#[test]
fn a_press_does_not_outlive_its_five_minutes_or_its_permission() {
    let press = || {
        let (mut room, task, shown) = Room::with_a_draft();
        let plan = room.plan_for(&task, vec![reply("Tim Gudang", REPLY)]);
        let run = room.press_send(&shown, Act::SendReply, &plan, 7).unwrap();
        (room, run)
    };
    let fate = |room: &Room, run: &str| {
        room.text(&format!(
            "SELECT status || ' ' || coalesce(error_code, '') FROM workflow_runs WHERE id = '{run}'"
        ))
    };
    let (room, run) = press();
    room.ws().expire_flows(T0 + 7 + 5 * MINUTE).unwrap();
    assert_eq!(fate(&room, &run), "pending_approval ");
    room.ws().expire_flows(T0 + 8 + 5 * MINUTE).unwrap();
    assert!(fate(&room, &run).ends_with(" approval_expired"), "{}", fate(&room, &run));

    let (mut room, run) = press();
    room.regrant(true, 8);
    room.ws().expire_flows(T0 + 9).unwrap();
    assert!(fate(&room, &run).ends_with(" approval_expired"), "{}", fate(&room, &run));
}

/// Pantauan yang selesai dikabarkan satu kali dengan nama aplikasinya. Baris yang cocok tidak pernah ikut, dan yang
/// dihentikan orangnya sendiri bukan kabar.
#[test]
fn a_watch_is_told_without_what_was_seen() {
    let room = Room::in_charge();
    let start = || {
        let id = new_id();
        let until = Until::Appears { texts: vec!["harga".into()] };
        let action = Action::ScreenRead { window: None };
        let vigil = Vigil { target: room.target.clone(), action, until, minutes: 60 };
        room.ws().start_vigil(&room.at(2), &id, &vigil, EPOCH, &HERE).unwrap();
        id
    };
    let (met, over, stopped) = (start(), start(), start());
    assert!(room.news(3).is_empty());
    room.sql(&format!("UPDATE vigils SET looks = 1, looked_at_ms = {} WHERE id = '{met}'", T0 + 3));
    room.ws().end_vigil(&met, VigilEnd::Met(SECRET), T0 + 4).unwrap();
    room.ws().end_vigil(&over, VigilEnd::Expired, T0 + 5).unwrap();
    room.ws().stop_vigil(&room.at(6), &stopped).unwrap();
    let told = room.news(7);
    let texts: Vec<_> = told.iter().map(|letter| letter.text.as_str()).collect();
    assert_eq!(texts.len(), 2, "{texts:?}");
    assert!(texts[0].contains("Pantauan di Obrolan terpenuhi"), "{texts:?}");
    assert!(texts[1].contains("waktunya habis"), "{texts:?}");
    assert!(told.iter().all(|letter| !letter.text.contains(SECRET) && letter.keys.is_empty()));
    assert!(
        !room.text("SELECT group_concat(report_redacted_json, ' ') FROM telegram_outbox").contains("45 ribu")
    );
    assert!(room.news(8).is_empty());
}
