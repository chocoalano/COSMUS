//! Kendali AI: satu persetujuan untuk satu tujuan, dan gerbang untuk tiap langkah yang dipilih model.

mod common;

use common::{
    NOW, PERSON, RUN, Recorder, SESSION, STEP, World, app, control, press_button, read, reply, send, target,
    write,
};
use cosmus_approval::{
    Action, ApprovedStep, Around, Consent, ControlCase, ControlKind, Denied, Digest, Frame, Mandate,
    MandateError, Manner, Mark, Pane, Place, Proof, SeenElement, Session, Spot, Step, Taken, Way, Weight,
    authorize_control, control_digest, weigh,
};
use cosmus_domain::{
    automation::{ActionKey, Purpose},
    work::Role,
};

fn mandate() -> Mandate {
    Mandate {
        goal: "Catat stok gudang di laporan".into(),
        target: target(),
        model: "gpt-uji".into(),
        guest: None,
        manner: Manner::Acts,
        is_recorded: false,
        host: Some("api.contoh.id".into()),
        steps: 25,
        minutes: 10,
    }
}

fn consent(purpose: Purpose, subject: &str, at_ms: i64) -> Consent {
    Consent {
        principal_id: PERSON.into(),
        session_id: SESSION.into(),
        at_ms,
        proof: Proof {
            purpose,
            subject: subject.into(),
            principal_id: PERSON.into(),
            session_id: SESSION.into(),
            verified_at_ms: at_ms - 1_000,
            expires_at_ms: at_ms + 200_000,
        },
    }
}

fn case(world: &World, action: Action) -> ControlCase {
    let (mandate, step) = (mandate(), Step { target: target(), action, wait_s: None, taken: None });
    let mandate_digest = mandate.digest();
    ControlCase {
        run_id: RUN.into(),
        step_id: STEP.into(),
        mandate,
        mandate_digest,
        epoch: 7,
        given: consent(Purpose::AutomationRun, RUN, NOW - 60_000),
        step_digest: control_digest(&mandate_digest, STEP, &step),
        step,
        done: 3,
        waited_ms: 0,
        consent: None,
        is_guest_known: false,
        grant: world.case.grant.clone(),
    }
}

/// Langkah biasa di aplikasi yang disetujui, dan dunianya.
fn ready(action: Action) -> (World, ControlCase) {
    let world = World::of(action.clone());
    let case = case(&world, action);
    (world, case)
}

fn redone(case: &mut ControlCase) {
    case.mandate_digest = case.mandate.digest();
    case.step_digest = control_digest(&case.mandate_digest, &case.step_id, &case.step);
}

fn tried(world: &World, case: &ControlCase) -> Result<ApprovedStep, Denied> {
    authorize_control(case.clone(), world)
}

fn allowed(case: &mut ControlCase) {
    case.consent = Some(consent(Purpose::ExternalSend, STEP, NOW - 5_000));
}

fn mark(text: &str) -> Mark {
    Mark { text: text.into(), window: None }
}

#[test]
fn ordinary_steps_run_on_the_one_approval() {
    let ordinary = [
        Action::Launch,
        Action::Focus { window: None },
        read(),
        write("Stok 40"),
        press_button("Buka laporan"),
        press_button("Berikutnya"),
        press_button("Batal"),
        Action::ScreenRead { window: None },
        Action::ScreenPress { mark: mark("Laporan harian"), expect: None },
        Action::ScreenType { mark: mark("Cari"), place: Place::On, value: "gudang".into() },
        Action::ScreenScroll { window: None, pane: Pane::Middle, way: Way::Down, pages: 2 },
        Action::ScreenTour { window: None, names: vec!["Tim Gudang".into()], way: Way::Up, pages: 1 },
    ];
    let mut hand = Recorder::default();
    for action in ordinary {
        let (world, case) = ready(action.clone());
        let step = tried(&world, &case).unwrap_or_else(|denied| panic!("{action:?}: {denied}"));
        assert_eq!((step.scope().run_id.as_str(), step.scope().step_run_id.as_str()), (RUN, STEP));
        assert_eq!(world.consumed.get(), 1);
        hand.perform(step);
        assert_eq!(hand.effects.last(), Some(&action));
    }
}

#[test]
fn what_reaches_others_waits_for_an_answer() {
    let asked = [
        send(),
        press_button("Simpan"),
        press_button("Bagikan tautan"),
        press_button("Kirim ulang"),
        press_button("OK"),
        press_button("Publish now"),
        Action::ScreenPress { mark: mark("Kirim"), expect: None },
        reply("Baik, besok dikirim"),
    ];
    for action in asked {
        let (world, mut case) = ready(action.clone());
        assert_eq!(tried(&world, &case).unwrap_err(), Denied::ApprovalRequired, "{action:?}");
        assert_eq!(world.consumed.get(), 0);
        allowed(&mut case);
        assert!(tried(&world, &case).is_ok(), "{action:?}");
    }
}

/// Jawaban atas sebuah dialog ditanyakan apa pun namanya, kecuali yang hanya menutupnya.
#[test]
fn a_dialog_is_answered_by_the_person() {
    for (label, is_asked) in [("Lihat", true), ("Batal", false), ("Tutup", false)] {
        let (mut world, case) = ready(press_button(label));
        let texts = vec!["Lihat perubahan dulu?".into()];
        world.element.as_mut().unwrap().around = Some(Around { frame: Frame::Dialog, texts });
        assert_eq!(tried(&world, &case).err(), is_asked.then_some(Denied::ApprovalRequired), "{label}");
    }
}

/// Persetujuan orangnya tidak membuka yang terlarang, sama seperti di workflow.
#[test]
fn paying_deleting_and_signing_in_are_refused_whatever_was_answered() {
    let harm = |label: &str, texts: &[&str]| {
        let (mut world, mut case) = ready(press_button("Lanjutkan"));
        case.step.action = press_button(label);
        let element = world.element.as_mut().unwrap();
        element.label = Some(label.into());
        let texts = texts.iter().map(|text| (*text).to_owned()).collect();
        element.around = Some(Around { frame: Frame::Dialog, texts });
        redone(&mut case);
        allowed(&mut case);
        (tried(&world, &case).unwrap_err(), world.consumed.get())
    };
    // Nama yang terlarang tidak bisa menjadi langkah sama sekali.
    for label in ["Bayar", "Hapus akun", "Masuk", "Izinkan", "Transfer"] {
        assert_eq!(harm(label, &["Yakin?"]), (Denied::StepChanged, 0), "{label}");
    }
    assert_eq!(harm("Lanjutkan", &["Hapus 12 file secara permanen?"]), (Denied::ProhibitedHere, 0));
    assert_eq!(harm("OK", &["Bayar Rp 500.000"]), (Denied::ProhibitedHere, 0));
    assert_eq!(harm("OK", &[]), (Denied::ImpactUnknown, 0));
}

/// Yang terlarang ditolak sebelum orangnya ditanya, supaya tidak ada pertanyaan yang jawabannya tidak berarti.
#[test]
fn what_is_forbidden_is_never_asked() {
    let (mut world, _) = ready(press_button("OK"));
    let element = world.element.as_mut().unwrap();
    element.label = Some("OK".into());
    element.around = Some(Around { frame: Frame::Dialog, texts: vec!["Bayar Rp 500.000".into()] });
    assert_eq!(weigh(&press_button("OK"), element), Err(Denied::ProhibitedHere));
    element.around = Some(Around { frame: Frame::Dialog, texts: vec!["Kirim laporan?".into()] });
    assert_eq!(weigh(&press_button("OK"), element), Ok(Weight::Asks));
}

#[test]
fn a_field_that_holds_a_secret_is_never_filled() {
    for label in ["Kata sandi", "PIN baru", "Kode OTP", "Card number", "Nomor kartu"] {
        let action =
            Action::SetText { control: control(ControlKind::TextField, label), value: "1234".into() };
        let (world, mut case) = ready(action);
        allowed(&mut case);
        assert_eq!(tried(&world, &case).unwrap_err(), Denied::SecretField, "{label}");
    }
    let (mut world, case) = ready(write("x"));
    world.element.as_mut().unwrap().is_secret = true;
    assert_eq!(tried(&world, &case).unwrap_err(), Denied::SecretField);
}

type Spoil = fn(&mut World, &mut ControlCase);

const OTHER: Digest = Digest::from_bytes([9; 32]);

const SPOILERS: &[(&str, Spoil, Denied)] = &[
    ("otomasi dihentikan", |w, _| w.stop.is_engaged = true, Denied::Stopped),
    ("dihentikan lalu dilepas", |w, _| w.stop.epoch = 8, Denied::Stopped),
    ("sesi tidak segar", |w, _| w.session.as_mut().unwrap().is_fresh = false, Denied::SessionNotFresh),
    (
        "sesi berganti",
        |w, _| w.session = Some(Session { id: "sesi-2".into(), is_fresh: true }),
        Denied::SessionChanged,
    ),
    (
        "jawaban dari sesi lain",
        |_, c| c.consent.as_mut().unwrap().session_id = "lain".into(),
        Denied::SessionChanged,
    ),
    ("komputer terkunci", |w, _| w.lock.is_os_interactive = false, Denied::DeviceLocked),
    ("COSMUS terkunci", |w, _| w.lock.is_app_unlocked = false, Denied::DeviceLocked),
    ("tidak berhak lagi", |w, _| w.role = Some(Role::Operator), Denied::ApproverNotAllowed),
    (
        "dijawab orang lain",
        |_, c| c.consent.as_mut().unwrap().principal_id = "budi".into(),
        Denied::ApproverNotAllowed,
    ),
    ("tujuannya diganti", |_, c| c.mandate.goal.push('x'), Denied::PlanChanged),
    ("batas langkahnya dinaikkan", |_, c| c.mandate.steps = 60, Denied::PlanChanged),
    ("tujuan pengirimannya diganti", |_, c| c.mandate.host = None, Denied::PlanChanged),
    (
        "batas di luar yang boleh",
        |_, c| {
            c.mandate.steps = 61;
            redone(c);
        },
        Denied::PlanChanged,
    ),
    (
        "agen coding yang sudah dicabut",
        |_, c| {
            (c.mandate.guest, c.mandate.host) = (Some("g-1".into()), None);
            redone(c);
        },
        Denied::GuestRemoved,
    ),
    (
        "agen coding yang tidak disebut persetujuannya",
        |_, c| c.mandate.guest = Some("g-1".into()),
        Denied::PlanChanged,
    ),
    ("langkahnya diganti", |_, c| c.step.action = read(), Denied::StepChanged),
    ("digest langkahnya lain", |_, c| c.step_digest = OTHER, Denied::StepChanged),
    (
        "langkah untuk aplikasi lain",
        |_, c| {
            c.step.target.id = "tg-2".into();
            redone(c);
        },
        Denied::StepChanged,
    ),
    (
        "nilainya dari langkah lain",
        |_, c| {
            c.step.taken = Some(Taken { name: "Isi".into(), number: 1 });
            redone(c);
        },
        Denied::StepChanged,
    ),
    (
        "sesinya tanpa bukti yang cocok",
        |_, c| c.given.proof.subject = "run-2".into(),
        Denied::PresenceRequired,
    ),
    (
        "bukti sesi untuk hal lain",
        |_, c| c.given.proof.purpose = Purpose::GrantTarget,
        Denied::PresenceRequired,
    ),
    (
        "bukti sesi sudah lewat saat disetujui",
        |_, c| c.given.proof.expires_at_ms = c.given.at_ms,
        Denied::PresenceRequired,
    ),
    ("izin aplikasinya dimatikan", |_, c| c.grant.is_enabled = false, Denied::TargetDisabled),
    ("aksinya tidak diizinkan", |_, c| c.grant.allowed = vec![ActionKey::Read], Denied::TargetDisabled),
    ("izin aplikasinya berubah", |_, c| c.grant.version = 5, Denied::TargetChanged),
    ("alat pengembang", |w, _| w.app.as_mut().unwrap().is_developer_tool = true, Denied::TargetBlocked),
    ("dua salinan berjalan", |w, _| w.app.as_mut().unwrap().copies = 2, Denied::TargetAmbiguous),
    ("izin OS dicabut", |w, _| w.is_permitted = false, Denied::PermissionMissing),
    ("tombolnya kembar", |w, _| w.element.as_mut().unwrap().matches = 2, Denied::ElementAmbiguous),
    (
        "tombolnya berganti nama",
        |w, _| w.element.as_mut().unwrap().label = Some("Kirim ke semua".into()),
        Denied::TargetChanged,
    ),
    ("belum dijawab", |_, c| c.consent = None, Denied::ApprovalRequired),
    ("dijawab di masa depan", |_, c| c.consent.as_mut().unwrap().at_ms = NOW + 1, Denied::ApprovalExpired),
    (
        "jawaban untuk langkah lain",
        |_, c| c.consent.as_mut().unwrap().proof.subject = "step-9".into(),
        Denied::PresenceRequired,
    ),
    (
        "jawaban dengan bukti sesinya",
        |_, c| c.consent.as_mut().unwrap().proof.purpose = Purpose::AutomationRun,
        Denied::PresenceRequired,
    ),
    (
        "jawabannya sudah lama",
        |_, c| c.consent.as_mut().unwrap().proof.verified_at_ms = NOW - 300_001,
        Denied::PresenceRequired,
    ),
    ("langkahnya habis", |_, c| c.done = 25, Denied::BudgetExceeded),
    (
        "waktunya habis",
        |_, c| c.given = consent(Purpose::AutomationRun, RUN, NOW - 600_001),
        Denied::BudgetExceeded,
    ),
    ("waktu tunggunya negatif", |_, c| c.waited_ms = -1, Denied::BudgetExceeded),
    ("otomasi lain berjalan", |w, _| w.other_runs = 1, Denied::RunActive),
    ("database menolak", |w, _| w.consume = Err(Denied::ApprovalRequired), Denied::ApprovalRequired),
];

#[test]
fn each_condition_can_refuse_on_its_own() {
    for (name, spoil, expected) in SPOILERS {
        let (mut world, mut case) = ready(send());
        allowed(&mut case);
        assert!(tried(&world, &case).is_ok());
        world.consumed.set(0);
        spoil(&mut world, &mut case);
        assert_eq!(tried(&world, &case).err(), Some(*expected), "{name}");
        assert_eq!(world.consumed.get(), usize::from(*name == "database menolak"), "{name}");
    }
}

/// Menunggu jawaban tidak menghabiskan waktu kerjanya, tetapi sesinya tetap berakhir pada batas terpanjangnya.
#[test]
fn waiting_for_an_answer_does_not_use_up_the_time() {
    let (world, mut case) = ready(write("x"));
    case.given = consent(Purpose::AutomationRun, RUN, NOW - 900_000);
    case.waited_ms = 400_000;
    assert!(tried(&world, &case).is_ok());
    case.given = consent(Purpose::AutomationRun, RUN, NOW - 1_800_001);
    case.waited_ms = 1_700_000;
    assert_eq!(tried(&world, &case).unwrap_err(), Denied::BudgetExceeded);
}

#[test]
fn a_moved_target_is_refused() {
    let press = Action::ScreenPress { mark: mark("Laporan harian"), expect: None };
    let (mut world, case) = ready(press);
    let spot = Spot { window: 1, size: (800, 600), at: (100, 100) };
    world.element.as_mut().unwrap().spot = Some(Spot { at: (100, 300), ..spot });
    world.asked_spot = Some(spot);
    assert_eq!(tried(&world, &case).unwrap_err(), Denied::TargetMoved);
}

#[test]
fn a_browser_is_only_read() {
    let mut chrome = app();
    chrome.id = "com.google.Chrome".into();
    // Alamat situsnya membuat langkah yang sama boleh di workflow, yang disusun dan disetujui orangnya sendiri.
    let mut on_site = write("x");
    if let Action::SetText { control, .. } = &mut on_site {
        control.origin = Some("https://toko.contoh.id".into());
    }
    let refused = [(write("x"), Denied::TargetBlocked), (on_site, Denied::StepChanged)];
    for (action, denied) in [(read(), None)].into_iter().chain(refused.map(|(action, no)| (action, Some(no))))
    {
        let (mut world, mut case) = ready(action);
        world.app.as_mut().unwrap().signer = Some(chrome.signer.clone());
        (case.mandate.target.app, case.step.target.app) = (chrome.clone(), chrome.clone());
        case.grant.app = chrome.clone();
        redone(&mut case);
        allowed(&mut case);
        assert_eq!(tried(&world, &case).err(), denied);
    }
}

#[test]
fn a_mandate_survives_storage_and_refuses_what_it_does_not_know() {
    let mandate = mandate();
    assert_eq!(mandate.check(), Ok(()));
    assert_eq!(Mandate::read(&mandate.to_json()), Ok(mandate.clone()));
    let extra = mandate.to_json().replacen('{', "{\"bebas\":true,", 1);
    assert_eq!(Mandate::read(&extra), Err(MandateError::Unreadable));

    let spoiled = |spoil: fn(&mut Mandate)| {
        let mut mandate = mandate.clone();
        spoil(&mut mandate);
        mandate.check()
    };
    assert_eq!(spoiled(|m| m.goal = "  ".into()), Err(MandateError::BadGoal));
    assert_eq!(spoiled(|m| m.goal = "x".repeat(2_001)), Err(MandateError::BadGoal));
    assert_eq!(spoiled(|m| m.steps = 0), Err(MandateError::BadLimits));
    assert_eq!(spoiled(|m| m.minutes = 31), Err(MandateError::BadLimits));
    assert_eq!(spoiled(|m| m.target.app.id = "com.apple.Terminal".into()), Err(MandateError::Blocked));
    assert_eq!(spoiled(|m| m.host = Some("a\u{202E}b".into())), Err(MandateError::Unreadable));
}

/// Dampaknya tidak bisa diketahui, jadi orangnya juga tidak bisa menilainya.
#[test]
fn an_unnamed_button_is_never_pressed() {
    let seen = SeenElement {
        matches: 1,
        is_secret: false,
        can_do: true,
        label: None,
        window: None,
        around: Some(Around { frame: Frame::Window, texts: vec!["Laporan".into()] }),
        ..SeenElement::default()
    };
    let press = Action::Invoke { control: control(ControlKind::Button, ""), expect: None };
    assert_eq!(weigh(&press, &seen), Err(Denied::ImpactUnknown));
}

/// Mode penunjuk tidak pernah memperoleh izin menjalankan apa pun, juga untuk langkah yang biasanya berjalan sendiri dan
/// juga bila ada jawaban orangnya.
#[test]
fn a_session_that_only_points_never_gets_a_permit() {
    for action in [press_button("Lanjut"), write("Stok 40"), read()] {
        let world = World::of(action.clone());
        let mut case = case(&world, action);
        case.mandate.manner = Manner::Points;
        case.mandate_digest = case.mandate.digest();
        case.step_digest = control_digest(&case.mandate_digest, STEP, &case.step);
        case.consent = Some(consent(Purpose::ExternalSend, STEP, NOW - 1_000));
        assert_eq!(authorize_control(case, &world).unwrap_err(), Denied::ApprovalRequired);
    }
}

/// Sesi biasa yang sudah tersimpan tetap terbaca dan digest-nya tidak berubah. Dua cara bekerja tidak pernah sama.
#[test]
fn the_manner_is_part_of_what_was_approved() {
    let acts = mandate();
    let points = Mandate { manner: Manner::Points, ..mandate() };
    assert!(!acts.to_json().contains("manner"), "{}", acts.to_json());
    assert_ne!(acts.digest(), points.digest());
    for kept in [acts, points] {
        assert_eq!(Mandate::read(&kept.to_json()).unwrap(), kept);
    }
}

/// T161: rekamannya bagian dari yang disetujui, dan sesi lama yang tersimpan digest-nya tidak berubah.
#[test]
fn a_recording_is_part_of_what_was_approved() {
    let plain = mandate();
    let recorded = Mandate { is_recorded: true, ..mandate() };
    assert!(!plain.to_json().contains("recorded"), "{}", plain.to_json());
    assert_ne!(plain.digest(), recorded.digest());
    assert_eq!(Mandate::read(&recorded.to_json()), Ok(recorded));
}

/// T156 dan T157: sesi agen coding lewat gerbang yang sama, dan hanya bertindak tanpa alamat lain.
#[test]
fn a_coding_agent_gets_no_other_rules_than_a_model() {
    let hosted = |case: &mut ControlCase| {
        (case.mandate.guest, case.mandate.host) = (Some("g-1".into()), None);
        case.is_guest_known = true;
        redone(case);
    };
    let (world, mut case) = ready(read());
    hosted(&mut case);
    assert!(tried(&world, &case).is_ok());

    let (world, mut case) = ready(reply("Siap"));
    hosted(&mut case);
    assert_eq!(tried(&world, &case).unwrap_err(), Denied::ApprovalRequired, "yang mengirim tetap ditanya");

    let of = |change: &dyn Fn(&mut Mandate)| {
        let mut mandate = Mandate { guest: Some("g-1".into()), host: None, ..mandate() };
        change(&mut mandate);
        mandate.check()
    };
    assert_eq!(of(&|_| {}), Ok(()));
    assert_eq!(of(&|m| m.host = Some("api.contoh.id".into())), Err(MandateError::Unreadable));
    assert_eq!(of(&|m| m.manner = Manner::Points), Err(MandateError::Unreadable));
    assert_eq!(of(&|m| m.guest = Some(" ".into())), Err(MandateError::Unreadable));
    let (plain, guest) = (mandate(), Mandate { guest: Some("g-1".into()), ..mandate() });
    assert_ne!(plain.digest(), guest.digest(), "agennya bagian dari yang disetujui");
    assert_eq!(Mandate::read(&guest.to_json()), Ok(guest));
    assert!(!plain.to_json().contains("guest"), "persetujuan lama tetap terbaca");
}
