//! Pantauan: satu persetujuan, tiap kali melihat, dan akhirnya.
//!
//! Kasusnya dibaca dari database, lalu dinilai gerbang yang sebenarnya. Yang ditiru hanya keadaan OS.

mod common;

use std::cell::{Cell, RefCell};

use common::{Studio, T0};
use cosmus_approval::{
    Action, App, Denied, Live, Lock, SeenApp, SeenElement, Session, Signer, Spot, StepScope, Stop, Target,
    Until, Vigil, authorize_vigil,
};
use cosmus_domain::{
    automation::{ActionKey, Platform, SEEN_TEXT_MS, VigilStatus},
    inbox::{Category, SourceKey},
    new_id,
    work::Role,
};
use cosmus_notifications::Policy;
use cosmus_storage_sqlite::{Actor, NewProof, News, Place, StoreError, VigilEnd, VigilRun, Workspace};

const EPOCH: i64 = 3;
const MINUTE: i64 = 60_000;
const HERE: NewProof<'static> = NewProof { method: "os_local_auth", age_ms: 0 };
const LINE: &str = "Membangun selesai dalam 40 detik";

struct Desk {
    studio: Studio,
    target: Target,
    /// Waktu sekarang, dalam milidetik sesudah T0.
    after: Cell<i64>,
    failed: RefCell<Option<StoreError>>,
}

impl Desk {
    fn new() -> Self {
        let studio = Studio::new();
        let signer = Signer::Team("ABCDE12345".into());
        let app = App { platform: Platform::MacOs, id: "com.contoh.terminal".into(), signer };
        let id = studio.ws.add_target(&studio.at(0), &app, "Terminal").unwrap();
        studio.ws.enable_target(&studio.at(0), &id, 1, &[ActionKey::ScreenRead], &HERE).unwrap();
        let target = Target { id, name: "Terminal".into(), app, grant_version: 2 };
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

    fn vigil(&self) -> Vigil {
        let until = Until::Appears { texts: vec!["selesai".into()] };
        let action = Action::ScreenRead { window: None };
        Vigil { target: self.target.clone(), action, until, minutes: 60 }
    }

    fn start(&self, id: &str, vigil: &Vigil, proof: &NewProof<'_>) -> Result<(), StoreError> {
        self.ws().start_vigil(&self.me(), id, vigil, EPOCH, proof)
    }

    fn started(&self) -> String {
        let id = new_id();
        self.start(&id, &self.vigil(), &HERE).unwrap();
        id
    }

    /// Satu kali melihat, lewat gerbang yang sebenarnya.
    fn look(&self, id: &str) -> Result<(), Denied> {
        authorize_vigil(self.ws().vigil_case(id).unwrap(), self).map(drop)
    }

    fn seen(&self, id: &str) -> VigilRun {
        self.ws().vigils(10).unwrap().into_iter().find(|vigil| vigil.id == id).unwrap()
    }

    fn end(&self, id: &str, end: VigilEnd<'_>) {
        self.ws().end_vigil(id, end, self.now()).unwrap();
    }

    fn news(&self, after: i64) -> News {
        self.ws().news(after).unwrap().0
    }
}

impl Live for Desk {
    fn now_ms(&self) -> i64 {
        self.now()
    }
    fn stop(&self) -> Stop {
        Stop { is_engaged: true, epoch: EPOCH + 1 }
    }
    fn call(&self) -> Stop {
        Stop { is_engaged: false, epoch: EPOCH }
    }
    fn session(&self) -> Option<Session> {
        Some(Session { id: "s-1".into(), is_fresh: true })
    }
    fn lock(&self) -> Lock {
        Lock { is_os_interactive: true, is_app_unlocked: false }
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
    fn element(&self, _: &Action) -> Option<SeenElement> {
        Some(SeenElement {
            matches: 1,
            is_secret: false,
            can_do: true,
            label: None,
            window: None,
            around: None,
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
        self.ws().look_vigil(scope, self.now()).map_err(|error| {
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

/// Satu persetujuan berlaku untuk banyak kali melihat, sampai syaratnya terpenuhi atau waktunya habis.
#[test]
fn one_approval_lasts_until_it_is_met_or_over() {
    let desk = Desk::new();
    let id = desk.started();
    let begun = desk.now();
    for looks in 1..=3 {
        desk.wait(15_000);
        desk.look(&id).unwrap();
        let seen = desk.seen(&id);
        assert_eq!((seen.looks, seen.looked_at_ms), (looks, Some(desk.now())));
    }
    desk.end(&id, VigilEnd::Met(LINE));
    let seen = desk.seen(&id);
    assert_eq!((seen.status, seen.seen.as_deref(), seen.code), (VigilStatus::Met, Some(LINE), None));
    assert_eq!((seen.started_at_ms, seen.ended_at_ms), (begun, Some(desk.now())));
    assert_eq!(seen.vigil, desk.vigil());
    assert!(matches!(desk.ws().vigil_case(&id), Err(StoreError::InvalidState)), "tidak dilihat lagi");
    let again = desk.ws().end_vigil(&id, VigilEnd::Expired, desk.now());
    assert!(matches!(again, Err(StoreError::InvalidState)), "berakhir satu kali");

    let id = desk.started();
    desk.wait(60 * MINUTE);
    assert_eq!(desk.look(&id), Err(Denied::BudgetExceeded));
    assert_eq!(desk.seen(&id).looks, 0);
}

#[test]
fn starting_needs_the_person_and_an_app_that_has_not_changed() {
    let desk = Desk::new();
    let late = NewProof { method: "os_local_auth", age_ms: 5 * MINUTE };
    assert_eq!(denied(desk.start(&new_id(), &desk.vigil(), &late)), Denied::PresenceRequired);

    let mut older = desk.vigil();
    older.target.grant_version = 1;
    assert_eq!(denied(desk.start(&new_id(), &older, &HERE)), Denied::TargetChanged);
    let mut other = desk.vigil();
    other.target.app.id = "com.contoh.lain".into();
    assert_eq!(denied(desk.start(&new_id(), &other, &HERE)), Denied::TargetChanged);
    let control = cosmus_approval::Control {
        kind: cosmus_approval::ControlKind::TextArea,
        identifier: None,
        label: Some("Isi".into()),
        window: None,
        origin: None,
    };
    let field = Vigil { action: Action::Read { control }, ..desk.vigil() };
    assert_eq!(denied(desk.start(&new_id(), &field, &HERE)), Denied::TargetDisabled, "belum diizinkan");
    let typed = Vigil { action: Action::Launch, ..desk.vigil() };
    assert!(matches!(desk.start(&new_id(), &typed, &HERE), Err(StoreError::InvalidText)));

    desk.ws().disable_target(&desk.me(), &desk.target.id, 2).unwrap();
    assert_eq!(denied(desk.start(&new_id(), &desk.vigil(), &HERE)), Denied::TargetDisabled);
    assert_eq!(desk.studio.count("vigils"), 0);
}

#[test]
fn a_repeated_request_starts_one_and_there_is_a_limit() {
    let desk = Desk::new();
    let id = desk.started();
    desk.start(&id, &desk.vigil(), &HERE).unwrap();
    assert_eq!(desk.studio.count("vigils"), 1, "permintaan yang sama tidak memulai yang kedua");
    desk.started();
    desk.started();
    assert_eq!(denied(desk.start(&new_id(), &desk.vigil(), &HERE)), Denied::RunActive);
    desk.ws().stop_vigil(&desk.me(), &id).unwrap();
    desk.started();
    assert_eq!(desk.ws().watching().unwrap().len(), 3);
}

/// Izin yang dicabut di tengah jalan mengakhiri pembacaannya sebelum tempatnya dilihat lagi.
#[test]
fn a_changed_permission_stops_the_next_look() {
    let desk = Desk::new();
    let id = desk.started();
    desk.look(&id).unwrap();
    desk.ws().disable_target(&desk.me(), &desk.target.id, 2).unwrap();
    assert_eq!(desk.look(&id), Err(Denied::TargetDisabled));
    desk.ws().enable_target(&desk.me(), &desk.target.id, 3, &[ActionKey::ScreenRead], &HERE).unwrap();
    assert_eq!(desk.look(&id), Err(Denied::TargetChanged), "izin yang baru butuh persetujuan baru");

    let id = desk.started_with_version(4);
    desk.look(&id).unwrap();
    let other = desk.studio.member("lain", "owner");
    let lower = "UPDATE workspace_members SET role = 'reviewer' WHERE principal_id <> ?1";
    desk.ws().connection().execute(lower, [&other.id]).unwrap();
    assert_eq!(desk.look(&id), Err(Denied::ApproverNotAllowed));
    assert_eq!(desk.seen(&id).looks, 1);
}

/// Yang diubah langsung di database tidak lolos gerbangnya.
#[test]
fn a_changed_row_is_refused() {
    let desk = Desk::new();
    let id = desk.started();
    let other = Vigil { until: Until::Appears { texts: vec!["sandi".into()] }, ..desk.vigil() };
    let conn = desk.ws().connection();
    conn.execute_batch("DROP TRIGGER vigils_immutable").unwrap();
    conn.execute("UPDATE vigils SET vigil_json = ?1", [other.to_json()]).unwrap();
    assert_eq!(desk.look(&id), Err(Denied::PlanChanged));
    conn.execute("UPDATE vigils SET vigil_json = ?1", [desk.vigil().to_json()]).unwrap();
    conn.execute_batch("UPDATE vigils SET ends_at_ms = ends_at_ms + 1").unwrap();
    assert_eq!(desk.look(&id), Err(Denied::PlanChanged));
}

/// Yang sedang tidak terlihat menyebut alasannya, dan alasannya hilang begitu terlihat lagi.
#[test]
fn a_place_out_of_sight_says_why() {
    let desk = Desk::new();
    let id = desk.started();
    assert!(desk.ws().miss_vigil(&id, "element_missing").unwrap());
    assert!(!desk.ws().miss_vigil(&id, "element_missing").unwrap(), "alasan yang sama tidak baru");
    assert_eq!(desk.seen(&id).code.as_deref(), Some("element_missing"));
    desk.look(&id).unwrap();
    assert_eq!(desk.seen(&id).code, None);
    desk.ws().miss_vigil(&id, "device_locked").unwrap();
    desk.end(&id, VigilEnd::Expired);
    let seen = desk.seen(&id);
    assert_eq!((seen.status, seen.code.as_deref()), (VigilStatus::Expired, Some("device_locked")));
}

/// Kabarnya membedakan yang terpenuhi, yang berakhir sendiri, dan yang dihentikan orangnya.
#[test]
fn only_what_the_person_did_not_do_is_news() {
    let desk = Desk::new();
    desk.ws().ensure_sources(&[SourceKey::Cosmus], T0).unwrap();
    let policy = Policy { keeps_summary: true, ..Policy::of(SourceKey::Cosmus) };
    desk.ws().configure_source(&desk.me(), SourceKey::Cosmus, true, &policy).unwrap();
    let start = desk.ws().journal_end().unwrap();
    let (met, over, stopped) = (desk.started(), desk.started(), desk.started());
    assert_eq!(desk.news(start), News::default());
    desk.look(&met).unwrap();
    desk.end(&met, VigilEnd::Met(LINE));
    desk.end(&over, VigilEnd::Expired);
    desk.ws().stop_vigil(&desk.me(), &stopped).unwrap();
    assert_eq!(desk.news(start), News { sighted: 1, unsighted: 1, ..News::default() });

    desk.ws().receive_own(12, desk.now()).unwrap();
    let mut inbox: Vec<_> = desk.ws().notifications(10).unwrap();
    inbox.sort_by_key(|notice| notice.category.as_str());
    let kinds: Vec<_> = inbox.iter().map(|notice| notice.category).collect();
    assert_eq!(kinds, [Category::VigilEnded, Category::VigilMet]);
    assert_eq!(inbox[1].subject, Some(Place::Vigil { id: met }));
    let summary = format!("{inbox:?}");
    assert!(summary.contains("Terminal") && !summary.contains(LINE), "{summary}");
}

/// Yang ditinggal proses sebelumnya berakhir, karena tidak ada yang tahu apa yang muncul selama itu.
#[test]
fn a_restart_ends_what_was_watched() {
    let mut desk = Desk::new();
    let id = desk.started();
    desk.look(&id).unwrap();
    desk.studio.reopen();
    assert_eq!(desk.ws().close_vigils("restarted", desk.now()).unwrap(), 1);
    let seen = desk.seen(&id);
    assert_eq!((seen.status, seen.code.as_deref()), (VigilStatus::Stopped, Some("restarted")));
    assert_eq!(desk.ws().close_vigils("restarted", desk.now()).unwrap(), 0);
}

/// Baris yang cocok hilang sesudah tujuh hari. Catatan pantauannya tetap ada, dan jurnalnya tidak pernah memuat isinya.
#[test]
fn the_matching_line_goes_after_a_week() {
    let desk = Desk::new();
    let id = desk.started();
    desk.look(&id).unwrap();
    desk.end(&id, VigilEnd::Met(&"x".repeat(1_000)));
    assert_eq!(desk.seen(&id).seen.unwrap().len(), 300);
    let of = |table: &str, column: &str| -> String {
        let sql = format!("SELECT group_concat({column}, ' ') FROM {table}");
        desk.ws().connection().query_row(&sql, [], |row| row.get(0)).unwrap()
    };
    let journals = of("event_journal", "payload_json") + &of("audit_events", "details_json");
    assert!(journals.contains("vigil_digest"));
    assert!(!journals.contains("xxx") && !journals.contains("selesai"), "{journals}");
    desk.ws().purge_seen_text(desk.now() + SEEN_TEXT_MS).unwrap();
    assert!(desk.seen(&id).seen.is_some());
    desk.ws().purge_seen_text(desk.now() + SEEN_TEXT_MS + 1).unwrap();
    let seen = desk.seen(&id);
    assert_eq!((seen.status, seen.seen), (VigilStatus::Met, None));
}

impl Desk {
    fn started_with_version(&self, version: u32) -> String {
        let (id, mut vigil) = (new_id(), self.vigil());
        vigil.target.grant_version = version;
        self.start(&id, &vigil, &HERE).unwrap();
        id
    }
}
