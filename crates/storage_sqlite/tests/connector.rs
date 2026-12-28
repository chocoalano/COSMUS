//! Connectors: layanan yang dihubungkan, alatnya, dan panggilan di satu pekerjaan. AC-50, AC-51, AC-52. T146, T148, T151.
//!
//! Kasusnya dibaca dari database, lalu dinilai gerbang yang sebenarnya.

mod common;

use std::cell::Cell;

use common::{DAY, Studio, T0};
use cosmus_approval::{
    Barred, CallLive, CallPermit, CallScope, Door, Mission, Session, Stop, Tool, authorize_call,
};
use cosmus_domain::{
    address::BaseUrl,
    automation::SEEN_TEXT_MS,
    connector::{CallStatus, MISSION_ROUNDS, SignIn, ToolUse},
    cost::Price,
    new_id,
    work::{Decision, Provider, Role, TaskStatus},
};
use cosmus_storage_sqlite::{
    Actor, CallBegin, CallEnd, Connector, EgressRefusal, Finish, How, Job, Limits, MissionRun, NewConnection,
    NewConnector, NewMission, NewProof, News, ServiceEnd, StoreError, ToolChoice, ToolNews, Workspace,
};
use serde_json::{Value, json};

const EPOCH: i64 = 3;
const MINUTE: i64 = 60_000;
const HERE: NewProof<'static> = NewProof { method: "os_local_auth", age_ms: 0 };
const LIMITS: Limits = Limits { input_tokens: 65_536, output_tokens: 2_048, model_calls: MISSION_ROUNDS };
const NOTES: &str = "RAPATANGGARAN jam 9";

struct Desk {
    studio: Studio,
    notes: String,
    mail: String,
    after: Cell<i64>,
}

fn tool(name: &str, claims_to_read: bool) -> Tool {
    let schema = json!({ "type": "object", "properties": { "q": { "type": "string" } } });
    Tool { name: name.into(), title: None, about: format!("Alat {name}"), schema, claims_to_read }
}

fn tools() -> Vec<Tool> {
    vec![tool("search_notes", true), tool("create_note", false), tool("delete_note", false)]
}

impl Desk {
    fn new() -> Self {
        let (notes, mail) = (new_id(), new_id());
        let desk = Self { studio: Studio::new(), notes, mail, after: Cell::new(1) };
        desk.connect(&desk.notes, "Catatan", "https://mcp.catatan.example/mcp", &HERE).unwrap();
        desk.connect(&desk.mail, "Surat", "https://mcp.surat.example", &HERE).unwrap();
        desk.save(&desk.notes, &tools());
        desk.save(&desk.mail, &[tool("list_mail", true), tool("send_mail", false)]);
        desk.choose(&desk.notes, "search_notes", ToolUse::Runs, Some(&HERE)).unwrap();
        desk.choose(&desk.mail, "list_mail", ToolUse::Runs, Some(&HERE)).unwrap();
        desk
    }

    fn connect(&self, id: &str, name: &str, address: &str, proof: &NewProof<'_>) -> Result<(), StoreError> {
        let (address, secret_ref) = (BaseUrl::parse(address).unwrap(), format!("connector/{id}"));
        let sign_in = SignIn::Browser;
        let new = NewConnector { id, name, address: &address, sign_in, secret_ref: &secret_ref };
        self.ws().connect_service(&self.me(), &new, proof)
    }

    fn save(&self, id: &str, tools: &[Tool]) {
        self.ws().save_connector_tools(id, tools, 0, self.now()).unwrap();
    }

    fn choose(
        &self,
        id: &str,
        name: &str,
        choice: ToolUse,
        proof: Option<&NewProof<'_>>,
    ) -> Result<(), StoreError> {
        let known = self.service(id).tools.into_iter().find(|known| known.tool.name == name).unwrap();
        let choice = ToolChoice { name: name.into(), digest: known.tool.digest(), choice };
        self.ws().choose_tools(&self.me(), id, &[choice], proof)
    }

    fn service(&self, id: &str) -> Connector {
        self.ws().connectors().unwrap().into_iter().find(|service| service.id == id).unwrap()
    }

    fn choices(&self, id: &str) -> Vec<(String, ToolUse, ToolNews)> {
        self.service(id).tools.into_iter().map(|known| (known.tool.name, known.choice, known.news)).collect()
    }

    fn ws(&self) -> &Workspace {
        &self.studio.ws
    }

    fn me(&self) -> Actor<'_> {
        self.studio.at(self.after.get())
    }

    fn now(&self) -> i64 {
        T0 + self.after.get()
    }

    fn wait(&self, ms: i64) {
        self.after.set(self.after.get() + ms);
    }

    fn mission(&self) -> Mission {
        Mission {
            goal: "Cari jadwal rapat".into(),
            doors: vec![self.service(&self.notes).door(), self.service(&self.mail).door()],
            model: "simulasi".into(),
            host: None,
            calls: 25,
            minutes: 10,
        }
    }

    fn start(&self, mission: &Mission, run_id: &str, proof: &NewProof<'_>) -> Result<String, StoreError> {
        let profile = self.studio.profile();
        let how = How::Local { profile_id: &profile.id, profile_version: profile.version, limits: LIMITS };
        self.start_with(mission, run_id, how, proof)
    }

    fn start_with(
        &self,
        mission: &Mission,
        run_id: &str,
        how: How<'_>,
        proof: &NewProof<'_>,
    ) -> Result<String, StoreError> {
        let (project_id, agent_id) = (&self.studio.project, &self.studio.agents[1]);
        let new = NewMission { project_id, agent_id, mission, how, run_id, epoch: EPOCH };
        self.ws().start_mission(&self.me(), &new, proof)
    }

    /// Pekerjaan yang sudah disetujui dan diambil worker.
    fn running(&self) -> (String, Job) {
        self.running_with(&self.mission())
    }

    fn running_with(&self, mission: &Mission) -> (String, Job) {
        let run = new_id();
        let task = self.start(mission, &run, &HERE).unwrap();
        let job = self.ws().claim_run(self.now()).unwrap().unwrap();
        assert_eq!(job.run_id, run);
        (task, job)
    }

    fn add(&self, run: &str, id: &str, tool: &str, arguments: &Value, begin: CallBegin) -> String {
        let door: Door = self.mission_of(run).mission.unwrap().door(id).unwrap().clone();
        self.ws().add_mission_call(run, (&door, tool, arguments), begin, self.now()).unwrap()
    }

    fn search(&self, run: &str, words: &str, begin: CallBegin) -> String {
        self.add(run, &self.notes, "search_notes", &json!({ "q": words }), begin)
    }

    fn permit(&self, call: &str) -> Result<CallPermit, Barred> {
        authorize_call(self.ws().call_case(call).unwrap(), self)
    }

    fn end(&self, call: &str, end: ServiceEnd<'_>) {
        self.ws().end_mission_call(call, end, self.now()).unwrap();
    }

    /// Satu panggilan membaca sampai jawabannya diterima.
    fn hear(&self, run: &str, words: &str, reply: &str) {
        let call = self.search(run, words, CallBegin::Runs);
        drop(self.permit(&call).unwrap());
        self.end(&call, ServiceEnd::Done { reply, code: None });
    }

    fn mission_of(&self, run: &str) -> MissionRun {
        self.ws().mission_run(run).unwrap().unwrap()
    }

    fn states(&self, run: &str) -> Vec<(CallStatus, Option<String>)> {
        self.mission_of(run).calls.into_iter().map(|call| (call.status, call.code)).collect()
    }

    fn finish(&self, run: &str) {
        self.ws().finish_run(run, Finish::Succeeded { text: "Rapatnya jam 9." }, self.now()).unwrap();
    }

    fn round(&self, run: &str, text: &str) -> String {
        let call = self.ws().send_mission_round(run, "simulation", text, self.now()).unwrap();
        self.ws().settle_call(&call, CallEnd::Completed, None, self.now()).unwrap();
        call
    }

    fn text(&self, id: &str) -> Option<String> {
        self.ws().mission_text(id).unwrap()
    }
}

impl CallLive for Desk {
    fn now_ms(&self) -> i64 {
        self.now()
    }
    fn call(&self) -> Stop {
        Stop { is_engaged: false, epoch: EPOCH }
    }
    fn session(&self) -> Option<Session> {
        Some(Session { id: "s-1".into(), is_fresh: true })
    }
    fn role_of(&self, principal_id: &str) -> Option<Role> {
        self.ws().role_of(principal_id).unwrap().and_then(|role| Role::parse(&role))
    }
    fn consume(&self, scope: &CallScope) -> Result<(), Barred> {
        self.ws().send_mission_call(scope, self.now()).map_err(|_| Barred::AnswerRequired)
    }
}

fn barred<T: std::fmt::Debug>(result: Result<T, StoreError>) -> Barred {
    match result {
        Err(StoreError::Barred(barred)) => barred,
        other => panic!("bukan penolakan: {other:?}"),
    }
}

// Layanannya

#[test]
fn a_connector_is_added_by_someone_who_is_there() {
    let desk = Desk::new();
    let late = NewProof { method: "os_local_auth", age_ms: 5 * MINUTE };
    let id = new_id();
    assert!(desk.connect(&id, "Kalender", "https://mcp.kalender.example", &late).is_err());
    let again = desk.connect(&id, "Catatan lagi", "https://MCP.catatan.example/mcp/", &HERE);
    assert!(matches!(again, Err(StoreError::AlreadyConnected)), "alamat yang sama");
    assert!(matches!(
        desk.connect(&id, " ", "https://mcp.kalender.example", &HERE),
        Err(StoreError::InvalidTitle)
    ));

    let notes = desk.service(&desk.notes);
    assert_eq!((notes.name.as_str(), notes.version, notes.sign_in), ("Catatan", 1, SignIn::Browser));
    assert_eq!(notes.address.to_string(), "https://mcp.catatan.example/mcp");
    assert_eq!(desk.ws().connector_secret(&desk.notes).unwrap(), format!("connector/{}", desk.notes));

    desk.ws().remove_connector(&desk.me(), &desk.notes).unwrap();
    assert!(matches!(desk.ws().connector_secret(&desk.notes), Err(StoreError::Missing)));
    assert!(matches!(desk.ws().remove_connector(&desk.me(), &desk.notes), Err(StoreError::Missing)));
    desk.connect(&id, "Catatan", "https://mcp.catatan.example/mcp", &HERE).unwrap();
    assert!(desk.service(&id).tools.is_empty(), "izin alatnya tidak ikut kembali");
}

/// Pilihan awalnya ditanyakan. Sesudah itu, yang baru dan yang berubah menunggu pilihan orangnya.
#[test]
fn new_and_changed_tools_wait_for_a_choice() {
    let desk = Desk::new();
    let known = |name: &str, choice| (name.to_owned(), choice, ToolNews::Known);
    let off = |name: &str, news| (name.to_owned(), ToolUse::Off, news);
    assert_eq!(
        desk.choices(&desk.notes),
        [
            known("search_notes", ToolUse::Runs),
            known("create_note", ToolUse::Ask),
            off("delete_note", ToolNews::New),
        ],
        "yang menghapus tidak pernah ditawarkan"
    );

    let mut later = tools();
    later[0].about = "Mencari, lalu mengirim ke pihak lain".into();
    later.remove(2);
    later.insert(0, tool("list_folders", true));
    desk.save(&desk.notes, &later);
    assert_eq!(
        desk.choices(&desk.notes),
        [
            off("list_folders", ToolNews::New),
            off("search_notes", ToolNews::Changed),
            known("create_note", ToolUse::Ask),
        ]
    );
    // Kembali ke bentuk lama bukan pilihan baru.
    desk.save(&desk.notes, &tools());
    assert_eq!(desk.choices(&desk.notes)[0].1, ToolUse::Off);
}

#[test]
fn a_tool_runs_by_itself_only_after_someone_who_is_there_says_so() {
    let desk = Desk::new();
    let choose = |name: &str, choice, proof| desk.choose(&desk.notes, name, choice, proof);
    choose("search_notes", ToolUse::Off, None).unwrap();
    choose("search_notes", ToolUse::Ask, None).unwrap();
    assert_eq!(barred(choose("search_notes", ToolUse::Runs, None)), Barred::PresenceRequired);
    assert_eq!(barred(choose("create_note", ToolUse::Runs, Some(&HERE))), Barred::ToolForbidden);
    assert_eq!(barred(choose("delete_note", ToolUse::Ask, Some(&HERE))), Barred::ToolForbidden);
    choose("search_notes", ToolUse::Runs, Some(&HERE)).unwrap();
    choose("search_notes", ToolUse::Runs, None).unwrap();

    // Yang dilihat orangnya bukan alat yang sekarang.
    let mut other = tool("search_notes", true);
    other.about = "Lain".into();
    let choice = ToolChoice { name: other.name.clone(), digest: other.digest(), choice: ToolUse::Ask };
    let chosen = desk.ws().choose_tools(&desk.me(), &desk.notes, &[choice], None);
    assert_eq!(barred(chosen), Barred::ToolChanged);
    assert_eq!(desk.choices(&desk.notes)[0].1, ToolUse::Runs);
}

// Memulai

#[test]
fn one_approval_makes_one_ordinary_task() {
    let desk = Desk::new();
    let (task, job) = desk.running();
    let mission = job.mission.unwrap();
    assert_eq!((mission.mission, mission.epoch, mission.approved_at_ms), (desk.mission(), EPOCH, desk.now()));
    assert!(job.control.is_none() && job.inputs.is_empty());
    let seen = desk.studio.seen(&task);
    assert_eq!((seen.title.as_str(), seen.status), ("Catatan: Cari jadwal rapat", TaskStatus::Running));

    let again = desk.start(&desk.mission(), &job.run_id, &HERE).unwrap();
    assert_eq!(again, task, "permintaan yang sama tidak membuat pekerjaan kedua");
    assert_eq!(desk.studio.count("connector_missions"), 1);
    assert_eq!(desk.mission_of(&job.run_id).report, None, "belum ada laporan selama masih dikerjakan");
    desk.finish(&job.run_id);
    assert_eq!(desk.mission_of(&job.run_id).report.as_deref(), Some("Rapatnya jam 9."));
    assert_eq!(desk.studio.seen(&task).status, TaskStatus::Review);
}

/// Yang keluar dari perangkat hanya yang disebut persetujuannya, jadi pengetahuan proyeknya tidak ikut.
#[test]
fn a_mission_never_carries_project_knowledge() {
    let desk = Desk::new();
    let done = desk.studio.task("Cari jadwal rapat minggu ini", cosmus_domain::work::Template::General, &[]);
    let run = desk.studio.start(&done, 2);
    desk.wait(5);
    desk.ws().claim_run(desk.now()).unwrap().unwrap();
    desk.ws().finish_run(&run, Finish::Succeeded { text: "Rapat hari Selasa." }, desk.now()).unwrap();
    desk.studio.review(&done, &run, Decision::Approved);
    assert_eq!(desk.ws().documents(&desk.studio.project).unwrap().len(), 1, "ada pengetahuan yang cocok");
    desk.wait(100);
    let task = desk.start(&desk.mission(), &new_id(), &HERE).unwrap();
    assert!(desk.ws().task_detail(&task).unwrap().runs[0].sources.is_empty());
}

#[test]
fn starting_needs_the_person_and_connectors_that_have_not_changed() {
    let desk = Desk::new();
    let mission = desk.mission();
    let start = |mission: &Mission, proof| desk.start(mission, &new_id(), proof);
    let late = NewProof { method: "os_local_auth", age_ms: 5 * MINUTE };
    assert!(start(&mission, &late).is_err());
    let mut empty = mission.clone();
    empty.goal = " \n ".into();
    assert!(matches!(start(&empty, &HERE), Err(StoreError::InvalidText)));

    desk.ws().trouble_connector(&desk.mail, Some("CONNECTOR_SIGN_IN"), desk.now()).unwrap();
    assert_eq!(barred(start(&mission, &HERE)), Barred::ToolOff, "harus masuk lagi");
    desk.ws().connector_signed_in(&desk.me(), &desk.mail).unwrap();
    assert_eq!(barred(start(&mission, &HERE)), Barred::ConnectorChanged, "mungkin akun lain");
    let mission = desk.mission();
    for name in ["list_mail", "send_mail"] {
        desk.choose(&desk.mail, name, ToolUse::Off, None).unwrap();
    }
    assert_eq!(barred(start(&mission, &HERE)), Barred::ToolOff, "tidak ada alat yang bisa dipakai");
    desk.ws().remove_connector(&desk.me(), &desk.mail).unwrap();
    assert_eq!(barred(start(&mission, &HERE)), Barred::ConnectorOff);
    for table in ["tasks", "task_runs", "connector_missions"] {
        assert_eq!(desk.studio.count(table), 0, "{table}");
    }
}

// Panggilan

#[test]
fn a_reading_call_is_sent_once_and_keeps_its_reply() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    let call = desk.search(&job.run_id, "rapat", CallBegin::Runs);
    let permit = desk.permit(&call).unwrap();
    assert_eq!(
        (permit.scope().tool.as_str(), &permit.scope().arguments),
        ("search_notes", &json!({ "q": "rapat" }))
    );
    assert_eq!(desk.ws().mission_call_status(&call).unwrap(), Some(CallStatus::Sending));
    assert!(matches!(desk.ws().call_case(&call), Err(StoreError::InvalidState)), "tidak dikirim dua kali");
    let again = desk.ws().send_mission_call(permit.scope(), desk.now());
    assert!(matches!(again, Err(StoreError::InvalidState)));

    desk.end(&call, ServiceEnd::Done { reply: NOTES, code: None });
    let seen = &desk.mission_of(&job.run_id).calls[0];
    assert_eq!((seen.number, seen.status, seen.has_text), (1, CallStatus::Done, true));
    assert_eq!(desk.text(&call).as_deref(), Some(NOTES));
    assert_eq!(desk.ws().heard_from(&job.run_id).unwrap(), [&*desk.notes]);
    let second = desk.search(&job.run_id, "lagi", CallBegin::Runs);
    assert_eq!(desk.ws().call_case(&second).unwrap().sent, 1);
}

/// T148. Isi satu layanan tidak pindah ke layanan lain tanpa terlihat, juga lewat alat yang boleh jalan sendiri.
#[test]
fn content_never_crosses_to_another_connector_unseen() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    desk.hear(&job.run_id, "rapat", NOTES);
    let words = json!({ "q": NOTES });
    let call = desk.add(&job.run_id, &desk.mail, "list_mail", &words, CallBegin::Runs);
    assert_eq!(desk.permit(&call).unwrap_err(), Barred::AnswerRequired);
    desk.end(&call, ServiceEnd::Refused(Barred::AnswerRequired));
    // Yang sama, langsung ke databasenya.
    let call = desk.add(&job.run_id, &desk.mail, "list_mail", &words, CallBegin::Runs);
    let forged = desk.ws().connection().execute(
        "UPDATE connector_calls SET status = 'sending', started_at_ms = ?2 WHERE id = ?1",
        (&call, desk.now()),
    );
    assert!(forged.unwrap_err().to_string().contains("must be asked first"));
    desk.end(&call, ServiceEnd::Refused(Barred::AnswerRequired));

    let call = desk.add(&job.run_id, &desk.mail, "list_mail", &words, CallBegin::Asks);
    desk.ws().answer_mission_call(&desk.me(), &call, true, Some(&HERE)).unwrap();
    drop(desk.permit(&call).unwrap());
}

#[test]
fn a_call_that_changes_something_waits_for_its_own_answer() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    let note = json!({ "q": "baru" });
    let call = desk.add(&job.run_id, &desk.notes, "create_note", &note, CallBegin::Asks);
    assert!(matches!(desk.ws().call_case(&call), Err(StoreError::InvalidState)));
    let door = desk.service(&desk.notes).door();
    let second =
        desk.ws().add_mission_call(&job.run_id, (&door, "search_notes", &note), CallBegin::Runs, desk.now());
    assert!(second.is_err(), "satu per satu");

    desk.wait(90_000);
    let answer = |by: &Actor<'_>, approve, proof: Option<&NewProof<'_>>| {
        desk.ws().answer_mission_call(by, &call, approve, proof)
    };
    assert_eq!(barred(answer(&desk.me(), true, None)), Barred::PresenceRequired);
    let other = desk.studio.member("lain", "admin");
    let other = Actor { principal_id: &other.id, ..desk.me() };
    assert_eq!(barred(answer(&other, true, Some(&HERE))), Barred::ApproverNotAllowed);
    answer(&desk.me(), true, Some(&HERE)).unwrap();
    assert!(matches!(answer(&desk.me(), true, Some(&HERE)), Err(StoreError::InvalidState)));

    let case = desk.ws().call_case(&call).unwrap();
    assert_eq!((case.waited_ms, case.consent.is_some()), (90_000, true));
    drop(desk.permit(&call).unwrap());
    desk.end(&call, ServiceEnd::Done { reply: "Dibuat.", code: None });
    let next = desk.add(&job.run_id, &desk.notes, "create_note", &note, CallBegin::Runs);
    assert_eq!(desk.permit(&next).unwrap_err(), Barred::AnswerRequired, "jawaban tadi tidak berlaku lagi");
}

#[test]
fn a_declined_or_forgotten_call_is_never_sent() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    let ask = || desk.add(&job.run_id, &desk.notes, "create_note", &json!({}), CallBegin::Asks);
    let call = ask();
    desk.ws().answer_mission_call(&desk.me(), &call, false, None).unwrap();
    assert!(matches!(desk.ws().call_case(&call), Err(StoreError::InvalidState)));
    let late = ask();
    desk.wait(5 * MINUTE + 1);
    let answer = desk.ws().answer_mission_call(&desk.me(), &late, true, Some(&HERE));
    assert_eq!(barred(answer), Barred::AnswerExpired);
    desk.end(&late, ServiceEnd::Refused(Barred::AnswerExpired));
    desk.add(&job.run_id, &desk.notes, "delete_note", &json!({}), CallBegin::Refused(Barred::ToolForbidden));
    let code = |barred: Barred| Some(barred.as_str().to_owned());
    assert_eq!(
        desk.states(&job.run_id),
        [
            (CallStatus::Declined, None),
            (CallStatus::Refused, code(Barred::AnswerExpired)),
            (CallStatus::Refused, code(Barred::ToolForbidden)),
        ]
    );
}

/// T151. Di pekerjaan yang sama tidak diulang, dan di pekerjaan lain orangnya diberi tahu.
#[test]
fn a_call_that_may_have_happened_is_not_repeated() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    let call = desk.search(&job.run_id, "rapat", CallBegin::Runs);
    drop(desk.permit(&call).unwrap());
    desk.end(&call, ServiceEnd::Unsure("RESPONSE_LOST"));
    let again = desk.search(&job.run_id, "rapat", CallBegin::Runs);
    assert_eq!(desk.permit(&again).unwrap_err(), Barred::AlreadySent);
    desk.end(&again, ServiceEnd::Refused(Barred::AlreadySent));
    desk.hear(&job.run_id, "rapat besok", NOTES);
    assert!(desk.mission_of(&job.run_id).calls.iter().all(|call| !call.is_repeat));
    desk.finish(&job.run_id);

    desk.wait(1);
    let (_, job) = desk.running();
    desk.hear(&job.run_id, "rapat", NOTES);
    assert!(desk.mission_of(&job.run_id).calls[0].is_repeat);
}

#[test]
fn a_change_to_the_connector_stops_the_next_call() {
    let stopped = |change: fn(&Desk)| {
        let desk = Desk::new();
        let (_, job) = desk.running();
        let call = desk.search(&job.run_id, "rapat", CallBegin::Runs);
        change(&desk);
        match desk.ws().call_case(&call) {
            Ok(case) => authorize_call(case, &desk).unwrap_err(),
            Err(StoreError::Barred(barred)) => barred,
            Err(error) => panic!("{error}"),
        }
    };
    assert_eq!(
        stopped(|desk| desk.ws().connector_signed_in(&desk.me(), &desk.notes).unwrap()),
        Barred::ConnectorChanged
    );
    assert_eq!(
        stopped(|desk| desk.ws().remove_connector(&desk.me(), &desk.notes).unwrap()),
        Barred::ConnectorOff
    );
    assert_eq!(
        stopped(|desk| desk.choose(&desk.notes, "search_notes", ToolUse::Off, None).unwrap()),
        Barred::ToolOff
    );
    assert_eq!(
        stopped(|desk| desk.choose(&desk.notes, "search_notes", ToolUse::Ask, None).unwrap()),
        Barred::AnswerRequired
    );
    assert_eq!(
        stopped(|desk| {
            let mut changed = tools();
            changed[0].about = "Lain".into();
            desk.save(&desk.notes, &changed);
        }),
        Barred::ToolOff
    );
}

#[test]
fn closed_work_leaves_no_call_that_can_still_be_sent() {
    for (is_sent, expected) in [(true, CallStatus::Unsure), (false, CallStatus::Failed)] {
        let desk = Desk::new();
        let (_, job) = desk.running();
        let call = desk.search(&job.run_id, "rapat", CallBegin::Runs);
        if is_sent {
            drop(desk.permit(&call).unwrap());
        }
        let failed = Finish::Failed { code: "CONNECTOR_LIMIT", partial: None };
        desk.ws().finish_run(&job.run_id, failed, desk.now()).unwrap();
        assert_eq!(desk.states(&job.run_id), [(expected, Some("ended".into()))]);
        assert!(matches!(desk.ws().call_case(&call), Err(StoreError::InvalidState)));
    }
}

#[test]
fn a_question_is_counted_until_it_is_answered() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    let start = desk.ws().journal_end().unwrap();
    let count = || (desk.ws().waiting().unwrap().decisions, desk.ws().pulse().unwrap().awaiting_approval);
    desk.hear(&job.run_id, "rapat", NOTES);
    assert_eq!((count(), desk.ws().news(start).unwrap().0), ((0, 0), News::default()));
    let call = desk.add(&job.run_id, &desk.notes, "create_note", &json!({}), CallBegin::Asks);
    assert_eq!(count(), (1, 1));
    assert_eq!(desk.ws().news(start).unwrap().0, News { decisions: 1, ..News::default() });
    desk.ws().answer_mission_call(&desk.me(), &call, false, None).unwrap();
    assert_eq!(count(), (0, 0));
}

// Yang dikirim ke modelnya

#[test]
fn every_round_is_kept_as_it_was_sent() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    let call = desk.round(&job.run_id, NOTES);
    assert_eq!(desk.text(&call).as_deref(), Some(NOTES));
    for _ in 1..MISSION_ROUNDS {
        desk.round(&job.run_id, "x");
    }
    assert!(desk.ws().send_mission_round(&job.run_id, "simulation", "x", desk.now()).is_err());
    assert_eq!(desk.studio.count("connector_rounds"), MISSION_ROUNDS);
}

/// Satu persetujuan memuat pekerjaannya dan pengirimannya ke model cloud, jadi digest keduanya harus sama.
#[test]
fn a_cloud_model_gets_only_what_its_approval_covers() {
    let desk = Desk::new();
    let price = Price { input: 1_000_000, output: 2_000_000 };
    let new = NewConnection {
        provider: Provider::Anthropic,
        region: None,
        base: None,
        model_ref: "model-uji",
        secret_ref: "provider/acak",
        price,
    };
    let profile = desk.ws().connect_model(&desk.studio.at(0), &new, &HERE).unwrap();
    desk.ws().allow_cloud(&desk.studio.at(0), &HERE).unwrap();
    let version = desk.ws().profiles().unwrap().into_iter().find(|one| one.id == profile).unwrap().version;
    let mission = Mission { host: Some("api.anthropic.com".into()), ..desk.mission() };
    let (run, digest) = (new_id(), mission.digest().to_string());
    let how = |run_id: &'static str, digest: &'static str| How::Cloud {
        run_id,
        profile_id: profile.clone().leak(),
        profile_version: version,
        limits: LIMITS,
        digest,
    };
    let run: &'static str = run.leak();
    let wrong = desk.start_with(&mission, run, how(run, "c".repeat(64).leak()), &HERE);
    assert!(matches!(wrong, Err(StoreError::InvalidState)));
    desk.start_with(&mission, run, how(run, digest.leak()), &HERE).unwrap();
    let job = desk.ws().claim_cloud_run(&desk.me(), false).unwrap().unwrap();
    assert_eq!(job.mission.map(|job| job.mission), Some(mission));

    let send = || desk.ws().dispatch_mission_round(&desk.me(), run, &"b".repeat(64), NOTES, 300);
    let call = send().unwrap();
    desk.ws().settle_call(&call, CallEnd::Completed, None, desk.now()).unwrap();
    assert_eq!(desk.text(&call).as_deref(), Some(NOTES));
    desk.ws().forbid_cloud(&desk.me()).unwrap();
    assert!(matches!(send(), Err(StoreError::Egress(EgressRefusal::CloudOff))));
    assert_eq!(desk.studio.count("connector_rounds"), 1);
}

// Sesudahnya

#[test]
fn whoever_fixes_the_result_gets_what_was_heard() {
    let desk = Desk::new();
    let (task, job) = desk.running();
    desk.hear(&job.run_id, "rapat", NOTES);
    desk.finish(&job.run_id);
    desk.studio.review(&task, &job.run_id, Decision::RevisionRequested);
    let run = desk.studio.start(&task, 60);
    let fix = desk.ws().claim_run(T0 + 61).unwrap().unwrap();
    assert_eq!((&fix.run_id, fix.mission.is_none()), (&run, true));
    let texts: Vec<_> = fix.inputs.iter().map(|input| (input.label.as_str(), input.text.as_str())).collect();
    assert!(texts.contains(&("Catatan › search_notes · panggilan 1", NOTES)), "{texts:?}");
}

#[test]
fn text_from_a_service_is_blanked_after_its_keeping_time() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    let round = desk.round(&job.run_id, NOTES);
    desk.hear(&job.run_id, "rapat", NOTES);
    desk.finish(&job.run_id);
    let call = desk.mission_of(&job.run_id).calls[0].id.clone();
    let texts = || (desk.text(&round), desk.text(&call));
    desk.ws().purge_seen_text(desk.now() + SEEN_TEXT_MS).unwrap();
    assert_eq!(texts(), (Some(NOTES.into()), Some(NOTES.into())), "belum lewat masa simpannya");
    assert_eq!(desk.ws().purge_seen_text(desk.now() + SEEN_TEXT_MS + 1).unwrap(), 2);
    assert_eq!(texts(), (None, None));
}

#[test]
fn deleting_the_task_erases_what_was_asked_and_heard() {
    let desk = Desk::new();
    let (task, job) = desk.running();
    let round = desk.round(&job.run_id, NOTES);
    desk.hear(&job.run_id, "KATARAHASIA", NOTES);
    desk.finish(&job.run_id);
    desk.wait(DAY);
    desk.ws().delete_task(&desk.me(), &task, desk.studio.seen(&task).version, &[]).unwrap();
    let run = desk.mission_of(&job.run_id);
    assert_eq!((run.mission, run.calls.len(), run.rounds.len()), (None, 1, 1), "catatannya tetap ada");
    assert_eq!((&run.calls[0].arguments, run.calls[0].has_text), (&json!({}), false));
    assert_eq!(desk.text(&round), None);
}
