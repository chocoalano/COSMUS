//! Gerbang connectors: yang berjalan, yang ditanyakan, dan yang tidak pernah dikirim. AC-50, AC-51, AC-52. T146 sampai
//! T148, dan T151.

use std::cell::Cell;

use cosmus_approval::{
    Barred, CallCase, CallLive, CallPermit, CallScope, Consent, Door, Mission, MissionError, Proof, Session,
    Stop, Tool, ToolGrant, Weight, authorize_call, call_digest, same_call, weigh_call,
};
use cosmus_domain::{automation::Purpose, connector::ToolUse, work::Role};
use serde_json::{Value, json};

const NOW: i64 = 1_800_000_000_000;
const MINUTE: i64 = 60_000;

fn door(id: &str) -> Door {
    Door {
        id: id.into(),
        name: format!("Layanan {id}"),
        host: format!("mcp.{id}.example"),
        path: "/mcp".into(),
        version: 3,
    }
}

fn mission() -> Mission {
    Mission {
        goal: "Cari catatan rapat\nlalu rangkum".into(),
        doors: vec![door("catatan"), door("surat")],
        model: "Model uji".into(),
        host: Some("api.contoh.example".into()),
        calls: 5,
        minutes: 10,
    }
}

fn tool(name: &str, claims_to_read: bool) -> Tool {
    let schema = json!({ "type": "object", "properties": { "q": { "type": "string" } } });
    Tool { name: name.into(), title: None, about: "Mencari".into(), schema, claims_to_read }
}

fn grant(name: &str, choice: ToolUse) -> ToolGrant {
    let tool = tool(name, true);
    ToolGrant { is_on: true, door: door("catatan"), chosen: tool.digest(), tool, choice }
}

fn consent(purpose: Purpose, subject: &str, at_ms: i64) -> Consent {
    let proof = Proof {
        purpose,
        subject: subject.into(),
        principal_id: "ani".into(),
        session_id: "sesi-1".into(),
        verified_at_ms: at_ms,
        expires_at_ms: at_ms + 5 * MINUTE,
    };
    Consent { principal_id: "ani".into(), session_id: "sesi-1".into(), at_ms, proof }
}

/// Yang dirusak dari keadaan yang seharusnya lolos.
type Spoil = fn(&mut World);

struct World {
    case: CallCase,
    now: i64,
    call: Stop,
    session: Option<Session>,
    role: Option<Role>,
    used: Cell<usize>,
}

impl World {
    /// Panggilan yang jalan sendiri dan sah sampai ke semua rinciannya. Tiap tes merusak sebagian.
    fn new() -> Self {
        let (mission, arguments) = (mission(), json!({ "q": "rapat" }));
        let digest = mission.digest();
        let case = CallCase {
            run_id: "run-1".into(),
            call_id: "call-2".into(),
            mission_digest: digest,
            epoch: 7,
            given: consent(Purpose::AutomationRun, "run-1", NOW - MINUTE),
            waited_ms: 0,
            connector_id: "catatan".into(),
            tool: "search_notes".into(),
            call_digest: call_digest(&digest, "call-2", &mission.doors[0], "search_notes", &arguments),
            arguments,
            mission,
            consent: None,
            grant: grant("search_notes", ToolUse::Runs),
            heard: Vec::new(),
            sent: 0,
            is_unsure: false,
        };
        Self {
            case,
            now: NOW,
            call: Stop { is_engaged: false, epoch: 7 },
            session: Some(Session { id: "sesi-1".into(), is_fresh: true }),
            role: Some(Role::Owner),
            used: Cell::new(0),
        }
    }

    fn asked(mut self) -> Self {
        self.case.grant.choice = ToolUse::Ask;
        self
    }

    fn answered(mut self) -> Self {
        self.case.consent = Some(consent(Purpose::ExternalSend, "call-2", self.now));
        self
    }

    fn gate(&self) -> Result<CallPermit, Barred> {
        authorize_call(self.case.clone(), self)
    }

    fn passes(&self) -> Result<(), Barred> {
        self.gate().map(drop)
    }

    fn why(change: impl FnOnce(&mut Self)) -> Barred {
        let mut world = Self::new();
        change(&mut world);
        let why = world.gate().expect_err("harus ditolak");
        assert_eq!(world.used.get(), 0, "persetujuannya tidak boleh terpakai");
        why
    }
}

impl CallLive for World {
    fn now_ms(&self) -> i64 {
        self.now
    }
    fn call(&self) -> Stop {
        self.call
    }
    fn session(&self) -> Option<Session> {
        self.session.clone()
    }
    fn role_of(&self, principal_id: &str) -> Option<Role> {
        match principal_id {
            "ani" => self.role,
            "budi" => Some(Role::Operator),
            "citra" => Some(Role::Reviewer),
            _ => None,
        }
    }
    fn consume(&self, _: &CallScope) -> Result<(), Barred> {
        self.used.set(self.used.get() + 1);
        Ok(())
    }
}

/// Izinnya memuat seluruh panggilannya, dan persetujuannya terpakai satu kali.
#[test]
fn a_reading_tool_runs_on_the_one_approval() {
    let world = World::new();
    let permit = world.gate().unwrap();
    let scope = permit.scope();
    assert_eq!((scope.door.clone(), scope.tool.as_str()), (door("catatan"), "search_notes"));
    assert_eq!(scope.arguments, json!({ "q": "rapat" }));
    assert_eq!(world.used.get(), 1);
    let printed = format!("{permit:?}");
    assert!(!printed.contains("rapat"), "{printed}");
}

#[test]
fn any_other_tool_waits_for_its_own_answer() {
    assert_eq!(World::why(|world| world.case.grant.choice = ToolUse::Ask), Barred::AnswerRequired);
    World::new().asked().answered().passes().unwrap();

    let late = |after: i64| {
        let mut world = World::new().asked().answered();
        world.now += after;
        world.passes()
    };
    late(5 * MINUTE - 1).unwrap();
    assert_eq!(late(5 * MINUTE), Err(Barred::PresenceRequired));
    assert_eq!(late(-1), Err(Barred::AnswerExpired));
    for (purpose, subject) in [
        (Purpose::ExternalSend, "call-3"),
        (Purpose::AutomationRun, "call-2"),
        (Purpose::GrantTarget, "call-2"),
    ] {
        let mut world = World::new().asked();
        world.case.consent = Some(consent(purpose, subject, NOW));
        assert_eq!(world.gate().unwrap_err(), Barred::PresenceRequired);
    }
}

/// Yang menjawab harus berhak menyetujui saat ini, bukan hanya yang memulai pekerjaannya.
#[test]
fn whoever_answers_must_still_be_allowed_to() {
    let answered_by = |name: &str| {
        let mut world = World::new().asked().answered();
        let consent = world.case.consent.as_mut().unwrap();
        (consent.principal_id, consent.proof.principal_id) = (name.into(), name.into());
        world.passes()
    };
    answered_by("citra").unwrap();
    for name in ["budi", "bukan-anggota"] {
        assert_eq!(answered_by(name), Err(Barred::ApproverNotAllowed), "{name}");
    }
}

/// Isi satu layanan tidak pindah ke layanan lain tanpa terlihat orangnya.
#[test]
fn what_one_connector_said_does_not_reach_another_unseen() {
    let heard = |ids: &[&str]| ids.iter().map(|id| (*id).to_owned()).collect::<Vec<_>>();
    let grant = grant("search_notes", ToolUse::Runs);
    assert_eq!(weigh_call(&grant, &heard(&["catatan", "catatan"])), Ok(Weight::Runs));
    assert_eq!(weigh_call(&grant, &heard(&["catatan", "surat"])), Ok(Weight::Asks));
    assert_eq!(World::why(|world| world.case.heard = heard(&["surat"])), Barred::AnswerRequired);
    let mut world = World::new().answered();
    world.case.heard = heard(&["surat"]);
    world.passes().unwrap();
}

#[test]
fn each_condition_can_refuse_on_its_own() {
    let cases: [(&str, Spoil, Barred); 25] = [
        ("dihentikan", |w| w.call.is_engaged = true, Barred::Stopped),
        ("pernah dihentikan", |w| w.call.epoch = 8, Barred::Stopped),
        ("tanpa sesi", |w| w.session = None, Barred::SessionNotFresh),
        ("sesi basi", |w| w.session.as_mut().unwrap().is_fresh = false, Barred::SessionNotFresh),
        ("sesi lain", |w| w.session.as_mut().unwrap().id = "sesi-2".into(), Barred::SessionChanged),
        ("bukan anggota", |w| w.role = None, Barred::ApproverNotAllowed),
        ("peninjau", |w| w.role = Some(Role::Reviewer), Barred::ApproverNotAllowed),
        ("tujuan diganti", |w| w.case.mission.goal = "Lain".into(), Barred::MissionChanged),
        ("batas diperbesar", |w| w.case.mission.calls = 60, Barred::MissionChanged),
        ("bukti run lain", |w| w.case.given.proof.subject = "run-2".into(), Barred::PresenceRequired),
        ("bukti lain", |w| w.case.given.proof.purpose = Purpose::GrantTarget, Barred::PresenceRequired),
        ("connector lain", |w| w.case.connector_id = "lain".into(), Barred::CallChanged),
        ("alat diganti", |w| w.case.tool = "list_notes".into(), Barred::CallChanged),
        ("isian diganti", |w| w.case.arguments = json!({ "q": "gaji" }), Barred::CallChanged),
        ("panggilan lain", |w| w.case.call_id = "call-3".into(), Barred::CallChanged),
        ("connector mati", |w| w.case.grant.is_on = false, Barred::ConnectorOff),
        ("izin baru", |w| w.case.grant.door.version = 4, Barred::ConnectorChanged),
        ("alamat pindah", |w| w.case.grant.door.host = "lain.example".into(), Barred::ConnectorChanged),
        ("izin alat lain", |w| w.case.grant.tool.name = "list_notes".into(), Barred::ConnectorChanged),
        ("alat mati", |w| w.case.grant.choice = ToolUse::Off, Barred::ToolOff),
        ("keterangan berubah", |w| w.case.grant.tool.about = "Baru".into(), Barred::ToolChanged),
        ("belum pasti", |w| w.case.is_unsure = true, Barred::AlreadySent),
        ("batas panggilan", |w| w.case.sent = 5, Barred::LimitReached),
        ("batas waktu", |w| w.now = NOW + 9 * MINUTE + 1, Barred::LimitReached),
        ("jam mundur", |w| w.now = NOW - 2 * MINUTE, Barred::LimitReached),
    ];
    for (name, change, why) in cases {
        assert_eq!(World::why(change), why, "{name}");
    }
}

/// Menunggu jawaban tidak memotong waktu kerjanya, dan tidak memperpanjang 30 menit.
#[test]
fn waiting_does_not_stretch_the_longest_limit() {
    let at = |minutes: i64, waited: i64| {
        let mut world = World::new();
        world.now = NOW - MINUTE + minutes * MINUTE;
        world.case.waited_ms = waited * MINUTE;
        world.passes()
    };
    at(25, 15).unwrap();
    assert_eq!(at(26, 15), Err(Barred::LimitReached));
    at(30, 25).unwrap();
    assert_eq!(at(31, 25), Err(Barred::LimitReached));
}

/// Yang membayar, menghapus, atau mengubah akses tidak pernah dikirim, juga bila orangnya menjawab ya.
#[test]
fn what_is_forbidden_is_refused_whatever_was_answered() {
    let forbidden = [
        "delete_page",
        "deletePage",
        "Delete-Page",
        "pages.remove",
        "transferFunds",
        "create_payment",
        "pay",
        "grant_access",
        "hapus_berkas",
        "bulkDelete",
    ];
    for name in forbidden {
        assert!(tool(name, true).is_forbidden(), "{name}");
        assert_eq!(weigh_call(&grant(name, ToolUse::Ask), &[]), Err(Barred::ToolForbidden), "{name}");
    }
    let titled = Tool { title: Some("Delete everything".into()), ..tool("tidy", true) };
    assert!(titled.is_forbidden());
    for name in ["list_payments", "getPaymentStatus", "search_deleted_items", "update_page", "create_issue"] {
        assert!(!tool(name, true).is_forbidden(), "{name}");
    }
    let name = "delete_page";
    let mut world = World::new().answered();
    let case = &mut world.case;
    case.grant = grant(name, ToolUse::Runs);
    case.tool = name.into();
    case.call_digest = call_digest(&case.mission_digest, "call-2", &door("catatan"), name, &case.arguments);
    assert_eq!(world.gate().unwrap_err(), Barred::ToolForbidden);
}

/// Pengakuan servernya hanya syarat. Namanya tidak boleh membantahnya.
#[test]
fn only_a_reading_tool_can_run_by_itself() {
    for name in ["search_notes", "getPage", "list-issues", "fetch"] {
        assert!(tool(name, true).may_run(), "{name}");
        assert!(!tool(name, false).may_run(), "{name}");
    }
    for name in
        ["send_message", "sendMessage", "create_issue", "updatePage", "get_or_create_page", "balas_pesan"]
    {
        assert!(!tool(name, true).may_run(), "{name}");
        assert_eq!(weigh_call(&grant(name, ToolUse::Runs), &[]), Ok(Weight::Asks), "{name}");
    }
}

#[test]
fn what_is_stored_is_what_was_approved() {
    let mission = mission();
    assert_eq!(Mission::read(&mission.to_json()), Ok(mission.clone()));
    let mut extra: Value = serde_json::from_str(&mission.to_json()).unwrap();
    extra["bebas"] = json!(true);
    assert_eq!(Mission::read(&extra.to_string()), Err(MissionError::Unreadable));

    let bad = |change: fn(&mut Mission)| {
        let mut mission = self::mission();
        change(&mut mission);
        mission.check().unwrap_err()
    };
    assert_eq!(bad(|m| m.goal = " \n".into()), MissionError::BadGoal);
    assert_eq!(bad(|m| m.goal = "a\u{202e}b".into()), MissionError::BadGoal);
    assert_eq!(bad(|m| m.doors.clear()), MissionError::BadDoors);
    assert_eq!(bad(|m| m.doors.push(door("catatan"))), MissionError::BadDoors);
    assert_eq!(bad(|m| m.doors.extend([door("tiga"), door("empat")])), MissionError::BadDoors);
    assert_eq!(bad(|m| m.doors[0].host = "localhost".into()), MissionError::BadDoors);
    assert_eq!(bad(|m| m.doors[0].host = "10.0.0.1".into()), MissionError::BadDoors);
    assert_eq!(bad(|m| m.calls = 0), MissionError::BadLimits);
    assert_eq!(bad(|m| m.calls = 61), MissionError::BadLimits);
    assert_eq!(bad(|m| m.minutes = 31), MissionError::BadLimits);
}

/// Sidik panggilan yang sama tidak bergantung pada pekerjaan atau urutan isiannya.
#[test]
fn the_same_call_is_recognised() {
    let one = same_call("catatan", "search", &json!({ "a": 1, "b": 2 }));
    assert_eq!(one, same_call("catatan", "search", &serde_json::from_str(r#"{"b":2,"a":1}"#).unwrap()));
    assert_ne!(one, same_call("surat", "search", &json!({ "a": 1, "b": 2 })));
}
