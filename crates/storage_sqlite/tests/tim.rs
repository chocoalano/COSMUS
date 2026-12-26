//! Chat yang mengelola tim: izinnya, kabarnya, hasil dari aplikasi lain, persetujuan, pengiriman ke cloud, dan tugas
//! dari agen lain. AC-07, AC-18, AC-20, AC-23. T112 sampai T116.

mod common;

use common::{DAY, Studio, T0};
use cosmus_approval::{
    Action, App, ApprovedStep, Around, Control, ControlKind, Denied, Digest, Frame, Live, Lock, Plan,
    SeenApp, SeenElement, Session, Signer, Spot, Step, StepScope, Stop, Target, authorize,
};
use cosmus_domain::{
    automation::{ActionKey, Channel, FlowStatus, Platform, Risk},
    new_id,
    work::{Decision, Provider, Role, TaskStatus, Template},
};
use cosmus_storage_sqlite::{
    Actor, Button, Does, EgressRefusal, Finish, How, Limits, NewConnection, NewProof, NewReview, NewRole,
    RunRequest, SendEnd, StepEnd, StoreError, TaskDraft, Workspace,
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
    Control { kind, identifier: None, label: Some(label.into()), window: None }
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

    /// Tugas yang selesai dengan hasil ini.
    fn finished(&self, task: &str, result: &str, after: i64) -> String {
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
    assert_eq!(last.keys.len(), 1);
    assert!(room.news(4).is_empty(), "tidak dikirim dua kali");

    let accept = last.key(Does::Act(Act::AcceptResult));
    let stranger = room.studio.member("admin", "admin");
    let by = Actor { principal_id: &stranger.id, ..room.at(5) };
    assert!(room.ws().press(&by, accept).is_err());
    assert!(matches!(room.ws().press(&room.at(5), "tebakan"), Err(StoreError::Missing)));
    assert_eq!(room.ws().press(&room.at(5), accept).unwrap(), Act::AcceptResult);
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

    assert_eq!(room.ws().press(&room.at(63), held.key(Does::Act(Act::ShowResult))).unwrap(), Act::ShowResult);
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
            host: "api.contoh.test".into(),
            model: "model-uji".into(),
            results: 0,
            excerpts: 0,
            readings: 0,
            characters: 120,
            input_ceiling: 300,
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
    let job = room.ws().claim_cloud_run(&room.at(6)).unwrap().unwrap();
    assert_eq!(job.run_id, run);
    room.ws().dispatch_cloud_call(&room.at(7), &run, digest).unwrap();
}

#[test]
fn a_chat_that_lost_its_say_sends_nothing() {
    let offer = Offer::new();
    let (room, digest) = (&offer.room, offer.question.digest.as_str());
    let (send, _) = offer.asked(2);
    let run = offer.start(digest, &send, 3).unwrap();
    room.ws().claim_cloud_run(&room.at(4)).unwrap().unwrap();
    room.ws().forbid_team(&room.at(5), &room.chat()).unwrap();
    let refused = room.ws().dispatch_cloud_call(&room.at(6), &run, digest);
    assert!(matches!(refused, Err(StoreError::Egress(EgressRefusal::NotApproved))), "{refused:?}");

    let offer = Offer::new();
    let (_, decline) = offer.asked(2);
    assert_eq!(offer.room.ws().press(&offer.room.at(3), &decline).unwrap(), Act::DeclineCloud);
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
    let refused = room.ws().create_report(&due[0], ("Rangkum.", agent), Some(&how), T0 + 3);
    assert_eq!(denied(refused), Denied::PresenceRequired);
    assert_eq!((room.studio.count("flow_reports"), room.studio.count("task_runs")), (0, 0));
    room.ws().create_report(&due[0], ("Rangkum.", agent), None, T0 + 4).unwrap();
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
    assert!(texts.iter().any(|text| text.starts_with("Nara · ") && text.contains("dari Raka")), "{texts:?}");
    assert!(texts.iter().any(|text| text.starts_with("Sari · ") && text.contains("dari Raka")), "{texts:?}");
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
    assert_eq!(room.ws().accept_and_delegate(&room.at(4), &review).unwrap(), 1);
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
