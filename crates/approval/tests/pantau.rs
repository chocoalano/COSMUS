//! Pantau layar: satu persetujuan untuk membaca satu tempat, dan gerbang untuk tiap kali melihatnya.

mod common;

use common::{NOW, PERSON, SESSION, World, app, control, press_button, read, reply, send, target, write};
use cosmus_approval::{
    Action, ApprovedStep, Consent, ControlKind, Denied, Digest, Mark, Pane, Proof, Session, Until, Vigil,
    VigilCase, VigilError, Way, authorize_vigil,
};
use cosmus_domain::{
    automation::{ActionKey, Purpose},
    work::Role,
};

const ID: &str = "pantauan-1";
const MINUTE: i64 = 60_000;

fn appears(texts: &[&str]) -> Until {
    Until::Appears { texts: texts.iter().copied().map(Into::into).collect() }
}

fn window() -> Action {
    Action::ScreenRead { window: None }
}

fn vigil() -> Vigil {
    Vigil { target: target(), action: window(), until: appears(&["selesai"]), minutes: 120 }
}

fn consent(purpose: Purpose, subject: &str, at_ms: i64) -> Consent {
    let proof = Proof {
        purpose,
        subject: subject.into(),
        principal_id: PERSON.into(),
        session_id: SESSION.into(),
        verified_at_ms: at_ms - 1_000,
        expires_at_ms: at_ms + 200_000,
    };
    Consent { principal_id: PERSON.into(), session_id: SESSION.into(), at_ms, proof }
}

/// Pantauan yang dimulai satu jam lalu, sehingga bukti kehadirannya sendiri sudah kedaluwarsa.
fn ready(vigil: Vigil) -> (World, VigilCase) {
    let mut world = World::of(vigil.action.clone());
    world.call.epoch = 7;
    world.role = Some(Role::Owner);
    world.scope = (ID, ID);
    let given_at_ms = NOW - 60 * MINUTE;
    let case = VigilCase {
        id: ID.into(),
        digest: vigil.digest(),
        epoch: 7,
        given: consent(Purpose::AutomationRun, ID, given_at_ms),
        ends_at_ms: given_at_ms + i64::from(vigil.minutes) * MINUTE,
        grant: world.case.grant.clone(),
        vigil,
    };
    (world, case)
}

fn tried(world: &World, case: &VigilCase) -> Result<ApprovedStep, Denied> {
    authorize_vigil(case.clone(), world)
}

#[test]
fn a_place_is_read_again_on_one_approval() {
    for action in [window(), Action::ScreenRead { window: Some("Laporan".into()) }, read()] {
        let (world, case) = ready(Vigil { action: action.clone(), ..vigil() });
        for looks in 1..=3 {
            let step = tried(&world, &case).unwrap_or_else(|denied| panic!("{action:?}: {denied}"));
            assert_eq!(step.scope().step.action, action);
            assert_eq!(step.scope().step_run_id, ID);
            assert_eq!(world.consumed.get(), looks);
        }
    }
}

/// Aplikasi yang terkunci tidak menahannya, tetapi layar OS yang terkunci menahannya.
#[test]
fn only_the_lock_of_the_mac_holds_it_back() {
    let (mut world, case) = ready(vigil());
    world.lock.is_app_unlocked = false;
    assert!(tried(&world, &case).is_ok());
    world.lock.is_os_interactive = false;
    assert_eq!(tried(&world, &case).unwrap_err(), Denied::DeviceLocked);
}

type Break = fn(&mut World, &mut VigilCase);

#[test]
fn every_change_since_the_approval_closes_it() {
    let cases: &[(&str, Denied, Break)] = &[
        ("dihentikan", Denied::Stopped, |world, _| world.call.is_engaged = true),
        ("pernah dihentikan", Denied::Stopped, |world, _| world.call.epoch = 8),
        ("sesi hilang", Denied::SessionNotFresh, |world, _| world.session = None),
        ("sesi belum dibenarkan", Denied::SessionNotFresh, |world, _| {
            world.session = Some(Session { id: SESSION.into(), is_fresh: false });
        }),
        ("sesi lain", Denied::SessionChanged, |world, _| {
            world.session = Some(Session { id: "sesi-2".into(), is_fresh: true });
        }),
        ("peran turun", Denied::ApproverNotAllowed, |world, _| world.role = Some(Role::Reviewer)),
        ("bukan anggota", Denied::ApproverNotAllowed, |world, _| world.role = None),
        ("syaratnya diganti", Denied::PlanChanged, |_, case| case.vigil.until = appears(&["sandi"])),
        ("tempatnya diganti", Denied::PlanChanged, |_, case| case.vigil.action = read()),
        ("lamanya diganti", Denied::PlanChanged, |_, case| case.vigil.minutes = 480),
        ("digest lain", Denied::PlanChanged, |_, case| case.digest = Digest::parse(&"3".repeat(64)).unwrap()),
        ("bukti untuk mengirim", Denied::PresenceRequired, |_, case| {
            case.given.proof.purpose = Purpose::ExternalSend;
        }),
        ("bukti untuk pantauan lain", Denied::PresenceRequired, |_, case| {
            case.given.proof.subject = "pantauan-2".into();
        }),
        ("bukti orang lain", Denied::PresenceRequired, |_, case| {
            case.given.proof.principal_id = "budi".into();
        }),
        ("bukti sudah lewat saat dimulai", Denied::PresenceRequired, |_, case| {
            case.given.proof.expires_at_ms = case.given.at_ms;
        }),
        ("waktunya habis", Denied::BudgetExceeded, |world, case| world.now = case.ends_at_ms),
        ("jam mundur", Denied::BudgetExceeded, |world, case| world.now = case.given.at_ms - 1),
        ("batasnya dipanjangkan", Denied::PlanChanged, |_, case| case.ends_at_ms += 1),
        ("izinnya dimatikan", Denied::TargetDisabled, |_, case| case.grant.is_enabled = false),
        ("izinnya berubah", Denied::TargetChanged, |_, case| case.grant.version = 5),
        ("tidak boleh dibaca", Denied::TargetDisabled, |_, case| {
            case.grant.allowed = vec![ActionKey::Launch, ActionKey::Read];
        }),
        ("aplikasi lain dengan nama sama", Denied::TargetChanged, |world, _| {
            world.app.as_mut().unwrap().signer = None;
        }),
        ("aplikasi ditutup", Denied::TargetMissing, |world, _| world.app = None),
        ("izin merekam layar dicabut", Denied::ScreenPermissionMissing, |world, _| {
            world.can_see_screen = false;
        }),
        ("jendelanya ditutup", Denied::ElementMissing, |world, _| {
            world.element.as_mut().unwrap().matches = 0;
        }),
        ("dua jendela", Denied::ElementAmbiguous, |world, _| world.element.as_mut().unwrap().matches = 2),
        ("kolom rahasia", Denied::SecretField, |world, _| world.element.as_mut().unwrap().is_secret = true),
        ("sudah berakhir di database", Denied::ApprovalRequired, |world, _| {
            world.consume = Err(Denied::ApprovalRequired);
        }),
    ];
    for (name, denied, break_it) in cases {
        let (mut world, mut case) = ready(vigil());
        break_it(&mut world, &mut case);
        assert_eq!(tried(&world, &case).unwrap_err(), *denied, "{name}");
    }
}

/// Persetujuan yang disusun untuk aksi lain tidak pernah menjadi izin, walaupun semua digest-nya cocok.
#[test]
fn nothing_but_reading_is_ever_permitted() {
    let mark = Mark { text: "Kirim".into(), window: None };
    let others = [
        write("isi"),
        send(),
        press_button("Batal"),
        reply("Baik"),
        Action::Launch,
        Action::Focus { window: None },
        Action::ScreenPress { mark, expect: None },
        Action::ScreenScroll { window: None, pane: Pane::Middle, way: Way::Down, pages: 1 },
        Action::ScreenTour { window: None, names: vec!["Tim".into()], way: Way::Up, pages: 1 },
    ];
    for action in others {
        let vigil = Vigil { action: action.clone(), ..vigil() };
        assert_eq!(vigil.check(), Err(VigilError::BadPlace), "{action:?}");
        let (world, case) = ready(vigil);
        assert_eq!(tried(&world, &case).unwrap_err(), Denied::PlanChanged, "{action:?}");
        assert_eq!(world.consumed.get(), 0);
    }
}

#[test]
fn an_unclear_condition_is_not_accepted() {
    let long = "a".repeat(400);
    let unclear = [
        (appears(&[]), 60, VigilError::BadText),
        (appears(&["satu", "dua", "tiga", "empat"]), 60, VigilError::BadText),
        (appears(&["selesai", " "]), 60, VigilError::BadText),
        (appears(&["…"]), 60, VigilError::BadText),
        (appears(&["a"]), 60, VigilError::BadText),
        (appears(&[&long]), 60, VigilError::BadText),
        (Until::Gone { text: String::new() }, 60, VigilError::BadText),
        (appears(&["selesai"]), 0, VigilError::BadTime),
        (appears(&["selesai"]), 481, VigilError::BadTime),
        (Until::Still { minutes: 0 }, 60, VigilError::BadTime),
        (Until::Still { minutes: 61 }, 480, VigilError::BadTime),
        (Until::Still { minutes: 30 }, 30, VigilError::BadTime),
    ];
    for (until, minutes, error) in unclear {
        let vigil = Vigil { until, minutes, ..vigil() };
        assert_eq!(vigil.check(), Err(error), "{vigil:?}");
    }
    let clear = [
        (appears(&["OK"]), 1),
        (appears(&["selesai", "error", "gagal"]), 480),
        (Until::Gone { text: "Memproses".into() }, 60),
        (Until::Still { minutes: 60 }, 61),
    ];
    for (until, minutes) in clear {
        assert_eq!(Vigil { until, minutes, ..vigil() }.check(), Ok(()));
    }
    let mut blocked = vigil();
    blocked.target.app.id = "com.apple.keychainaccess".into();
    assert_eq!(blocked.check(), Err(VigilError::Blocked));
    let mut nameless = vigil();
    nameless.target.app = cosmus_approval::App { id: "bukan id".into(), ..app() };
    assert_eq!(nameless.check(), Err(VigilError::Unreadable));
}

/// Yang tersimpan dibaca kembali persis, dan isi yang tidak dikenal ditolak.
#[test]
fn what_is_stored_is_what_was_approved() {
    let field = Action::Read { control: control(ControlKind::TextArea, "Isi") };
    for vigil in [vigil(), Vigil { action: field, until: Until::Still { minutes: 5 }, ..vigil() }] {
        assert_eq!(Vigil::read(&vigil.to_json()), Ok(vigil.clone()));
        let with_more = vigil.to_json().replacen('{', "{\"tambahan\":1,", 1);
        assert_eq!(Vigil::read(&with_more), Err(VigilError::Unreadable));
    }
    assert_ne!(vigil().digest(), Vigil { minutes: 121, ..vigil() }.digest());
}
