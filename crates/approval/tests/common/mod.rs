//! Satu run yang sah sampai ke semua rinciannya, dan pelaksana tiruan yang hanya mencatat.
#![allow(dead_code, reason = "tiap berkas tes memakai sebagian")]

use std::cell::{Cell, RefCell};

use cosmus_approval::{
    Action, App, Approval, ApprovedStep, Around, Case, Control, ControlKind, Decided, Denied, Expect, Frame,
    Grant, Live, Lock, Plan, Proof, SeenApp, SeenElement, Session, Signer, Spot, Step, StepScope, Stop,
    Target,
};
use cosmus_domain::{
    automation::{ActionKey, ApprovalState, Channel, Platform, Purpose, Risk},
    work::Role,
};

pub const NOW: i64 = 1_800_000_000_000;
pub const RUN: &str = "run-1";
pub const STEP: &str = "step-2";
pub const SESSION: &str = "sesi-1";
pub const PERSON: &str = "ani";

pub fn app() -> App {
    App {
        platform: Platform::MacOs,
        id: "com.contoh.editor".into(),
        signer: Signer::Team("ABCDE12345".into()),
    }
}

pub fn target() -> Target {
    Target { id: "tg".into(), name: "Editor kerja".into(), app: app(), grant_version: 4 }
}

pub fn control(kind: ControlKind, label: &str) -> Control {
    Control {
        kind,
        identifier: None,
        label: Some(label.into()),
        window: Some("Laporan".into()),
        origin: None,
    }
}

pub fn write(value: &str) -> Action {
    Action::SetText { control: control(ControlKind::TextField, "Judul"), value: value.into() }
}

pub fn send() -> Action {
    let expect = Expect { control: control(ControlKind::Text, "Status"), text: "Terkirim".into() };
    Action::Invoke { control: control(ControlKind::Button, "Kirim"), expect: Some(expect) }
}

pub fn press_button(label: &str) -> Action {
    Action::Invoke { control: control(ControlKind::Button, label), expect: None }
}

pub fn reply(value: &str) -> Action {
    Action::ScreenReply { window: None, name: "Tim Toko".into(), value: value.into() }
}

pub fn read() -> Action {
    Action::Read { control: control(ControlKind::TextArea, "Isi") }
}

pub fn plan(actions: &[Action]) -> Plan {
    let steps = actions
        .iter()
        .map(|action| Step { target: target(), action: action.clone(), wait_s: None, taken: None })
        .collect();
    Plan { version_id: "v1".into(), definition_digest: "3".repeat(64), steps, part: None }
}

/// Semua yang dilihat gerbang. Nilai awalnya sah, dan tiap tes merusak sebagian.
pub struct World {
    pub case: Case,
    pub now: i64,
    pub stop: Stop,
    pub call: Stop,
    pub session: Option<Session>,
    pub lock: Lock,
    pub role: Option<Role>,
    pub app: Option<SeenApp>,
    pub is_permitted: bool,
    pub can_see_screen: bool,
    pub element: Option<SeenElement>,
    pub asked_spot: Option<Spot>,
    pub other_runs: usize,
    pub consume: Result<(), Denied>,
    /// Run dan langkah yang boleh dipakai izinnya.
    pub scope: (&'static str, &'static str),
    pub consumed: Cell<usize>,
    pub visited: RefCell<Vec<&'static str>>,
}

impl World {
    /// Rencana berisi baca, lalu `action` sebagai langkah kedua yang akan dijalankan.
    pub fn of(action: Action) -> Self {
        let plan = plan(&[read(), action.clone()]);
        let (plan_digest, step_digest) = (plan.digest(), plan.scope_digest(2).unwrap());
        let (plan_risk, risk) = (plan.risk(), action.risk());
        let proof = |purpose, subject: &str| Proof {
            purpose,
            subject: subject.into(),
            principal_id: PERSON.into(),
            session_id: SESSION.into(),
            verified_at_ms: NOW - 60_000,
            expires_at_ms: NOW + 240_000,
        };
        let approval = |id: &str, step: Option<&str>, risk: Risk| Approval {
            id: id.into(),
            state: if step.is_some() { ApprovalState::Approved } else { ApprovalState::Consumed },
            run_id: RUN.into(),
            step_run_id: step.map(Into::into),
            risk,
            plan_digest,
            scope_digest: if step.is_some() { step_digest } else { plan_digest },
            session_id: SESSION.into(),
            epoch: 7,
            created_at_ms: NOW - 50_000,
            expires_at_ms: NOW + 250_000,
            decided: Some(Decided {
                principal_id: PERSON.into(),
                session_id: SESSION.into(),
                channel: Channel::Desktop,
                is_chat_in_charge: false,
                is_approved: true,
                at_ms: NOW - 40_000,
                proof: match (risk, step) {
                    (Risk::ReadOnly, _) => None,
                    (Risk::ExternalSend, Some(_)) => Some(proof(Purpose::ExternalSend, id)),
                    _ => Some(proof(Purpose::AutomationRun, RUN)),
                },
            }),
        };
        let case = Case {
            run_id: RUN.into(),
            step_run_id: STEP.into(),
            ordinal: 2,
            epoch: 7,
            active_ms: 5_000,
            active_since_ms: NOW - 45_000,
            plan_digest,
            step_digest,
            plan_approval: Some(approval("ap-plan", None, plan_risk)),
            step_approval: (!risk.is_read_only()).then(|| approval("ap-step", Some(STEP), risk)),
            grant: Grant { is_enabled: true, version: 4, app: app(), allowed: ActionKey::ALL.to_vec() },
            plan,
            is_ordered: false,
        };
        Self {
            case,
            now: NOW,
            stop: Stop { is_engaged: false, epoch: 7 },
            call: Stop { is_engaged: false, epoch: 5 },
            session: Some(Session { id: SESSION.into(), is_fresh: true }),
            lock: Lock { is_os_interactive: true, is_app_unlocked: true },
            role: Some(Role::Reviewer),
            app: Some(SeenApp { signer: Some(app().signer), copies: 1, is_developer_tool: false }),
            is_permitted: true,
            can_see_screen: true,
            element: Some(SeenElement {
                matches: 1,
                is_secret: false,
                can_do: true,
                label: Some(action.label().unwrap_or_default().into()),
                window: Some("Laporan".into()),
                around: action
                    .is_press()
                    .then(|| Around { frame: Frame::Window, texts: vec!["Laporan".into()] }),
                spot: None,
                enters: None,
                origin: action.control().and_then(|control| control.origin.clone()),
            }),
            asked_spot: None,
            other_runs: 0,
            consume: Ok(()),
            scope: (RUN, STEP),
            consumed: Cell::new(0),
            visited: RefCell::default(),
        }
    }

    pub fn authorize(&self) -> Result<ApprovedStep, Denied> {
        cosmus_approval::authorize(self.case.clone(), self)
    }

    /// Mengarahkan run yang sah ini ke aplikasi lain, dengan semua digest yang ikut disesuaikan.
    pub fn aim_at(&mut self, app: &App) {
        for step in &mut self.case.plan.steps {
            step.target.app = app.clone();
        }
        self.case.grant.app = app.clone();
        self.app.as_mut().unwrap().signer = Some(app.signer.clone());
        let (plan, step) = (self.case.plan.digest(), self.case.plan.scope_digest(self.case.ordinal).unwrap());
        (self.case.plan_digest, self.case.step_digest) = (plan, step);
        let approval = self.plan_approval();
        (approval.plan_digest, approval.scope_digest) = (plan, plan);
        // Langkah yang hanya membaca tidak punya persetujuan sendiri.
        if let Some(approval) = self.case.step_approval.as_mut() {
            (approval.plan_digest, approval.scope_digest) = (plan, step);
        }
    }

    pub fn step_approval(&mut self) -> &mut Approval {
        self.case.step_approval.as_mut().unwrap()
    }

    pub fn plan_approval(&mut self) -> &mut Approval {
        self.case.plan_approval.as_mut().unwrap()
    }

    pub fn step_proof(&mut self) -> &mut Proof {
        self.step_approval().decided.as_mut().unwrap().proof.as_mut().unwrap()
    }

    pub fn plan_proof(&mut self) -> &mut Proof {
        self.plan_approval().decided.as_mut().unwrap().proof.as_mut().unwrap()
    }

    fn visit(&self, name: &'static str) {
        self.visited.borrow_mut().push(name);
    }
}

impl Live for World {
    fn now_ms(&self) -> i64 {
        self.now
    }
    fn stop(&self) -> Stop {
        self.visit("stop");
        self.stop
    }
    fn call(&self) -> Stop {
        self.call
    }
    fn session(&self) -> Option<Session> {
        self.visit("session");
        self.session.clone()
    }
    fn lock(&self) -> Lock {
        self.visit("lock");
        self.lock
    }
    fn role_of(&self, principal_id: &str) -> Option<Role> {
        self.visit("approver");
        self.role.filter(|_| principal_id == PERSON)
    }
    fn app(&self, _: &App) -> Option<SeenApp> {
        self.visit("target");
        self.app.clone()
    }
    fn is_permitted(&self) -> bool {
        self.is_permitted
    }
    fn can_see_screen(&self) -> bool {
        self.can_see_screen
    }
    fn element(&self, _: &Action) -> Option<SeenElement> {
        self.visit("element");
        self.element.clone()
    }
    fn asked_spot(&self) -> Option<Spot> {
        self.asked_spot
    }
    fn other_runs(&self) -> usize {
        self.visit("budget");
        self.other_runs
    }
    fn consume(&self, scope: &StepScope) -> Result<(), Denied> {
        self.visit("consume");
        assert_eq!((scope.run_id.as_str(), scope.step_run_id.as_str()), self.scope);
        self.consumed.set(self.consumed.get() + 1);
        self.consume
    }
}

/// Pengganti `platform_bridge`. Seperti aslinya, ia hanya menerima izin.
#[derive(Default)]
pub struct Recorder {
    pub effects: Vec<Action>,
}

impl Recorder {
    pub fn perform(&mut self, step: ApprovedStep) {
        self.effects.push(step.scope().step.action.clone());
    }
}
