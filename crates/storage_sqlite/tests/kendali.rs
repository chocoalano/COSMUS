//! Sesi Kendali AI: satu persetujuan, langkah yang dipilih modelnya, dan yang dikirim ke modelnya.
//!
//! Kasusnya dibaca dari database, lalu dinilai gerbang yang sebenarnya. Yang ditiru hanya keadaan OS.

mod common;

use std::{
    cell::{Cell, RefCell},
    fs,
    path::PathBuf,
};

use common::{DAY, Studio, T0};
use cosmus_approval::{
    Action, App, ApprovedStep, Around, Control, ControlKind, Denied, Frame, Live, Lock, Mandate, Manner,
    SeenApp, SeenElement, Session, Signer, Spot, Step, StepScope, Stop, Target, authorize_control,
};
use cosmus_domain::{
    automation::{ActionKey, CONTROL_ROUNDS, ControlStatus, Platform, SEEN_TEXT_MS},
    cost::Price,
    film::{FILM_BYTES, FRAME_BYTES, FRAMES},
    new_id,
    work::{Decision, Provider, Role, TaskStatus},
};
use cosmus_storage_sqlite::{
    Actor, Begin, CallEnd, ControlEnd, ControlRun, EgressRefusal, Film, Finish, How, Job, Limits,
    NewConnection, NewControl, NewDocument, NewProof, News, RunRequest, StagedBackup, StoreError, Workspace,
};

const EPOCH: i64 = 3;
const MINUTE: i64 = 60_000;
const HERE: NewProof<'static> = NewProof { method: "os_local_auth", age_ms: 0 };
const LIMITS: Limits = Limits { input_tokens: 65_536, output_tokens: 2_048, model_calls: CONTROL_ROUNDS };
const SEEN: &str = "STOKGUDANG 40 dus";

struct Desk {
    studio: Studio,
    target: Target,
    /// Waktu sekarang, dalam milidetik sesudah T0.
    after: Cell<i64>,
    failed: RefCell<Option<StoreError>>,
}

fn button(label: &str) -> Action {
    let control = Control {
        kind: ControlKind::Button,
        identifier: None,
        label: Some(label.into()),
        window: None,
        origin: None,
    };
    Action::Invoke { control, expect: None }
}

fn reading() -> Action {
    Action::ScreenRead { window: None }
}

impl Desk {
    fn new() -> Self {
        let studio = Studio::new();
        let signer = Signer::Team("ABCDE12345".into());
        let app = App { platform: Platform::MacOs, id: "com.contoh.gudang".into(), signer };
        let id = studio.ws.add_target(&studio.at(0), &app, "Gudang").unwrap();
        studio.ws.enable_target(&studio.at(0), &id, 1, ActionKey::PLANNABLE, &HERE).unwrap();
        let target = Target { id, name: "Gudang".into(), app, grant_version: 2 };
        Self { studio, target, after: Cell::new(1), failed: RefCell::default() }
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

    fn mandate(&self) -> Mandate {
        Mandate {
            goal: "Catat stok hari ini".into(),
            target: self.target.clone(),
            model: "simulasi".into(),
            host: None,
            guest: None,
            manner: Manner::Acts,
            is_recorded: false,
            steps: 25,
            minutes: 10,
        }
    }

    fn start(&self, mandate: &Mandate, run_id: &str, proof: &NewProof<'_>) -> Result<String, StoreError> {
        let profile = self.studio.profile();
        let how = How::Local { profile_id: &profile.id, profile_version: profile.version, limits: LIMITS };
        self.start_with(mandate, run_id, how, proof)
    }

    fn start_with(
        &self,
        mandate: &Mandate,
        run_id: &str,
        how: How<'_>,
        proof: &NewProof<'_>,
    ) -> Result<String, StoreError> {
        let (project_id, agent_id) = (&self.studio.project, &self.studio.agents[1]);
        let new = NewControl { project_id, agent_id, mandate, how, run_id, epoch: EPOCH };
        self.ws().start_control(&self.me(), &new, proof)
    }

    /// Sesi yang sudah disetujui dan diambil worker.
    fn running(&self) -> (String, Job) {
        let run = new_id();
        let task = self.start(&self.mandate(), &run, &HERE).unwrap();
        let job = self.ws().claim_run(self.now()).unwrap().unwrap();
        assert_eq!(job.run_id, run);
        (task, job)
    }

    fn add(&self, run: &str, action: Action, begin: Begin) -> String {
        let step = Step { target: self.target.clone(), action, wait_s: None, taken: None };
        self.ws().add_control_step(run, &step, begin, self.now()).unwrap()
    }

    fn permit(&self, step: &str) -> Result<ApprovedStep, Denied> {
        authorize_control(self.ws().control_case(step).unwrap(), self)
    }

    /// Langkahnya lolos gerbang dan tercatat berjalan.
    fn dispatch(&self, step: &str) {
        drop(self.permit(step).unwrap());
    }

    /// Satu langkah membaca sampai selesai.
    fn read(&self, run: &str, text: &str) {
        let step = self.add(run, reading(), Begin::Runs);
        self.dispatch(&step);
        self.ws().end_control_step(&step, ControlEnd::Done { read: Some(text) }, self.now()).unwrap();
    }

    fn seen(&self, run: &str) -> ControlRun {
        self.ws().control_run(run).unwrap().unwrap()
    }

    fn states(&self, run: &str) -> Vec<(ControlStatus, Option<String>)> {
        self.seen(run).steps.into_iter().map(|step| (step.status, step.code)).collect()
    }

    fn finish(&self, run: &str) {
        self.ws().finish_run(run, Finish::Succeeded { text: "Stok sudah dicatat." }, self.now()).unwrap();
    }

    fn round(&self, run: &str, text: &str) -> String {
        let call = self.ws().send_control_round(run, "simulation", text, self.now()).unwrap();
        self.ws().settle_call(&call, CallEnd::Completed, None, self.now()).unwrap();
        call
    }

    fn text(&self, id: &str) -> Option<String> {
        self.ws().control_text(id).unwrap()
    }

    fn number(&self, sql: &str) -> i64 {
        self.ws().connection().query_row(sql, [], |row| row.get(0)).unwrap()
    }
}

impl Live for Desk {
    fn now_ms(&self) -> i64 {
        self.now()
    }
    fn stop(&self) -> Stop {
        Stop { is_engaged: false, epoch: EPOCH }
    }
    fn call(&self) -> Stop {
        self.stop()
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
        let around = Some(Around { frame: Frame::Window, texts: vec!["Stok".into()] });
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
        self.ws().dispatch_control_step(scope, self.now()).map_err(|error| {
            self.failed.replace(Some(error));
            Denied::ApprovalRequired
        })
    }
}

fn denied<T: std::fmt::Debug>(result: Result<T, StoreError>) -> Denied {
    match result {
        Err(StoreError::Denied(denied)) => denied,
        other => panic!("bukan penolakan: {other:?}"),
    }
}

// Memulai

/// Satu persetujuan membuat satu tugas biasa, dan runnya membawa persis yang disetujui.
#[test]
fn one_approval_makes_one_ordinary_task() {
    let desk = Desk::new();
    let (task, job) = desk.running();
    let control = job.control.unwrap();
    assert_eq!((control.mandate, control.epoch, control.approved_at_ms), (desk.mandate(), EPOCH, desk.now()));
    let seen = desk.studio.seen(&task);
    assert_eq!((seen.title.as_str(), seen.status), ("Gudang: Catat stok hari ini", TaskStatus::Running));
    assert_eq!(seen.agent_id.as_deref(), Some(desk.studio.agents[1].as_str()));
    assert_eq!(desk.ws().active_control().unwrap(), Some(job.run_id.clone()));

    let again = desk.start(&desk.mandate(), &job.run_id, &HERE).unwrap();
    assert_eq!(again, task, "permintaan yang sama tidak membuat sesi kedua");
    assert_eq!(desk.studio.count("control_sessions"), 1);

    assert_eq!(desk.seen(&job.run_id).report, None, "belum ada laporan selama sesinya berjalan");
    desk.finish(&job.run_id);
    assert_eq!(desk.seen(&job.run_id).report.as_deref(), Some("Stok sudah dicatat."));
    assert_eq!(desk.ws().active_control().unwrap(), None);
    assert_eq!(desk.studio.seen(&task).status, TaskStatus::Review);
}

#[test]
fn starting_needs_the_person_and_an_app_that_has_not_changed() {
    let desk = Desk::new();
    let start = |mandate: &Mandate, proof| desk.start(mandate, &new_id(), proof);
    let late = NewProof { method: "os_local_auth", age_ms: 5 * MINUTE };
    assert_eq!(denied(start(&desk.mandate(), &late)), Denied::PresenceRequired);

    let mut older = desk.mandate();
    older.target.grant_version = 1;
    assert_eq!(denied(start(&older, &HERE)), Denied::TargetChanged);
    let mut other = desk.mandate();
    other.target.app.id = "com.contoh.lain".into();
    assert_eq!(denied(start(&other, &HERE)), Denied::TargetChanged);
    let mut empty = desk.mandate();
    empty.goal = " \n ".into();
    assert!(matches!(start(&empty, &HERE), Err(StoreError::InvalidText)));

    desk.ws().disable_target(&desk.me(), &desk.target.id, 2).unwrap();
    assert_eq!(denied(start(&desk.mandate(), &HERE)), Denied::TargetDisabled);
    for table in ["tasks", "task_runs", "control_sessions"] {
        assert_eq!(desk.studio.count(table), 0, "{table}");
    }
}

/// Kendali atas Mac ini hanya satu pada satu waktu, termasuk dengan workflow.
#[test]
fn only_one_thing_controls_the_mac_at_a_time() {
    let desk = Desk::new();
    let first = new_id();
    desk.start(&desk.mandate(), &first, &HERE).unwrap();
    assert_eq!(denied(desk.start(&desk.mandate(), &new_id(), &HERE)), Denied::RunActive, "masih antre");
    let job = desk.ws().claim_run(desk.now()).unwrap().unwrap();
    assert_eq!(denied(desk.start(&desk.mandate(), &new_id(), &HERE)), Denied::RunActive, "sedang berjalan");
    assert_eq!(desk.ws().other_started_flows("run-workflow").unwrap(), 1, "workflow lain ikut menunggu");
    assert_eq!(desk.ws().other_started_flows(&job.run_id).unwrap(), 0);
    desk.finish(&job.run_id);
    assert_eq!(desk.ws().other_started_flows("run-workflow").unwrap(), 0);
    desk.wait(1);
    desk.start(&desk.mandate(), &new_id(), &HERE).unwrap();
}

/// Pengetahuan proyek tidak disebut di persetujuannya, jadi tidak ikut ke modelnya.
#[test]
fn knowledge_the_person_was_not_shown_stays_out() {
    let desk = Desk::new();
    let new = NewDocument { title: "Stok", kind: "markdown", text: "Catat stok hari ini di gudang." };
    desk.ws().import_document(&desk.studio.at(0), &desk.studio.project, &new, &new_id()).unwrap();
    let (_, job) = desk.running();
    assert!(job.inputs.is_empty(), "{job:?}");
    assert_eq!(desk.studio.count("run_context"), 0);
}

// Langkah

#[test]
fn an_ordinary_step_runs_once_and_keeps_what_it_read() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    let step = desk.add(&job.run_id, reading(), Begin::Runs);
    let permit = desk.permit(&step).unwrap();
    assert_eq!(permit.scope().step.action, reading());
    assert_eq!(desk.ws().control_step_status(&step).unwrap(), Some(ControlStatus::Dispatching));
    assert!(
        matches!(desk.ws().control_case(&step), Err(StoreError::InvalidState)),
        "tidak berjalan dua kali"
    );
    let again = desk.ws().dispatch_control_step(permit.scope(), desk.now());
    assert!(matches!(again, Err(StoreError::InvalidState)));

    desk.ws().end_control_step(&step, ControlEnd::Done { read: Some(SEEN) }, desk.now()).unwrap();
    let seen = &desk.seen(&job.run_id).steps[0];
    assert_eq!((seen.number, seen.status, seen.has_text), (1, ControlStatus::Done, true));
    assert_eq!(desk.ws().control_text(&step).unwrap().as_deref(), Some(SEEN));

    let second = desk.add(&job.run_id, button("Lihat"), Begin::Runs);
    assert_eq!(desk.ws().control_case(&second).unwrap().done, 1);
}

/// Yang menyentuh orang lain menunggu jawaban atas langkah itu, dan jawabannya hanya berlaku untuknya.
#[test]
fn a_step_that_reaches_others_waits_for_its_own_answer() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    let step = desk.add(&job.run_id, button("Kirim"), Begin::Asks);
    assert!(matches!(desk.ws().control_case(&step), Err(StoreError::InvalidState)));

    desk.wait(90_000);
    let answer = |by: &Actor<'_>, approve, proof: Option<&NewProof<'_>>| {
        desk.ws().answer_control(by, &step, approve, proof)
    };
    assert_eq!(denied(answer(&desk.me(), true, None)), Denied::PresenceRequired);
    let other = desk.studio.member("lain", "admin");
    let other = Actor { principal_id: &other.id, ..desk.me() };
    assert_eq!(denied(answer(&other, true, Some(&HERE))), Denied::ApproverNotAllowed);
    answer(&desk.me(), true, Some(&HERE)).unwrap();
    assert!(matches!(answer(&desk.me(), true, Some(&HERE)), Err(StoreError::InvalidState)));

    let case = desk.ws().control_case(&step).unwrap();
    assert_eq!((case.waited_ms, case.consent.is_some()), (90_000, true));
    desk.dispatch(&step);
    desk.ws().end_control_step(&step, ControlEnd::Unproven, desk.now()).unwrap();

    let next = desk.add(&job.run_id, button("Kirim"), Begin::Runs);
    assert_eq!(desk.permit(&next).unwrap_err(), Denied::ApprovalRequired, "jawaban tadi tidak berlaku lagi");
}

/// Pertanyaannya hanya berlaku lima menit, jadi orangnya harus tahu selama itu juga.
#[test]
fn a_question_is_counted_until_it_is_answered() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    let start = desk.ws().journal_end().unwrap();
    let count = || (desk.ws().waiting().unwrap().decisions, desk.ws().pulse().unwrap().awaiting_approval);
    desk.read(&job.run_id, SEEN);
    assert_eq!((count(), desk.ws().news(start).unwrap().0), ((0, 0), News::default()));
    let step = desk.add(&job.run_id, button("Kirim"), Begin::Asks);
    assert_eq!(count(), (1, 1));
    let news = desk.ws().news(start).unwrap().0;
    assert_eq!(news, News { decisions: 1, ..News::default() });
    desk.ws().answer_control(&desk.me(), &step, false, None).unwrap();
    assert_eq!(count(), (0, 0));
}

#[test]
fn a_declined_or_forgotten_step_never_runs() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    let step = desk.add(&job.run_id, button("Kirim"), Begin::Asks);
    desk.ws().answer_control(&desk.me(), &step, false, None).unwrap();
    assert!(matches!(desk.ws().control_case(&step), Err(StoreError::InvalidState)));

    let late = desk.add(&job.run_id, button("Kirim"), Begin::Asks);
    desk.wait(5 * MINUTE + 1);
    let answer = desk.ws().answer_control(&desk.me(), &late, true, Some(&HERE));
    assert_eq!(denied(answer), Denied::ApprovalExpired);
    desk.ws().end_control_step(&late, ControlEnd::Refused(Denied::ApprovalExpired), desk.now()).unwrap();

    desk.add(&job.run_id, button("Hapus"), Begin::Refused(Denied::Prohibited));
    let code = |denied: Denied| Some(denied.as_str().to_owned());
    assert_eq!(
        desk.states(&job.run_id),
        [
            (ControlStatus::Declined, None),
            (ControlStatus::Refused, code(Denied::ApprovalExpired)),
            (ControlStatus::Refused, code(Denied::Prohibited)),
        ]
    );
}

/// Run yang ditutup tidak meninggalkan langkah yang masih bisa berjalan.
#[test]
fn a_closed_session_leaves_no_step_that_can_still_run() {
    for (is_sent, expected) in [(true, ControlStatus::Unproven), (false, ControlStatus::Failed)] {
        let desk = Desk::new();
        let (_, job) = desk.running();
        let step = desk.add(&job.run_id, button("Lihat"), Begin::Runs);
        if is_sent {
            desk.dispatch(&step);
        }
        let failed = Finish::Failed { code: "CONTROL_LIMIT", partial: None };
        desk.ws().finish_run(&job.run_id, failed, desk.now()).unwrap();
        assert_eq!(desk.states(&job.run_id), [(expected, Some("ended".into()))]);
        assert!(matches!(desk.ws().control_case(&step), Err(StoreError::InvalidState)));
    }
}

// Yang dikirim ke modelnya

#[test]
fn every_round_is_kept_as_it_was_sent() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    desk.round(&job.run_id, SEEN);
    desk.wait(10);
    desk.round(&job.run_id, "putaran kedua");
    let rounds = desk.seen(&job.run_id).rounds;
    let texts: Vec<_> =
        rounds.iter().map(|round| desk.ws().control_text(&round.id).unwrap().unwrap()).collect();
    assert_eq!(texts, [SEEN, "putaran kedua"]);
    for _ in 2..CONTROL_ROUNDS {
        desk.round(&job.run_id, "x");
    }
    let over = desk.ws().send_control_round(&job.run_id, "simulation", "x", desk.now());
    assert!(over.is_err(), "putaran ke-{} ditolak", CONTROL_ROUNDS + 1);
    assert_eq!(desk.studio.count("control_rounds"), CONTROL_ROUNDS);
}

struct Cloud {
    desk: Desk,
    profile: String,
    version: i64,
}

impl Cloud {
    fn new() -> Self {
        let desk = Desk::new();
        let (provider, model_ref) = (Provider::Anthropic, "model-uji");
        let (secret_ref, price) = ("provider/acak", Price { input: 1_000_000, output: 2_000_000 });
        let new = NewConnection { provider, region: None, base: None, model_ref, secret_ref, price };
        let profile = desk.ws().connect_model(&desk.studio.at(0), &new, &HERE).unwrap();
        desk.ws().allow_cloud(&desk.studio.at(0), &HERE).unwrap();
        let version = desk.ws().profiles().unwrap().into_iter().find(|p| p.id == profile).unwrap().version;
        Self { desk, profile, version }
    }

    fn mandate(&self) -> Mandate {
        Mandate { host: Some("api.anthropic.com".into()), ..self.desk.mandate() }
    }

    fn how<'a>(&'a self, run_id: &'a str, digest: &'a str) -> How<'a> {
        let (profile_id, profile_version) = (self.profile.as_str(), self.version);
        How::Cloud { run_id, profile_id, profile_version, limits: LIMITS, digest }
    }

    fn running(&self) -> String {
        let (run, mandate) = (new_id(), self.mandate());
        let digest = mandate.digest().to_string();
        self.desk.start_with(&mandate, &run, self.how(&run, &digest), &HERE).unwrap();
        let job = self.desk.ws().claim_cloud_run(&self.desk.me(), false).unwrap().unwrap();
        assert_eq!((&job.run_id, job.control.map(|control| control.mandate)), (&run, Some(mandate)));
        run
    }

    fn send(&self, run: &str) -> Result<String, StoreError> {
        self.desk.ws().dispatch_control_round(&self.desk.me(), run, &"b".repeat(64), SEEN, 300)
    }
}

/// Satu persetujuan memuat sesinya dan pengirimannya, jadi digest keduanya harus sama.
#[test]
fn a_cloud_session_sends_only_under_the_approval_it_was_shown_with() {
    let cloud = Cloud::new();
    let (mandate, run) = (cloud.mandate(), new_id());
    for (run_id, digest) in [(&run, "c".repeat(64)), (&new_id(), mandate.digest().to_string())] {
        let how = cloud.how(run_id, &digest);
        let started = cloud.desk.start_with(&mandate, &run, how, &HERE);
        assert!(matches!(started, Err(StoreError::InvalidState)));
    }
    let run = cloud.running();
    let proofs = "SELECT count(*) FROM presence_proofs WHERE purpose IN ('automation_run','external_send')";
    assert_eq!(cloud.desk.number(proofs), 2, "sesinya dan pengirimannya masing-masing punya bukti");
    let call = cloud.send(&run).unwrap();
    cloud.desk.ws().settle_call(&call, CallEnd::Completed, None, cloud.desk.now()).unwrap();
    assert_eq!(cloud.desk.ws().control_text(&call).unwrap().as_deref(), Some(SEEN));
    cloud.send(&run).unwrap();
}

#[test]
fn a_round_is_not_sent_once_the_approval_no_longer_holds() {
    let refused = |change: fn(&Cloud)| {
        let cloud = Cloud::new();
        let run = cloud.running();
        change(&cloud);
        let result = cloud.send(&run);
        assert_eq!(cloud.desk.studio.count("control_rounds"), 0);
        assert_eq!(cloud.desk.studio.count("model_calls"), 0);
        match result {
            Err(StoreError::Egress(refusal)) => refusal,
            other => panic!("bukan penolakan pengiriman: {other:?}"),
        }
    };
    assert_eq!(refused(|cloud| cloud.desk.wait(30 * MINUTE + 1)), EgressRefusal::Expired);
    assert_eq!(
        refused(|cloud| cloud.desk.ws().forbid_cloud(&cloud.desk.me()).unwrap()),
        EgressRefusal::CloudOff
    );
    assert_eq!(
        refused(|cloud| {
            cloud.desk.ws().disconnect_model(&cloud.desk.me(), &cloud.profile, cloud.version).unwrap();
        }),
        EgressRefusal::ConnectionChanged
    );
}

// Sesudahnya

/// Yang memperbaiki hasilnya menerima bacaan sesinya, bukan kendali atas aplikasinya.
#[test]
fn whoever_fixes_the_result_gets_what_was_read() {
    let desk = Desk::new();
    let (task, job) = desk.running();
    desk.read(&job.run_id, SEEN);
    desk.finish(&job.run_id);
    desk.studio.review(&task, &job.run_id, Decision::RevisionRequested);
    let run = desk.studio.start(&task, 60);
    let fix = desk.ws().claim_run(T0 + 61).unwrap().unwrap();
    assert_eq!((&fix.run_id, fix.control.is_none()), (&run, true));
    let texts: Vec<_> = fix.inputs.iter().map(|input| (input.label.as_str(), input.text.as_str())).collect();
    assert!(texts.contains(&("Gudang · langkah 1", SEEN)), "{texts:?}");
}

/// Hasilnya berasal dari aplikasi lain, sama seperti laporan workflow.
#[test]
fn a_task_with_a_session_is_not_missing_its_material() {
    let desk = Desk::new();
    let mut mandate = desk.mandate();
    mandate.goal = "Rangkum percakapan WhatsApp hari ini".into();
    let run = new_id();
    let task = desk.start(&mandate, &run, &HERE).unwrap();
    desk.ws().claim_run(desk.now()).unwrap().unwrap();
    desk.finish(&run);
    assert!(desk.ws().lack_of(&task).unwrap().is_none());

    // Sesi yang gagal tanpa membaca apa pun tidak memberi bahan.
    desk.wait(1);
    let run = new_id();
    let task = desk.start(&mandate, &run, &HERE).unwrap();
    desk.ws().claim_run(desk.now()).unwrap().unwrap();
    desk.ws().finish_run(&run, Finish::Failed { code: "CONTROL_LIMIT", partial: None }, desk.now()).unwrap();
    assert!(desk.ws().lack_of(&task).unwrap().is_some());
}

#[test]
fn text_from_the_app_is_blanked_after_its_keeping_time() {
    let desk = Desk::new();
    let (_, job) = desk.running();
    desk.round(&job.run_id, SEEN);
    desk.read(&job.run_id, SEEN);
    desk.finish(&job.run_id);
    let texts = || {
        let run = desk.seen(&job.run_id);
        assert_eq!(
            (run.steps[0].has_text, run.rounds[0].has_text),
            (desk.text(&run.steps[0].id).is_some(), desk.text(&run.rounds[0].id).is_some())
        );
        (desk.text(&run.steps[0].id), desk.text(&run.rounds[0].id))
    };
    desk.ws().purge_seen_text(desk.now() + SEEN_TEXT_MS).unwrap();
    assert_eq!(texts(), (Some(SEEN.into()), Some(SEEN.into())), "belum lewat masa simpannya");
    assert_eq!(desk.ws().purge_seen_text(desk.now() + SEEN_TEXT_MS + 1).unwrap(), 2);
    assert_eq!(texts(), (None, None));
}

/// Tugas yang dihapus membawa pergi tujuannya, langkahnya, dan yang dikirim ke modelnya.
#[test]
fn deleting_the_task_erases_the_session() {
    let desk = Desk::new();
    let (task, job) = desk.running();
    desk.round(&job.run_id, SEEN);
    desk.read(&job.run_id, SEEN);
    desk.add(&job.run_id, button("TOMBOLRAHASIA"), Begin::Refused(Denied::Prohibited));
    desk.finish(&job.run_id);
    desk.wait(DAY);
    desk.ws().delete_task(&desk.me(), &task, desk.studio.seen(&task).version, &[]).unwrap();
    let run = desk.seen(&job.run_id);
    assert_eq!((run.mandate, run.steps.len(), run.rounds.len()), (None, 2, 1), "catatannya tetap ada");
    assert!(run.steps.iter().all(|step| step.action.is_none() && !step.has_text));
    assert_eq!(desk.text(&run.rounds[0].id), None);
}

/// Sesi yang hanya menunjuk tidak bisa menyimpan langkah yang akan dijalankan, dan sesi biasa tidak punya yang ditunjuk.
#[test]
fn a_guide_keeps_only_what_was_shown() {
    let desk = Desk::new();
    let step = Step { target: desk.target.clone(), action: button("Lanjut"), wait_s: None, taken: None };
    let add = |run: &str, begin| desk.ws().add_control_step(run, &step, begin, desk.now());
    let (_, job) = desk.running();
    assert!(add(&job.run_id, Begin::Shows).is_err());
    desk.ws().finish_run(&job.run_id, Finish::Succeeded { text: "Selesai." }, desk.now()).unwrap();

    let run = new_id();
    desk.wait(1);
    desk.start(&Mandate { manner: Manner::Points, ..desk.mandate() }, &run, &HERE).unwrap();
    desk.ws().claim_run(desk.now()).unwrap().unwrap();
    assert!(add(&run, Begin::Runs).is_err() && add(&run, Begin::Asks).is_err());
    let shown = add(&run, Begin::Shows).unwrap();
    assert_eq!(desk.ws().waiting().unwrap().decisions, 0, "petunjuk bukan persetujuan yang menunggu");
    // Yang ditunjuk tidak pernah menjadi langkah yang dijalankan.
    let forged = desk.ws().connection().execute(
        "UPDATE control_steps SET status = 'dispatching', started_at_ms = ?2 WHERE id = ?1",
        (&shown, desk.now()),
    );
    assert!(forged.unwrap_err().to_string().contains("cannot skip a state"));
    assert!(desk.ws().control_case(&shown).is_err());
    desk.ws().follow_control(&desk.me(), &shown).unwrap();
    assert!(desk.ws().follow_control(&desk.me(), &shown).is_err(), "hanya sekali");
    assert_eq!(desk.ws().control_step_status(&shown).unwrap(), Some(ControlStatus::Unproven));
}

/// Yang dikirim ke modelnya hanya yang disebut persetujuannya, jadi pengetahuan proyeknya tidak ikut.
#[test]
fn a_session_never_carries_project_knowledge() {
    let desk = Desk::new();
    let done = desk.studio.task("Catat stok hari ini", cosmus_domain::work::Template::General, &[]);
    let run = desk.studio.start(&done, 2);
    desk.wait(5);
    desk.ws().claim_run(desk.now()).unwrap().unwrap();
    desk.ws().finish_run(&run, Finish::Succeeded { text: "Stok 40 dus." }, desk.now()).unwrap();
    desk.studio.review(&done, &run, Decision::Approved);
    assert_eq!(desk.ws().documents(&desk.studio.project).unwrap().len(), 1, "ada pengetahuan yang cocok");
    desk.wait(100);
    let task = desk.start(&desk.mandate(), &new_id(), &HERE).unwrap();
    assert!(desk.ws().task_detail(&task).unwrap().runs[0].sources.is_empty());
}

// Agen coding

impl Desk {
    /// Sesi milik satu sambungan, sudah disetujui dan berjalan.
    fn hosting(&self) -> (String, String, Job) {
        let guest = self.ws().add_guest(&self.me(), "Claude Code", &new_id()).unwrap();
        let (run, mandate) = (new_id(), self.for_guest(&guest));
        let task = self.start_with(&mandate, &run, How::Guest, &HERE).unwrap();
        assert!(self.ws().claim_run(self.now()).unwrap().is_none(), "bukan pekerjaan jalur lokal");
        let job = self.ws().claim_guest_run(self.now()).unwrap().unwrap();
        assert_eq!((job.run_id.as_str(), job.model_ref.as_deref()), (run.as_str(), None));
        (guest, task, job)
    }

    fn for_guest(&self, guest: &str) -> Mandate {
        Mandate { model: "Claude Code".into(), guest: Some(guest.into()), ..self.mandate() }
    }
}

/// T156: yang menambah hanya owner dan admin, dan yang dicabut tidak pernah berlaku lagi.
#[test]
fn a_coding_agent_is_connected_by_an_admin_and_ends_for_good() {
    let desk = Desk::new();
    let add = |name: &str| desk.ws().add_guest(&desk.me(), name, &new_id());
    let id = add(" Claude Code ").unwrap();
    let known = desk.ws().guests().unwrap();
    assert_eq!((known.len(), known[0].name.as_str(), known[0].seen_at_ms), (1, "Claude Code", None));
    assert!(matches!(add("claude code"), Err(StoreError::AlreadyExists)));
    for wrong in ["", "  ", "Claude\u{202e}edoC", &"a".repeat(41)] {
        assert!(matches!(add(wrong), Err(StoreError::InvalidText)), "{wrong:?}");
    }
    desk.ws().saw_guest(&id, desk.now()).unwrap();
    assert_eq!(desk.ws().guest(&id).unwrap().unwrap().seen_at_ms, Some(desk.now()));

    desk.ws().remove_guest(&desk.me(), &id).unwrap();
    assert_eq!((desk.ws().guest(&id).unwrap(), desk.ws().guests().unwrap().len()), (None, 0));
    assert!(matches!(desk.ws().remove_guest(&desk.me(), &id), Err(StoreError::Missing)));
    desk.ws().saw_guest(&id, desk.now() + DAY).unwrap();
    let start = desk.start_with(&desk.for_guest(&id), &new_id(), How::Guest, &HERE);
    assert_eq!(denied(start), Denied::GuestRemoved);

    for name in ["Satu", "Dua", "Tiga", "Empat", "Lima"] {
        add(name).unwrap();
    }
    assert!(matches!(add("Enam"), Err(StoreError::InvalidState)));
}

/// T156 dan T157: tulisannya dicatat sebelum diserahkan, dan pencabutan sambungannya menutup semuanya.
#[test]
fn a_coding_agent_works_only_inside_its_approved_session() {
    let desk = Desk::new();
    let (guest, _, job) = desk.hosting();
    let run = job.run_id.as_str();
    assert_eq!(job.control.as_ref().unwrap().mandate.guest.as_deref(), Some(guest.as_str()));
    desk.ws().hand_over(run, "[1] tombol “Simpan”", desk.now()).unwrap();
    let handed = desk.seen(run).rounds;
    assert_eq!(handed.len(), 1);
    assert_eq!(desk.text(&handed[0].id).as_deref(), Some("[1] tombol “Simpan”"));

    let step = desk.add(run, reading(), Begin::Runs);
    assert!(desk.permit(&step).is_ok());
    desk.ws().end_control_step(&step, ControlEnd::Done { read: None }, desk.now()).unwrap();
    let step = desk.add(run, reading(), Begin::Runs);
    desk.ws().remove_guest(&desk.me(), &guest).unwrap();
    assert_eq!(desk.permit(&step).unwrap_err(), Denied::GuestRemoved);
    assert!(desk.ws().hand_over(run, "isi baru", desk.now()).is_err());
    assert_eq!(desk.seen(run).rounds.len(), 1);
}

/// T156: jalur tanpa model hanya untuk sesi yang disetujui menyebut sambungannya, dan sebaliknya.
#[test]
fn a_session_names_the_agent_that_chooses_its_steps() {
    let desk = Desk::new();
    let guest = desk.ws().add_guest(&desk.me(), "Codex", &new_id()).unwrap();
    let start = |mandate: &Mandate, how| desk.start_with(mandate, &new_id(), how, &HERE);
    assert!(matches!(start(&desk.mandate(), How::Guest), Err(StoreError::InvalidState)));
    assert!(matches!(desk.start(&desk.for_guest(&guest), &new_id(), &HERE), Err(StoreError::InvalidState)));
    let points = Mandate { manner: Manner::Points, ..desk.for_guest(&guest) };
    assert!(matches!(start(&points, How::Guest), Err(StoreError::InvalidText)));
    let away = Mandate { host: Some("api.contoh.id".into()), ..desk.for_guest(&guest) };
    assert!(matches!(start(&away, How::Guest), Err(StoreError::InvalidText)));
    let late = NewProof { method: "os_local_auth", age_ms: 5 * MINUTE };
    assert!(desk.start_with(&desk.for_guest(&guest), &new_id(), How::Guest, &late).is_err());

    let task_id = desk.studio.task("Tugas biasa", cosmus_domain::work::Template::General, &[]);
    let expected_version = desk.studio.seen(&task_id).version;
    let request =
        RunRequest { task_id: &task_id, expected_version, how: How::Guest, sources: &[], request_key: "k" };
    assert!(matches!(desk.ws().start_run(&desk.me(), &request), Err(StoreError::InvalidState)));
    assert!(matches!(desk.ws().start_cloud_run(&desk.me(), &request, &HERE), Err(StoreError::InvalidState)));
}

/// T157
#[test]
fn what_was_handed_over_is_blanked_with_its_time_and_its_task() {
    let desk = Desk::new();
    let (_, _, job) = desk.hosting();
    desk.ws().hand_over(&job.run_id, SEEN, desk.now()).unwrap();
    let id = desk.seen(&job.run_id).rounds[0].id.clone();
    desk.ws().purge_seen_text(desk.now() + SEEN_TEXT_MS).unwrap();
    assert!(desk.text(&id).is_some());
    desk.ws().purge_seen_text(desk.now() + SEEN_TEXT_MS + 1).unwrap();
    assert_eq!(desk.text(&id), None);

    let desk = Desk::new();
    let (_, task, job) = desk.hosting();
    desk.ws().hand_over(&job.run_id, SEEN, desk.now()).unwrap();
    desk.finish(&job.run_id);
    desk.ws().delete_task(&desk.me(), &task, desk.studio.seen(&task).version, &[]).unwrap();
    assert_eq!(desk.number("SELECT count(*) FROM guest_handoffs WHERE sent_text IS NOT NULL"), 0);
}

// Rekam layar

const PICTURE: &[u8] = b"JENDELAGUDANG yang tampil";

impl Desk {
    /// Sesi yang disetujui untuk direkam, dan sudah berjalan.
    fn recorded(&self) -> (String, String) {
        let run = new_id();
        let task = self.start(&Mandate { is_recorded: true, ..self.mandate() }, &run, &HERE).unwrap();
        self.ws().claim_run(self.now()).unwrap().unwrap();
        (task, run)
    }

    fn film(&self, run: &str) -> Option<Film> {
        self.ws().film(run).unwrap()
    }

    fn folder(&self) -> PathBuf {
        let workspaces = self.studio.dir.path().join("workspaces");
        workspaces.join(&self.studio.binding.workspace_id).join("rekaman")
    }

    fn files(&self) -> usize {
        fs::read_dir(self.folder()).map_or(0, Iterator::count)
    }
}

/// AC-56: gambarnya hanya disimpan untuk sesi yang disetujui untuk direkam, dan isinya tersegel.
#[test]
fn a_recording_is_sealed_and_belongs_to_the_agreed_session() {
    let desk = Desk::new();
    assert!(!desk.ws().records().unwrap(), "mati di awal");
    let (_, plain) = desk.running();
    assert!(desk.ws().keep_frame(&plain.run_id, PICTURE, desk.now()).is_err());
    assert_eq!((desk.film(&plain.run_id), desk.files()), (None, 0));
    desk.finish(&plain.run_id);
    desk.wait(1);

    let (_, run) = desk.recorded();
    let first = desk.now();
    assert!(desk.ws().keep_frame(&run, PICTURE, first).unwrap());
    desk.wait(2_000);
    assert!(desk.ws().keep_frame(&run, b"berikutnya", desk.now()).unwrap());
    assert_eq!(desk.film(&run), Some(Film { frames: 2, from_ms: first, until_ms: desk.now() }));
    assert_eq!(desk.seen(&run).film, desk.film(&run));
    let frame = desk.ws().frame(&run, 1).unwrap();
    assert_eq!((frame.at_ms, &**frame.picture), (first, PICTURE));
    assert!(matches!(desk.ws().frame(&run, 3), Err(StoreError::Missing)));
    for file in fs::read_dir(desk.folder()).unwrap() {
        let sealed = fs::read(file.unwrap().path()).unwrap();
        assert!(!sealed.windows(PICTURE.len()).any(|part| part == PICTURE), "terbaca tanpa kuncinya");
    }

    desk.finish(&run);
    assert!(desk.ws().keep_frame(&run, PICTURE, desk.now()).is_err(), "sesinya sudah berakhir");
    assert_eq!(desk.files(), 2);
}

#[test]
fn a_recording_has_a_size_limit() {
    let desk = Desk::new();
    let (_, run) = desk.recorded();
    let keep = |picture: &[u8]| desk.ws().keep_frame(&run, picture, desk.now());
    assert!(matches!(keep(&[]), Err(StoreError::InvalidState)));
    assert!(matches!(keep(&vec![1; FRAME_BYTES + 1]), Err(StoreError::InvalidState)));
    assert_eq!(desk.film(&run), None);

    let fill = |count: usize, bytes: usize| {
        let rows = format!(
            "DELETE FROM recording_frames;
             WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n WHERE i < {count})
             INSERT INTO recording_frames SELECT printf('%036d', i), '{run}', i, {bytes}, {} FROM n",
            desk.now()
        );
        desk.ws().connection().execute_batch(&rows).unwrap();
    };
    fill(FRAMES - 1, 10);
    assert!(keep(PICTURE).unwrap());
    assert!(!keep(PICTURE).unwrap(), "gambarnya sudah {FRAMES}");
    fill(FILM_BYTES / FRAME_BYTES - 1, FRAME_BYTES);
    assert!(keep(&vec![1; FRAME_BYTES]).unwrap());
    assert!(!keep(b"1").unwrap(), "sudah {FILM_BYTES} byte");
}

/// T165: rekaman yang dihapus, lewat masa simpannya, atau milik tugas yang dihapus tidak meninggalkan berkas.
#[test]
fn a_recording_leaves_no_file_behind() {
    let desk = Desk::new();
    let film = || {
        desk.wait(1);
        let (task, run) = desk.recorded();
        for picture in [PICTURE, b"berikutnya"] {
            assert!(desk.ws().keep_frame(&run, picture, desk.now()).unwrap());
        }
        desk.finish(&run);
        (task, run)
    };
    let (_, first) = film();
    let (task, second) = film();
    assert_eq!(desk.files(), 4);
    desk.ws().remove_film(&desk.me(), &first).unwrap();
    assert_eq!((desk.film(&first), desk.files()), (None, 2), "rekaman lain tetap ada");
    assert!(matches!(desk.ws().remove_film(&desk.me(), &first), Err(StoreError::Missing)));
    assert_eq!(desk.ws().audit_events(1).unwrap()[0].action, "film.remove");

    let version = desk.studio.seen(&task).version;
    desk.ws().delete_task(&desk.me(), &task, version, &[]).unwrap();
    assert_eq!((desk.film(&second), desk.files()), (None, 0));

    let (_, third) = film();
    fs::write(desk.folder().join(new_id()), "tertinggal").unwrap();
    assert_eq!(desk.ws().purge_films(desk.now() + SEEN_TEXT_MS).unwrap(), 0);
    assert_eq!((desk.film(&third).map(|film| film.frames), desk.files()), (Some(2), 2));
    assert_eq!(desk.ws().purge_films(desk.now() + SEEN_TEXT_MS + 1).unwrap(), 2);
    assert_eq!((desk.film(&third), desk.files()), (None, 0));
}

/// Berkas yang gagal ditulis tidak meninggalkan baris yang tidak bisa dibuka.
#[test]
fn a_picture_that_cannot_be_written_is_not_listed() {
    let desk = Desk::new();
    let (_, run) = desk.recorded();
    fs::write(desk.folder(), "bukan folder").unwrap();
    assert!(desk.ws().keep_frame(&run, PICTURE, desk.now()).is_err());
    assert_eq!(desk.film(&run), None);
}

/// T166: rekamannya tidak ikut cadangan dan salinan, dan sesudah pemulihan sakelarnya mati lagi.
#[test]
fn a_recording_never_leaves_with_a_backup() {
    const PASSPHRASE: &str = "sembilan ekor bebek menyeberang";
    const FILMS: &str = if cfg!(windows) { r"rekaman\" } else { "rekaman/" };
    let desk = Desk::new();
    let studio = &desk.studio;
    studio.ws.set_records(&desk.me(), true).unwrap();
    let (_, run) = desk.recorded();
    assert!(studio.ws.keep_frame(&run, PICTURE, desk.now()).unwrap());
    desk.finish(&run);
    let file = studio.dir.path().join("salinan.cosmus");
    studio.ws.export_backup(&desk.me(), "os_local_auth", "Studio", PASSPHRASE, &file).unwrap();

    let device = tempfile::tempdir().unwrap();
    let staged = StagedBackup::read(device.path(), &file, PASSPHRASE).unwrap();
    let count = walk(device.path()).into_iter().filter(|path| path.contains("rekaman")).count();
    assert_eq!(count, 0, "folder rekamannya ikut");
    drop(staged);
    assert!(studio.ws.keep_copy(studio.dir.path(), desk.now()).unwrap());
    let films = walk(studio.dir.path()).into_iter().filter(|path| path.contains(FILMS)).count();
    assert_eq!(films, 1, "salinan otomatis membawa rekamannya");
}

fn walk(folder: &std::path::Path) -> Vec<String> {
    let mut found = Vec::new();
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        found.push(path.to_string_lossy().into_owned());
        if path.is_dir() {
            found.extend(walk(&path));
        }
    }
    found
}
