//! Run otomasi dari izin aplikasi sampai efeknya tercatat. AC-17, AC-18, AC-21, AC-32, AC-34, AC-36.
//!
//! Kasusnya dibaca dari database, lalu dinilai dua belas gerbang yang sebenarnya. Yang ditiru hanya keadaan OS.

mod common;

use std::cell::{Cell, RefCell};

use common::{Studio, T0};
use cosmus_approval::{
    Action, App, ApprovedStep, Around, Control, ControlKind, Denied, Document, Expect, Frame, Live, Lock,
    Mark, Plan, PlanError, SeenApp, SeenElement, Session, Shortcut, Signer, Spot, Step, StepScope, Stop,
    Stroke, Target, authorize,
};
use cosmus_domain::{
    automation::{
        Act, ActionKey, Author, FlowStatus, Origin, Platform, Purpose, READ_CHARS, Risk, StepStatus,
        WorkflowState,
    },
    new_id,
    work::Role,
};
use cosmus_storage_sqlite::{Actor, Ask, Flow, NewProof, StepEnd, StoreError, Verdict, Workspace};

const DEFINITION: &str = r#"{"schema":1}"#;
const EPOCH: i64 = 3;
const SECRET: &str = "NILAI-RAHASIA";
const HERE: NewProof<'static> = NewProof { method: "os_local_auth", age_ms: 0 };
const MINUTE: i64 = 60_000;
const DAY: i64 = 24 * 60 * MINUTE;

fn app(id: &str) -> App {
    App { platform: Platform::MacOs, id: id.into(), signer: Signer::Team("ABCDE12345".into()) }
}

fn control(kind: ControlKind, label: &str) -> Control {
    Control { kind, identifier: None, label: Some(label.into()), window: None, origin: None }
}

fn read() -> Action {
    Action::Read { control: control(ControlKind::TextArea, "Isi") }
}

fn write() -> Action {
    Action::SetText { control: control(ControlKind::TextField, "Judul"), value: SECRET.into() }
}

fn send() -> Action {
    let expect = Expect { control: control(ControlKind::Text, "Status"), text: "Terkirim".into() };
    Action::Invoke { control: control(ControlKind::Button, "Kirim"), expect: Some(expect) }
}

/// Studio dengan satu aplikasi yang diizinkan dan satu workflow aktif.
struct Room {
    studio: Studio,
    target: Target,
    workflow: String,
    version: String,
    /// Waktu sekarang, dalam milidetik sesudah T0.
    after: Cell<i64>,
    stop: Cell<Stop>,
    failed: RefCell<Option<StoreError>>,
}

impl Room {
    fn new() -> Self {
        Self::on("com.contoh.editor", ActionKey::PLANNABLE)
    }

    fn on(app_id: &str, allowed: &[ActionKey]) -> Self {
        let studio = Studio::new();
        let app = app(app_id);
        let id = studio.ws.add_target(&studio.at(0), &app, "Editor kerja").unwrap();
        studio.ws.enable_target(&studio.at(0), &id, 1, allowed, &HERE).unwrap();
        let target = Target { id, name: "Editor kerja".into(), app, grant_version: 2 };
        let ws = &studio.ws;
        let workflow = ws.create_workflow(&studio.at(0), &studio.project, "Isi laporan", &new_id()).unwrap();
        let version = ws.save_workflow_version(&studio.at(0), &workflow, 1, DEFINITION).unwrap();
        ws.activate_workflow(&studio.at(0), &workflow, 2, &version).unwrap();
        Self {
            studio,
            target,
            workflow,
            version,
            after: Cell::new(1),
            stop: Cell::new(Stop { is_engaged: false, epoch: EPOCH }),
            failed: RefCell::default(),
        }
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

    fn plan(&self, actions: &[Action]) -> Plan {
        let step = |action: &Action| Step {
            target: self.target.clone(),
            action: action.clone(),
            wait_s: None,
            taken: None,
        };
        let steps = actions.iter().map(step).collect();
        let digest = cosmus_approval::Digest::of_text(DEFINITION).to_string();
        Plan { version_id: self.version.clone(), definition_digest: digest, steps, part: None }
    }

    fn request(&self, actions: &[Action]) -> String {
        self.request_at(actions, EPOCH)
    }

    fn request_at(&self, actions: &[Action], epoch: i64) -> String {
        self.ws().request_flow(&self.me(), &self.plan(actions), epoch, &new_id()).unwrap()
    }

    fn flow(&self, id: &str) -> Flow {
        self.ws().flows(50).unwrap().into_iter().find(|flow| flow.id == id).unwrap()
    }

    fn state(&self, id: &str) -> (FlowStatus, Vec<StepStatus>, Option<String>) {
        let flow = self.flow(id);
        (flow.status, flow.steps.iter().map(|step| step.status).collect(), flow.code)
    }

    fn ask(&self, run: &str) -> Ask {
        self.ws().ask_approval(&self.me(), run).unwrap()
    }

    fn decide(&self, ask: &Ask, approve: bool, proof: Option<NewProof<'_>>) -> Result<(), StoreError> {
        let verdict = Verdict {
            approval_id: &ask.id,
            plan_digest: ask.plan_digest,
            scope_digest: ask.scope_digest,
            approve,
        };
        self.ws().decide(&self.me(), &verdict, proof.as_ref())
    }

    /// Menyetujui yang sedang ditunggu, dengan bukti kehadiran bila diminta.
    fn approve(&self, run: &str) {
        let ask = self.ask(run);
        self.decide(&ask, true, ask.proof.is_some().then_some(HERE)).unwrap();
    }

    /// Yang dilakukan pelaksana sampai tepat sebelum efeknya.
    fn permit(&self) -> Option<Result<ApprovedStep, Denied>> {
        let case = self.ws().flow_case().unwrap()?;
        Some(authorize(case, self))
    }

    /// Melewatkan satu langkah sampai terverifikasi.
    fn run_step(&self, text: Option<&str>) {
        let permit = self.permit().unwrap().unwrap();
        self.settle(&permit, StepEnd::Verified { read: text });
    }

    fn settle(&self, permit: &ApprovedStep, end: StepEnd<'_>) {
        self.ws().settle_step(&permit.scope().step_run_id, end, self.now()).unwrap();
    }

    fn sql(&self, sql: &str) {
        self.ws().connection().execute_batch(sql).unwrap();
    }

    fn number(&self, sql: &str) -> i64 {
        self.ws().connection().query_row(sql, [], |row| row.get(0)).unwrap()
    }
}

impl Live for Room {
    fn now_ms(&self) -> i64 {
        self.now()
    }
    fn stop(&self) -> Stop {
        self.stop.get()
    }
    fn call(&self) -> Stop {
        self.stop.get()
    }
    fn session(&self) -> Option<Session> {
        Some(Session { id: "s-1".into(), is_fresh: true })
    }
    fn lock(&self) -> Lock {
        Lock { is_os_interactive: true, is_app_unlocked: true }
    }
    fn role_of(&self, principal_id: &str) -> Option<Role> {
        self.ws().role_of(principal_id).unwrap().and_then(|role| Role::parse(&role))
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
        let label = action.control().and_then(|control| control.label.clone());
        let around = Some(Around { frame: Frame::Window, texts: vec!["Laporan".into()] });
        Some(SeenElement {
            matches: 1,
            is_secret: false,
            can_do: true,
            label,
            window: None,
            around,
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
        self.ws().dispatch_step(scope, self.now()).map_err(|error| {
            self.failed.replace(Some(error));
            Denied::ApprovalRequired
        })
    }
}

fn denied<T: std::fmt::Debug>(result: Result<T, StoreError>) -> Denied {
    match result {
        Err(StoreError::Denied(denied)) => denied,
        other => panic!("bukan penolakan otomasi: {other:?}"),
    }
}

// Izin aplikasi

#[test]
fn an_app_is_off_until_a_present_person_allows_it() {
    let studio = Studio::new();
    let (ws, me) = (&studio.ws, studio.at(1));
    let id = ws.add_target(&me, &app("com.contoh.editor"), "Editor").unwrap();
    assert_eq!(ws.add_target(&me, &app("com.contoh.editor"), "Editor").unwrap(), id);
    let seen = &ws.targets().unwrap()[0];
    assert_eq!((seen.is_enabled, seen.version, seen.allowed.as_slice()), (false, 1, &[][..]));

    let late = NewProof { method: "os_local_auth", age_ms: 5 * MINUTE };
    let actions = [ActionKey::Read, ActionKey::SetText];
    assert_eq!(denied(ws.enable_target(&me, &id, 1, &actions, &late)), Denied::PresenceRequired);
    assert!(matches!(ws.enable_target(&me, &id, 9, &actions, &HERE), Err(StoreError::VersionConflict)));
    for none in [&[][..], &[ActionKey::RunModel]] {
        assert!(matches!(ws.enable_target(&me, &id, 1, none, &HERE), Err(StoreError::InvalidState)));
    }
    assert!(!ws.targets().unwrap()[0].is_enabled);

    ws.enable_target(&me, &id, 1, &actions, &HERE).unwrap();
    let seen = &ws.targets().unwrap()[0];
    assert_eq!((seen.is_enabled, seen.version, seen.allowed.as_slice()), (true, 2, &actions[..]));
    ws.disable_target(&me, &id, 2).unwrap();
    let seen = &ws.targets().unwrap()[0];
    assert_eq!((seen.is_enabled, seen.version), (false, 3));
}

#[test]
fn an_app_that_must_never_be_controlled_is_not_even_stored() {
    let studio = Studio::new();
    let (ws, me) = (&studio.ws, studio.at(1));
    for id in ["com.apple.Terminal", "id.cosmus.desktop", "com.apple.finder", "com.1password.1password"] {
        assert_eq!(denied(ws.add_target(&me, &app(id), "Aman")), Denied::TargetBlocked, "{id}");
    }
    assert!(matches!(ws.add_target(&me, &app("a b"), "Aman"), Err(StoreError::Plan(PlanError::BadApp))));
    assert!(matches!(ws.add_target(&me, &app("com.contoh"), "a\u{202E}b"), Err(StoreError::InvalidTitle)));
    assert_eq!(studio.count("automation_targets"), 0);

    let browser = ws.add_target(&me, &app("com.apple.Safari"), "Safari").unwrap();
    for key in ActionKey::PLANNABLE.iter().filter(|key| !ActionKey::IN_BROWSER.contains(key)) {
        let asked = [ActionKey::Read, *key];
        assert_eq!(
            denied(ws.enable_target(&me, &browser, 1, &asked, &HERE)),
            Denied::TargetBlocked,
            "{key:?}"
        );
    }
    ws.enable_target(&me, &browser, 1, ActionKey::IN_BROWSER, &HERE).unwrap();
    // Sebaliknya, hanya browser yang bisa diizinkan membuka alamat.
    let editor = ws.add_target(&me, &app("com.contoh.editor"), "Editor").unwrap();
    let asked = [ActionKey::Read, ActionKey::OpenUrl];
    assert_eq!(denied(ws.enable_target(&me, &editor, 1, &asked, &HERE)), Denied::TargetBlocked);
    let model = [ActionKey::Read, ActionKey::RunModel];
    assert!(matches!(ws.enable_target(&me, &editor, 1, &model, &HERE), Err(StoreError::InvalidState)));
}

/// T153: alamatnya terikat pada persetujuannya, dan disimpan sebagai pembukaan aplikasi.
#[test]
fn an_address_is_stored_and_asked_for_as_an_opening() {
    let room = Room::on("com.apple.Safari", ActionKey::IN_BROWSER);
    let open = Action::OpenUrl { address: "https://toko.contoh.id/pesanan".into() };
    let run = room.request(std::slice::from_ref(&open));
    let saved: (String, String, String) = room
        .ws()
        .connection()
        .query_row("SELECT action_key, risk, parameters_digest FROM workflow_step_runs", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    assert_eq!(saved, ("app.launch".into(), "external_send".into(), open.digest().to_string()));
    assert_eq!(room.flow(&run).plan.steps[0].action, open);
    room.approve(&run);
    assert!(room.permit().is_none(), "langkahnya masih ditanyakan sendiri");
    assert_eq!(room.ask(&run).ordinal, Some(1));
}

/// T141 sampai T145: tiap aksi baru melewati persetujuan yang sama, dan yang disimpan tetap terikat pada isinya.
#[test]
fn every_new_action_is_stored_asked_for_and_proven_like_the_others() {
    let field = || control(ControlKind::TextField, "Judul");
    let mark = |text: &str| Mark { text: text.into(), window: None };
    let file = Document { path: "/Users/ani/Laporan.pdf".into(), bytes: 7, sha256: "a".repeat(64) };
    let known = [
        (
            Action::Select { control: control(ControlKind::PopUp, "Kurir"), choice: "Kilat".into() },
            "ui.set_text",
            "ui_write",
        ),
        (
            Action::Menu { window: None, path: vec!["Berkas".into(), "Cetak".into()], expect: None },
            "ui.invoke",
            "external_send",
        ),
        (Action::Key { control: field(), stroke: Stroke::Tab, expect: None }, "ui.invoke", "ui_write"),
        (Action::Key { control: field(), stroke: Stroke::Enter, expect: None }, "ui.invoke", "external_send"),
        (Action::Shortcut { window: None, shortcut: Shortcut::Save, expect: None }, "ui.invoke", "ui_write"),
        (Action::OpenFile { file }, "app.launch", "external_send"),
        (
            Action::ScreenDrag { from: mark("Kartu"), to: mark("Selesai"), expect: None },
            "ui.invoke",
            "external_send",
        ),
    ];
    for (action, key, risk) in known {
        let surface = if action.is_on_screen() { "screen" } else { "ui" };
        let room = Room::new();
        let run = room.request(std::slice::from_ref(&action));
        let saved = |column: &str| {
            let sql = format!("SELECT {column} FROM workflow_step_runs");
            room.ws().connection().query_row(&sql, [], |row| row.get::<_, String>(0)).unwrap()
        };
        assert_eq!(
            (&*saved("action_key"), &*saved("risk"), &*saved("surface")),
            (key, risk, surface),
            "{action:?}"
        );
        assert_eq!(saved("parameters_digest"), action.digest().to_string());
        assert_eq!(room.flow(&run).plan.steps[0].action, action, "yang tepat dibaca kembali dari rencananya");
        room.approve(&run);
        // Persetujuan rencananya belum cukup. Langkahnya masih ditanyakan sendiri.
        assert!(room.permit().is_none(), "{action:?}");
        let ask = room.ask(&run);
        assert_eq!(ask.ordinal, Some(1));
    }
}

/// Aplikasi dengan ID yang sama dari pengembang lain bukan aplikasi yang diizinkan tadi.
#[test]
fn a_new_signer_turns_the_app_off_again() {
    let room = Room::new();
    let other = App { signer: Signer::Team("ZZZZZ99999".into()), ..room.target.app.clone() };
    assert_eq!(room.ws().add_target(&room.me(), &other, "Editor kerja").unwrap(), room.target.id);
    let seen = &room.ws().targets().unwrap()[0];
    assert_eq!((seen.is_enabled, seen.version, &seen.app), (false, 3, &other));
}

// Workflow

#[test]
fn only_the_reviewed_active_version_can_be_requested() {
    let room = Room::new();
    let (ws, me) = (room.ws(), room.me());
    let request = |plan: &Plan| ws.request_flow(&me, plan, EPOCH, &new_id());
    let second = ws.save_workflow_version(&me, &room.workflow, 3, r#"{"schema":2}"#).unwrap();
    let seen = &ws.workflows().unwrap()[0];
    assert_eq!((seen.version, seen.state), (4, WorkflowState::Active));
    assert_eq!(seen.active.as_ref().unwrap().id, room.version, "versi baru belum dipakai sebelum ditinjau");
    assert_eq!(seen.latest.as_ref().unwrap().id, second);
    let latest = seen.latest.as_ref().unwrap();
    assert!(!latest.is_reviewed);
    assert_eq!((latest.author, latest.by.as_str()), (Some(Author::User), "pemilik"));

    let plan = room.plan(&[read()]);
    let digest = cosmus_approval::Digest::of_text(r#"{"schema":2}"#).to_string();
    let ahead = Plan { version_id: second.clone(), definition_digest: digest, ..plan.clone() };
    assert_eq!(denied(request(&ahead)), Denied::PlanChanged);
    let forged = Plan { definition_digest: "0".repeat(64), ..plan.clone() };
    assert_eq!(denied(request(&forged)), Denied::PlanChanged);
    request(&plan).unwrap();

    assert!(matches!(
        ws.activate_workflow(&me, &room.workflow, 3, &second),
        Err(StoreError::VersionConflict)
    ));
    assert!(matches!(ws.activate_workflow(&me, &room.workflow, 4, "lain"), Err(StoreError::Missing)));
    ws.activate_workflow(&me, &room.workflow, 4, &second).unwrap();
    assert_eq!(denied(request(&plan)), Denied::PlanChanged);
    request(&ahead).unwrap();
    ws.set_workflow_state(&me, &room.workflow, 5, WorkflowState::Archived).unwrap();
    assert_eq!(denied(request(&ahead)), Denied::PlanChanged);
}

/// Persetujuan hangus ketika versinya berubah, termasuk untuk run yang sedang menunggu di tengah jalan.
#[test]
fn a_new_version_ends_the_runs_of_the_old_one() {
    let room = Room::new();
    let (waiting, started) = (room.request(&[read()]), room.request(&[read(), write()]));
    room.approve(&started);
    room.run_step(Some("isi"));
    let me = room.me();
    let second = room.ws().save_workflow_version(&me, &room.workflow, 3, r#"{"schema":2}"#).unwrap();
    assert_eq!(room.flow(&waiting).status, FlowStatus::PendingApproval, "draf belum mengubah apa pun");
    room.ws().activate_workflow(&me, &room.workflow, 4, &second).unwrap();
    for run in [&waiting, &started] {
        let (status, _, code) = room.state(run);
        assert_eq!((status, code.as_deref()), (FlowStatus::Blocked, Some("plan_changed")));
    }
}

#[test]
fn turning_a_workflow_off_or_archiving_it_ends_its_runs() {
    for state in [WorkflowState::Draft, WorkflowState::Archived] {
        let room = Room::new();
        let (waiting, started) = (room.request(&[read()]), room.request(&[read(), write()]));
        room.approve(&started);
        room.run_step(Some("isi"));
        room.ws().set_workflow_state(&room.me(), &room.workflow, 3, state).unwrap();
        for run in [&waiting, &started] {
            let (status, _, code) = room.state(run);
            assert_eq!((status, code.as_deref()), (FlowStatus::Blocked, Some("plan_changed")), "{state:?}");
        }
        assert!(room.permit().is_none());
    }
}

#[test]
fn a_run_is_refused_unless_every_target_is_allowed_exactly_as_planned() {
    let room = Room::new();
    let plan = room.plan(&[read(), write()]);
    let with = |change: &dyn Fn(&mut Target)| {
        let mut plan = plan.clone();
        plan.steps.iter_mut().for_each(|step| change(&mut step.target));
        denied(room.ws().request_flow(&room.me(), &plan, EPOCH, &new_id()))
    };
    assert_eq!(with(&|target| target.id = "milik-workspace-lain".into()), Denied::TargetDisabled);
    assert_eq!(with(&|target| target.grant_version = 1), Denied::TargetChanged);
    assert_eq!(with(&|target| target.app = app("com.contoh.lain")), Denied::TargetChanged);
    assert_eq!(with(&|target| target.name = "Kalkulator".into()), Denied::TargetChanged);

    room.ws().enable_target(&room.me(), &room.target.id, 2, &[ActionKey::Read], &HERE).unwrap();
    assert_eq!(with(&|target| target.grant_version = 3), Denied::TargetDisabled, "mengisi tidak diizinkan");
    room.ws().disable_target(&room.me(), &room.target.id, 3).unwrap();
    assert_eq!(with(&|target| target.grant_version = 4), Denied::TargetDisabled);
    assert_eq!(room.studio.count("workflow_runs"), 0);
}

// Persetujuan

#[test]
fn a_run_waits_without_an_approval_until_someone_opens_it() {
    let room = Room::new();
    let key = new_id();
    let plan = room.plan(&[read(), write(), send()]);
    let run = room.ws().request_flow(&room.me(), &plan, EPOCH, &key).unwrap();
    assert_eq!(room.ws().request_flow(&room.me(), &plan, EPOCH, &key).unwrap(), run, "permintaan yang sama");
    assert!(matches!(
        room.ws().request_flow(&room.me(), &room.plan(&[read()]), EPOCH, &key),
        Err(StoreError::RequestConflict)
    ));
    assert_eq!(room.studio.count("approval_requests"), 0);
    assert!(room.permit().is_none());
    let flow = room.flow(&run);
    assert_eq!(
        (flow.status, flow.risk, flow.plan == plan),
        (FlowStatus::PendingApproval, Risk::ExternalSend, true)
    );
    assert_eq!((flow.title.as_str(), flow.requested_by.as_deref()), ("Isi laporan", Some("pemilik")));
    assert_eq!(flow.origin, Origin::Desktop);

    let ask = room.ask(&run);
    assert_eq!((ask.ordinal, ask.risk, ask.plan == plan), (None, Risk::ExternalSend, true));
    assert_eq!((ask.plan_digest, ask.scope_digest), (plan.digest(), plan.digest()));
    assert_eq!(ask.expires_at_ms, room.now() + 5 * MINUTE);
    assert_eq!(ask.proof, Some(Act::on(Purpose::AutomationRun, &run)));

    // Sheet yang dibuka lagi menggantikan yang lama.
    let again = room.ask(&run);
    assert_eq!(denied(room.decide(&ask, true, Some(HERE))), Denied::ApprovalRequired);
    room.decide(&again, true, Some(HERE)).unwrap();
    assert_eq!(room.flow(&run).status, FlowStatus::Queued);
}

#[test]
fn the_whole_run_needs_one_answer_for_the_plan_and_one_for_each_write() {
    let room = Room::new();
    let run = room.request(&[read(), write(), write(), send()]);
    room.approve(&run);
    room.run_step(Some("isi yang dibaca"));
    assert_eq!(room.flow(&run).steps[0].read.as_deref(), Some("isi yang dibaca"));

    for ordinal in [2, 3] {
        assert!(room.permit().is_none(), "langkah tulis menunggu orangnya");
        assert_eq!(room.flow(&run).status, FlowStatus::PendingApproval);
        room.wait(MINUTE);
        let ask = room.ask(&run);
        assert_eq!((ask.ordinal, ask.risk, &ask.proof), (Some(ordinal), Risk::UiWrite, &None));
        room.decide(&ask, true, None).unwrap();
        assert_eq!(room.flow(&run).status, FlowStatus::Queued);
        room.run_step(None);
    }
    let ask = room.ask(&run);
    assert_eq!(ask.proof, Some(Act::on(Purpose::ExternalSend, &ask.id)), "mengirim selalu butuh bukti baru");
    assert_eq!(denied(room.decide(&ask, true, None)), Denied::PresenceRequired);
    room.decide(&ask, true, Some(HERE)).unwrap();
    room.run_step(None);

    let (status, steps, code) = room.state(&run);
    assert_eq!((status, code), (FlowStatus::Succeeded, None));
    assert_eq!(steps, [StepStatus::Verified; 4]);
    assert!(room.permit().is_none());
    assert_eq!(room.number("SELECT count(*) FROM approval_requests WHERE state = 'consumed'"), 4);
}

/// Bukti kehadiran untuk run yang sama berlaku lima menit, dan tidak dipakai saat hampir habis.
#[test]
fn an_old_proof_is_asked_for_again() {
    let room = Room::new();
    let run = room.request(&[write(), write()]);
    room.approve(&run);
    room.wait(4 * MINUTE + 29_000);
    assert_eq!(room.ask(&run).proof, None);
    room.wait(1_000);
    let ask = room.ask(&run);
    assert_eq!(ask.proof, Some(Act::on(Purpose::AutomationRun, &run)));
    assert_eq!(denied(room.decide(&ask, true, None)), Denied::PresenceRequired);
    let late = NewProof { method: "os_local_auth", age_ms: 5 * MINUTE };
    assert_eq!(denied(room.decide(&ask, true, Some(late))), Denied::PresenceRequired);
    room.decide(&ask, true, Some(HERE)).unwrap();
    room.run_step(None);
}

#[test]
fn an_answer_counts_only_for_what_was_shown_in_the_same_session_in_time() {
    let room = Room::new();
    let run = room.request(&[write()]);
    let other = room.plan(&[read()]).digest();
    let mut ask = room.ask(&run);
    ask.plan_digest = other;
    assert_eq!(denied(room.decide(&ask, true, Some(HERE))), Denied::PlanChanged);
    let mut ask = room.ask(&run);
    ask.scope_digest = other;
    assert_eq!(denied(room.decide(&ask, true, Some(HERE))), Denied::StepChanged);

    let ask = room.ask(&run);
    let verdict = Verdict {
        approval_id: &ask.id,
        plan_digest: ask.plan_digest,
        scope_digest: ask.scope_digest,
        approve: true,
    };
    let elsewhere = Actor { session_id: "s-2", ..room.me() };
    assert_eq!(denied(room.ws().decide(&elsewhere, &verdict, Some(&HERE))), Denied::SessionChanged);

    room.wait(5 * MINUTE);
    assert_eq!(denied(room.decide(&ask, true, Some(HERE))), Denied::ApprovalExpired);
    assert_eq!(room.number("SELECT count(*) FROM approval_decisions"), 0);
    assert_eq!(room.number("SELECT count(*) FROM presence_proofs WHERE purpose = 'automation_run'"), 0);
    assert_eq!(room.flow(&run).status, FlowStatus::PendingApproval);
    room.approve(&run);
}

#[test]
fn a_rejected_plan_or_step_ends_the_run() {
    let room = Room::new();
    let run = room.request(&[write()]);
    room.decide(&room.ask(&run), false, None).unwrap();
    let ended = (FlowStatus::Cancelled, vec![StepStatus::Cancelled], Some("rejected".to_owned()));
    assert_eq!(room.state(&run), ended);

    let run = room.request(&[write(), write()]);
    room.approve(&run);
    room.approve(&run);
    room.run_step(None);
    room.decide(&room.ask(&run), false, None).unwrap();
    let (status, steps, _) = room.state(&run);
    assert_eq!((status, steps), (FlowStatus::Cancelled, vec![StepStatus::Verified, StepStatus::Cancelled]));
    assert!(matches!(room.ws().ask_approval(&room.me(), &run), Err(StoreError::InvalidState)));
}

#[test]
fn only_one_run_can_be_started_at_a_time() {
    let room = Room::new();
    let (first, second) = (room.request(&[read()]), room.request(&[read()]));
    room.approve(&first);
    let ask = room.ask(&second);
    assert_eq!(denied(room.decide(&ask, true, None)), Denied::RunActive);
    assert_eq!(room.flow(&second).status, FlowStatus::PendingApproval, "ia tetap boleh disetujui nanti");
    room.run_step(None);
    room.approve(&second);
}

/// Izin yang berubah setelah run diajukan membuat rencananya tidak bisa disetujui lagi.
#[test]
fn a_changed_grant_ends_the_run_when_it_is_approved() {
    let room = Room::new();
    let run = room.request(&[read()]);
    let ask = room.ask(&run);
    room.ws().disable_target(&room.me(), &room.target.id, 2).unwrap();
    assert_eq!(denied(room.decide(&ask, true, None)), Denied::TargetDisabled);
    let (status, steps, code) = room.state(&run);
    assert_eq!((status, code.as_deref()), (FlowStatus::Blocked, Some("target_disabled")));
    assert_eq!(steps, [StepStatus::Blocked]);
}

// Pelaksanaan

#[test]
fn an_approval_is_used_once_even_when_the_step_is_sent_twice() {
    let room = Room::new();
    let run = room.request(&[write()]);
    room.approve(&run);
    room.approve(&run);
    let case = room.ws().flow_case().unwrap().unwrap();
    let permit = authorize(case.clone(), &room).unwrap();
    assert_eq!(authorize(case, &room).unwrap_err(), Denied::ApprovalRequired);
    assert!(matches!(room.failed.take(), Some(StoreError::InvalidState)));
    assert!(room.permit().is_none(), "langkah yang sudah dikirim tidak ditawarkan lagi");
    assert_eq!(room.flow(&run).status, FlowStatus::Running);
    room.settle(&permit, StepEnd::Verified { read: None });
    assert_eq!(room.flow(&run).status, FlowStatus::Succeeded);
}

/// Gerbang membaca persetujuan yang masih berlaku, lalu persetujuan itu dicabut sebelum sempat dipakai.
#[test]
fn an_approval_revoked_between_the_gates_and_the_effect_sends_nothing() {
    let room = Room::new();
    let run = room.request(&[write()]);
    room.approve(&run);
    room.approve(&run);
    let case = room.ws().flow_case().unwrap().unwrap();
    room.sql("UPDATE approval_requests SET state = 'revoked' WHERE step_run_id IS NOT NULL");
    assert_eq!(authorize(case, &room).unwrap_err(), Denied::ApprovalRequired);
    assert!(matches!(room.failed.take(), Some(StoreError::InvalidState)));
    assert_eq!(room.flow(&run).steps[0].status, StepStatus::Ready, "tidak pernah dikirim");
}

#[test]
fn a_step_that_failed_or_is_uncertain_stops_the_run() {
    let cases = [
        (
            StepEnd::Failed { code: "not_done" },
            FlowStatus::Failed,
            [StepStatus::Failed, StepStatus::Cancelled],
        ),
        (
            StepEnd::Uncertain { code: "uncertain" },
            FlowStatus::NeedsConfirmation,
            [StepStatus::NeedsConfirmation, StepStatus::Blocked],
        ),
    ];
    for (end, status, ends) in cases {
        let room = Room::new();
        let run = room.request(&[write(), write()]);
        room.approve(&run);
        room.approve(&run);
        let permit = room.permit().unwrap().unwrap();
        room.settle(&permit, end);
        let (seen, steps, code) = room.state(&run);
        assert_eq!((seen, steps), (status, ends.to_vec()));
        assert!(code.is_some());
        assert!(room.permit().is_none());
        let again =
            room.ws().settle_step(&permit.scope().step_run_id, StepEnd::Failed { code: "x" }, room.now());
        assert_eq!(again.is_ok(), status == FlowStatus::NeedsConfirmation, "hasil yang pasti tidak ditimpa");
    }
}

/// AC-21. Berhenti di setiap titik: tidak ada langkah baru, dan yang sudah dikirim tidak disebut batal.
#[test]
fn a_stop_at_any_point_leaves_nothing_that_can_still_run() {
    for point in 0..=6 {
        let room = Room::new();
        let run = room.request(&[read(), write()]);
        let mut in_flight = None;
        if point >= 1 {
            room.approve(&run);
        }
        if point >= 2 {
            in_flight = Some(room.permit().unwrap().unwrap());
        }
        if point >= 3 {
            room.settle(&in_flight.take().unwrap(), StepEnd::Verified { read: None });
        }
        let ask = (point >= 4).then(|| room.ask(&run));
        if point >= 5 {
            room.decide(ask.as_ref().unwrap(), true, None).unwrap();
        }
        if point >= 6 {
            in_flight = Some(room.permit().unwrap().unwrap());
        }

        assert_eq!(
            room.ws().halt_flows(EPOCH, 1, room.now()).unwrap(),
            0,
            "epoch yang sama tidak dihentikan"
        );
        assert_eq!(room.ws().halt_flows(EPOCH + 1, EPOCH + 1, room.now()).unwrap(), 1);
        room.stop.set(Stop { is_engaged: false, epoch: EPOCH + 1 });
        let (status, steps, code) = room.state(&run);
        assert_eq!(code.as_deref(), Some("stopped"), "titik {point}");
        assert!(room.permit().is_none());
        assert!(matches!(room.ws().ask_approval(&room.me(), &run), Err(StoreError::InvalidState)));
        if let Some(ask) = &ask {
            assert_eq!(denied(room.decide(ask, true, Some(HERE))), Denied::ApprovalRequired);
        }
        assert_eq!(
            room.number("SELECT count(*) FROM approval_requests WHERE state IN ('pending','approved')"),
            0
        );
        assert!(steps.iter().all(|step| !step.is_untried() && *step != StepStatus::Dispatching));
        let Some(permit) = in_flight else {
            assert_eq!(status, FlowStatus::Blocked, "titik {point}");
            continue;
        };
        assert_eq!(status, FlowStatus::NeedsConfirmation, "titik {point}");
        // Pelaksananya baru selesai sesudah penghentian, dan hasilnya tetap dicatat.
        room.settle(&permit, StepEnd::Verified { read: None });
        let expected = if point == 6 { FlowStatus::Succeeded } else { FlowStatus::Blocked };
        assert_eq!(room.flow(&run).status, expected, "titik {point}");
        assert!(room.permit().is_none());
    }
}

/// Proses mati tepat setelah langkah dikirim. Sesudahnya tidak ada yang tahu apakah efeknya terjadi.
#[test]
fn a_crash_after_dispatch_is_never_sent_again() {
    let mut room = Room::new();
    let run = room.request(&[write(), write()]);
    let waiting = room.request(&[read()]);
    room.approve(&run);
    room.approve(&run);
    drop(room.permit().unwrap().unwrap());

    room.studio.reopen();
    assert_eq!(room.ws().recover_flows(EPOCH, room.now()).unwrap(), 1);
    let (status, steps, code) = room.state(&run);
    assert_eq!(status, FlowStatus::NeedsConfirmation);
    assert_eq!(steps, [StepStatus::NeedsConfirmation, StepStatus::Blocked]);
    assert_eq!(code.as_deref(), Some("restarted"));
    assert!(room.permit().is_none());
    assert_eq!(
        room.flow(&waiting).status,
        FlowStatus::PendingApproval,
        "yang belum disetujui tetap menunggu"
    );
    assert_eq!(room.ws().recover_flows(EPOCH, room.now()).unwrap(), 0);
    room.approve(&waiting);
}

#[test]
fn a_person_settles_what_the_computer_could_not_confirm() {
    for (happened, status, step) in
        [(true, FlowStatus::Blocked, StepStatus::Verified), (false, FlowStatus::Failed, StepStatus::Failed)]
    {
        let room = Room::new();
        let run = room.request(&[write(), read()]);
        assert!(matches!(room.ws().resolve_step(&room.me(), &run, happened), Err(StoreError::InvalidState)));
        room.approve(&run);
        room.approve(&run);
        let permit = room.permit().unwrap().unwrap();
        room.settle(&permit, StepEnd::Uncertain { code: "uncertain" });
        room.ws().resolve_step(&room.me(), &run, happened).unwrap();
        assert_eq!((room.flow(&run).status, room.flow(&run).steps[0].status), (status, step));
        assert!(room.permit().is_none(), "sisanya tidak ikut berjalan");
        assert!(matches!(room.ws().resolve_step(&room.me(), &run, happened), Err(StoreError::InvalidState)));
    }
    let room = Room::new();
    let run = room.request(&[write()]);
    room.approve(&run);
    room.approve(&run);
    room.settle(&room.permit().unwrap().unwrap(), StepEnd::Uncertain { code: "uncertain" });
    room.ws().resolve_step(&room.me(), &run, true).unwrap();
    assert_eq!(room.flow(&run).status, FlowStatus::Succeeded);

    // Yang dijawab adalah langkah yang tidak pasti, bukan langkah lain di run yang sama.
    let room = Room::new();
    let run = room.request(&[read(), write()]);
    room.approve(&run);
    room.run_step(Some("isi"));
    room.approve(&run);
    room.settle(&room.permit().unwrap().unwrap(), StepEnd::Uncertain { code: "uncertain" });
    room.ws().resolve_step(&room.me(), &run, false).unwrap();
    assert_eq!(room.state(&run).1, [StepStatus::Verified, StepStatus::Failed]);
}

/// Sepuluh menit itu waktu kerja. Orang yang lama menjawab tidak menghabiskannya, tetapi juga tidak ditunggu selamanya.
#[test]
fn a_run_works_ten_minutes_and_waits_seven_days() {
    let room = Room::new();
    let run = room.request(&[read(), read(), write()]);
    room.wait(60 * MINUTE);
    room.approve(&run);
    room.wait(6 * MINUTE);
    room.run_step(None);
    room.wait(4 * MINUTE);
    assert_eq!(room.ws().expire_flows(room.now()).unwrap(), 0);
    room.run_step(None);
    room.wait(DAY);
    assert_eq!(room.ws().expire_flows(room.now()).unwrap(), 0, "menunggu orang bukan waktu kerja");
    room.approve(&run);
    let case = room.ws().flow_case().unwrap().unwrap();
    assert_eq!((case.active_ms, case.active_since_ms), (10 * MINUTE, room.now()));
    room.wait(1);
    assert_eq!(
        room.permit().unwrap().unwrap_err(),
        Denied::BudgetExceeded,
        "waktunya habis sebelum menunggu"
    );
    assert_eq!(room.ws().expire_flows(room.now()).unwrap(), 1);
    let (status, _, code) = room.state(&run);
    assert_eq!((status, code.as_deref()), (FlowStatus::Blocked, Some("budget_exceeded")));

    let (asked, begun) = (room.request(&[read()]), room.request(&[write()]));
    room.approve(&begun);
    room.wait(7 * DAY);
    assert_eq!(room.ws().expire_flows(room.now()).unwrap(), 0);
    room.wait(1);
    assert_eq!(room.ws().expire_flows(room.now()).unwrap(), 2);
    for run in [&asked, &begun] {
        let (status, _, code) = room.state(run);
        assert_eq!((status, code.as_deref()), (FlowStatus::Blocked, Some("waited_too_long")));
    }
}

#[test]
fn a_refused_step_ends_the_run_at_once() {
    let room = Room::new();

    let run = room.request(&[read(), write()]);
    room.approve(&run);
    room.ws().block_flow(&run, Denied::ElementMissing, room.now()).unwrap();
    let (status, steps, code) = room.state(&run);
    assert_eq!((status, code.as_deref()), (FlowStatus::Blocked, Some("element_missing")));
    assert_eq!(steps, [StepStatus::Blocked, StepStatus::Cancelled]);
    assert_eq!(room.number("SELECT count(*) FROM audit_events WHERE outcome = 'denied'"), 1);
}

// Lanjutan

/// Langkah yang sudah terbukti selesai tidak pernah dijalankan lagi, dan sisanya membutuhkan persetujuan baru.
#[test]
fn a_run_goes_on_from_its_next_step_with_new_approvals() {
    let room = Room::new();
    let run = room.request(&[read(), write(), write(), read()]);
    let resume = |run: &str| room.ws().resume_flow(&room.me(), run, None, EPOCH, &new_id());
    assert!(matches!(resume(&run), Err(StoreError::InvalidState)), "yang belum selesai tidak dilanjutkan");
    room.approve(&run);
    room.run_step(Some("isi"));
    room.approve(&run);
    room.run_step(None);
    room.ws().cancel_flow(&room.me(), &run).unwrap();
    assert!(room.flow(&run).can_resume());

    let rest = resume(&run).unwrap();
    let flow = room.flow(&rest);
    assert_eq!((flow.status, flow.started_at_ms), (FlowStatus::PendingApproval, None));
    assert_eq!(flow.resumed_from.as_deref(), Some(run.as_str()));
    assert_eq!((flow.plan.steps.len(), flow.plan.number(1), flow.plan.total()), (2, 3, 4));
    assert_eq!(flow.plan.steps, room.flow(&run).plan.steps[2..]);
    assert!(room.permit().is_none(), "persetujuan lama tidak berlaku untuk lanjutannya");
    assert_eq!(room.flow(&run).next.as_deref(), Some(rest.as_str()));
    assert!(!room.flow(&run).can_resume());
    assert!(matches!(resume(&run), Err(StoreError::InvalidState)), "satu run hanya dilanjutkan sekali");
    assert_eq!(room.ws().first_flow(&rest).unwrap(), run);

    room.approve(&rest);
    room.approve(&rest);
    room.run_step(None);
    room.run_step(Some("akhir"));
    assert_eq!(room.flow(&rest).status, FlowStatus::Succeeded);
    assert!(!room.flow(&rest).can_resume());
    let numbers = "SELECT group_concat(number) FROM (SELECT number FROM workflow_step_runs s \
                   JOIN workflow_runs r ON r.id = s.workflow_run_id WHERE s.status = 'verified' ORDER BY r.rowid, s.ordinal)";
    let done: String = room.ws().connection().query_row(numbers, [], |row| row.get(0)).unwrap();
    assert_eq!(done, "1,2,3,4", "setiap langkah selesai tepat satu kali");
}

/// Proses mati sebelum aksi, sesudah aksi tetapi sebelum bukti, dan sesudah hasilnya terbukti.
#[test]
fn a_crash_at_any_point_neither_repeats_nor_skips_a_step() {
    // Sebelum aksi: langkahnya disetujui tetapi belum dikirim.
    let mut room = Room::new();
    let run = room.request(&[write(), read()]);
    room.approve(&run);
    room.approve(&run);
    room.studio.reopen();
    assert_eq!(room.ws().recover_flows(EPOCH, room.now()).unwrap(), 1);
    let (status, steps, code) = room.state(&run);
    assert_eq!((status, code.as_deref()), (FlowStatus::Blocked, Some("restarted")));
    assert_eq!(steps, [StepStatus::Blocked, StepStatus::Cancelled]);
    let next = room.flow(&run).next.expect("sisanya menunggu sebagai usulan");
    assert_eq!((room.flow(&next).status, room.flow(&next).plan.number(1)), (FlowStatus::PendingApproval, 1));
    assert!(room.permit().is_none());

    // Sesudah aksi, sebelum bukti: hanya orang yang bisa memastikannya.
    for (happened, from) in [(true, 2), (false, 1)] {
        let mut room = Room::new();
        let run = room.request(&[write(), read()]);
        room.approve(&run);
        room.approve(&run);
        drop(room.permit().unwrap().unwrap());
        room.studio.reopen();
        room.ws().recover_flows(EPOCH, room.now()).unwrap();
        let flow = room.flow(&run);
        assert_eq!((flow.status, flow.next.clone()), (FlowStatus::NeedsConfirmation, None));
        let resume = || room.ws().resume_flow(&room.me(), &run, None, EPOCH, &new_id());
        assert!(matches!(resume(), Err(StoreError::InvalidState)), "jawab dulu akibatnya");
        room.ws().resolve_step(&room.me(), &run, happened).unwrap();
        assert_eq!(room.flow(&resume().unwrap()).plan.number(1), from, "terjadi: {happened}");
    }

    // Sesudah hasilnya terbukti: lanjut dari langkah berikutnya.
    let mut room = Room::new();
    let run = room.request(&[write(), read()]);
    room.approve(&run);
    room.approve(&run);
    room.run_step(None);
    room.studio.reopen();
    room.ws().recover_flows(EPOCH, room.now()).unwrap();
    let next = room.flow(&run).next.unwrap();
    assert_eq!(room.flow(&next).plan.number(1), 2);
}

/// Aplikasi terkunci atau dibuka lagi: yang menunggu orang tetap menunggu, tetapi tanpa satu pun izin lama.
#[test]
fn a_pause_keeps_what_waits_for_a_person_and_no_permission() {
    let room = Room::new();
    let (proposal, begun) = (room.request(&[read()]), room.request(&[read(), write(), read()]));
    room.approve(&begun);
    room.run_step(Some("isi"));
    let ask = room.ask(&begun);
    let other = room.ask(&proposal);

    assert_eq!(room.ws().halt_flows(EPOCH + 1, 1, room.now()).unwrap(), 2);
    room.stop.set(Stop { is_engaged: false, epoch: EPOCH + 1 });
    for ask in [&ask, &other] {
        assert_eq!(denied(room.decide(ask, true, Some(HERE))), Denied::ApprovalRequired);
    }
    let (status, _, code) = room.state(&begun);
    assert_eq!((status, code.as_deref()), (FlowStatus::Blocked, Some("paused")));
    let next = room.flow(&begun).next.unwrap();
    assert_eq!((room.flow(&next).status, room.flow(&next).plan.number(1)), (FlowStatus::PendingApproval, 2));
    assert_eq!(
        room.number(
            "SELECT count(*) FROM audit_events WHERE action = 'flow.request' AND actor_kind = 'system'"
        ),
        1
    );
    assert!(room.permit().is_none());

    // Usulan yang belum pernah disetujui tetap sama dan bisa disetujui pada epoch yang baru.
    room.approve(&proposal);
    room.run_step(Some("isi"));
    assert_eq!(room.flow(&proposal).status, FlowStatus::Succeeded);
    assert_eq!(room.ws().halt_flows(EPOCH + 1, 1, room.now()).unwrap(), 0);

    // Orang yang menekan berhenti mengakhiri semuanya, juga bila aplikasinya kemudian terkunci.
    let second = room.request_at(&[read()], EPOCH + 1);
    assert_eq!(room.ws().halt_flows(EPOCH + 3, EPOCH + 2, room.now()).unwrap(), 2);
    for run in [&next, &second] {
        let (status, _, code) = room.state(run);
        assert_eq!((status, code.as_deref()), (FlowStatus::Blocked, Some("stopped")));
        assert_eq!(room.flow(run).next, None);
    }
}

/// Registry yang baru memulai epoch dari awal. Run dari epoch yang lebih tinggi tidak bisa dicocokkan lagi.
#[test]
fn a_run_from_a_later_epoch_is_ended() {
    let room = Room::new();
    let run = room.request(&[read()]);
    room.ws().halt_flows(1, 1, room.now()).unwrap();
    assert_eq!(room.state(&run).2.as_deref(), Some("stopped"));
}

#[test]
fn what_changed_meanwhile_is_not_proposed_again_by_itself() {
    let room = Room::new();
    let run = room.request(&[read(), write()]);
    room.approve(&run);
    room.run_step(Some("isi"));
    room.ws().disable_target(&room.me(), &room.target.id, 2).unwrap();
    room.ws().halt_flows(EPOCH + 1, 1, room.now()).unwrap();
    let flow = room.flow(&run);
    assert_eq!((flow.status, flow.next), (FlowStatus::Blocked, None));
    let resumed = room.ws().resume_flow(&room.me(), &run, None, EPOCH + 1, &new_id());
    assert_eq!(denied(resumed), Denied::TargetDisabled);

    // Izin yang diberikan lagi berlaku untuk lanjutannya, dan persetujuan barunya mengikat versi izin itu.
    room.ws().enable_target(&room.me(), &room.target.id, 3, ActionKey::PLANNABLE, &HERE).unwrap();
    let next = room.ws().resume_flow(&room.me(), &run, None, EPOCH + 1, &new_id()).unwrap();
    assert_eq!(room.flow(&next).plan.steps[0].target.grant_version, 4);

    let me = room.me();
    let second = room.ws().save_workflow_version(&me, &room.workflow, 3, r#"{"schema":2}"#).unwrap();
    room.ws().activate_workflow(&me, &room.workflow, 4, &second).unwrap();
    let resumed = room.ws().resume_flow(&room.me(), &next, None, EPOCH + 1, &new_id());
    assert_eq!(denied(resumed), Denied::PlanChanged, "versi lain bukan lanjutan dari run ini");
}

// Masa simpan

/// Yang dibaca dari aplikasi lain dihapus tujuh hari sesudah run-nya selesai. Hasil dan nomornya tetap ada.
#[test]
fn text_from_other_apps_is_removed_after_seven_days() {
    let room = Room::new();
    let run = room.request(&[read(), write()]);
    room.approve(&run);
    room.run_step(Some(SECRET));
    room.wait(8 * DAY);
    assert_eq!(room.ws().purge_seen_text(room.now()).unwrap(), 0, "run-nya belum selesai");
    room.ws().cancel_flow(&room.me(), &run).unwrap();
    room.wait(7 * DAY);
    assert_eq!(room.ws().purge_seen_text(room.now()).unwrap(), 0);
    assert_eq!(room.flow(&run).steps[0].read.as_deref(), Some(SECRET));
    room.wait(1);
    assert_eq!(room.ws().purge_seen_text(room.now()).unwrap(), 1);
    let step = &room.flow(&run).steps[0];
    assert_eq!((step.read.as_deref(), step.is_gone, step.status), (None, true, StepStatus::Verified));
    let left = format!("SELECT count(*) FROM workflow_step_runs WHERE evidence_json LIKE '%{SECRET}%'");
    assert_eq!(room.number(&left), 0);
    assert_eq!(room.ws().purge_seen_text(room.now()).unwrap(), 0);
}

/// Yang masih membutuhkan orang tidak terdorong keluar dari daftar oleh run yang lebih baru.
#[test]
fn runs_that_still_need_someone_come_first() {
    let room = Room::new();
    let unsure = room.request(&[write()]);
    room.approve(&unsure);
    room.approve(&unsure);
    room.settle(&room.permit().unwrap().unwrap(), StepEnd::Uncertain { code: "uncertain" });
    room.wait(1);
    let waiting = room.request(&[read()]);
    for _ in 0..3 {
        room.wait(1);
        let ended = room.request(&[read()]);
        room.ws().cancel_flow(&room.me(), &ended).unwrap();
    }
    let shown: Vec<_> = room.ws().flows(2).unwrap().into_iter().map(|flow| flow.id).collect();
    assert_eq!(shown, [waiting, unsure]);
}

#[test]
fn a_run_can_be_cancelled_before_and_between_its_steps() {
    let room = Room::new();
    for approvals in 0..=1 {
        let run = room.request(&[read(), write()]);
        if approvals == 1 {
            room.approve(&run);
        }
        room.ws().cancel_flow(&room.me(), &run).unwrap();
        let (status, steps, _) = room.state(&run);
        assert_eq!((status, steps), (FlowStatus::Cancelled, vec![StepStatus::Cancelled; 2]));
        assert!(matches!(room.ws().cancel_flow(&room.me(), &run), Err(StoreError::InvalidState)));
    }
}

/// Database yang diubah di luar COSMUS tidak mengubah apa yang dijalankan.
#[test]
fn a_plan_changed_in_the_database_is_not_run() {
    let room = Room::new();
    let run = room.request(&[write()]);
    room.approve(&run);
    room.approve(&run);
    room.sql("DROP TRIGGER workflow_runs_plan_immutable");
    room.sql(&format!("UPDATE workflow_runs SET plan_json = replace(plan_json, '{SECRET}', 'lain')"));
    assert_eq!(room.permit().unwrap().unwrap_err(), Denied::PlanChanged);

    room.sql("UPDATE workflow_runs SET plan_json = '{\"steps\":[]}'");
    assert!(room.ws().flow_case().unwrap().is_none());
    let code: String = room
        .ws()
        .connection()
        .query_row("SELECT status || ' ' || error_code FROM workflow_runs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(code, "blocked plan_changed");
}

/// AC-12 untuk otomasi: nilai, label kontrol, dan hasil bacaan hanya ada di run-nya sendiri.
#[test]
fn values_and_labels_never_reach_the_audit_or_the_journal() {
    let room = Room::new();
    let run = room.request(&[read(), write()]);
    room.approve(&run);
    let text = format!("ISI-DIBACA {}", "x".repeat(READ_CHARS));
    room.run_step(Some(&text));
    room.approve(&run);
    room.run_step(None);
    let stored = room.flow(&run).steps[0].read.clone().unwrap();
    assert_eq!(stored.chars().count(), READ_CHARS);
    assert!(room.flow(&run).steps[0].is_cut);
    for table in ["audit_events", "event_journal", "command_dedup", "approval_requests", "approval_decisions"]
    {
        for word in [SECRET, "ISI-DIBACA", "Judul", "Editor kerja"] {
            let mut statement = room.ws().connection().prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = statement.column_count();
            let mut rows = statement.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                for column in 0..columns {
                    let value = format!("{:?}", row.get_ref(column).unwrap());
                    assert!(!value.contains(word), "{word} ada di {table}");
                }
            }
        }
    }
    let actions = "SELECT count(DISTINCT action) FROM audit_events WHERE action IN ('target.enable',\
        'workflow.activate','flow.request','approval.ask','approval.approve','step.dispatch','step.verified','flow.end')";
    assert_eq!(room.number(actions), 8);
    assert!(room.ws().audit_intact().unwrap());
}

#[test]
fn a_project_with_a_started_run_stays_open() {
    let room = Room::new();
    let run = room.request(&[read()]);
    room.approve(&run);
    let archive = || room.ws().archive_project(&room.me(), &room.studio.project, 1);
    assert!(matches!(archive(), Err(StoreError::InvalidState)));
    room.run_step(None);
    archive().unwrap();
    let plan = room.plan(&[read()]);
    let late = room.ws().request_flow(&room.me(), &plan, EPOCH, &new_id());
    assert!(matches!(late, Err(StoreError::InvalidState)));
}
