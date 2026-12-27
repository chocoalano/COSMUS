//! Dua belas gerbang di docs/06-security.md. AC-32, AC-33, AC-34, AC-36, dan AC-38.
//!
//! Dunia awalnya sah. Tiap perusak mematahkan satu syarat dan menyebut gerbang yang harus menolaknya.

mod common;

use std::time::{Duration, Instant};

use common::{NOW, Recorder, World, app, read, reply, send, write};
use cosmus_approval::{Action, Denied, Digest, Mark, Place, Session, Signer, Stop, Way};
use cosmus_domain::{
    automation::{ActionKey, ApprovalState, Channel, Purpose, Risk},
    work::Role,
};
use proptest::prelude::*;

type Spoil = fn(&mut World);

const OTHER: Digest = Digest::from_bytes([9; 32]);

/// Gerbang, kerusakan, dan alasan penolakannya. Urutannya sama dengan urutan pemeriksaan.
const SPOILERS: &[(u8, &str, Spoil, Denied)] = &[
    (1, "otomasi dihentikan", |w| w.stop.is_engaged = true, Denied::Stopped),
    (1, "dihentikan lalu dilepas lagi", |w| w.stop.epoch = 9, Denied::Stopped),
    (1, "run diajukan sebelum penghentian", |w| w.case.epoch = 6, Denied::Stopped),
    (1, "rencana disetujui sebelum penghentian", |w| w.plan_approval().epoch = 6, Denied::Stopped),
    (1, "langkah disetujui sebelum penghentian", |w| w.step_approval().epoch = 6, Denied::Stopped),
    (2, "tidak ada sesi", |w| w.session = None, Denied::SessionNotFresh),
    (2, "sesi tidak segar", |w| w.session.as_mut().unwrap().is_fresh = false, Denied::SessionNotFresh),
    (
        2,
        "sesi berganti",
        |w| w.session = Some(Session { id: "sesi-2".into(), is_fresh: true }),
        Denied::SessionChanged,
    ),
    (2, "rencana dari sesi lain", |w| w.plan_approval().session_id = "lain".into(), Denied::SessionChanged),
    (2, "langkah dari sesi lain", |w| w.step_approval().session_id = "lain".into(), Denied::SessionChanged),
    (
        2,
        "keputusan dari sesi lain",
        |w| w.step_approval().decided.as_mut().unwrap().session_id = "lain".into(),
        Denied::SessionChanged,
    ),
    (3, "OS terkunci", |w| w.lock.is_os_interactive = false, Denied::DeviceLocked),
    (3, "aplikasi terkunci", |w| w.lock.is_app_unlocked = false, Denied::DeviceLocked),
    (4, "penyetuju bukan anggota aktif", |w| w.role = None, Denied::ApproverNotAllowed),
    (4, "penyetuju hanya operator", |w| w.role = Some(Role::Operator), Denied::ApproverNotAllowed),
    (
        4,
        "rencana disetujui orang yang tidak dikenal",
        |w| w.plan_approval().decided.as_mut().unwrap().principal_id = "budi".into(),
        Denied::ApproverNotAllowed,
    ),
    (
        4,
        "langkah disetujui orang yang tidak dikenal",
        |w| w.step_approval().decided.as_mut().unwrap().principal_id = "budi".into(),
        Denied::ApproverNotAllowed,
    ),
    (5, "isi rencana diubah", |w| w.case.plan.steps[0].target.name.push('x'), Denied::PlanChanged),
    (5, "digest rencana diubah", |w| w.case.plan_digest = OTHER, Denied::PlanChanged),
    (5, "rencana lain yang disetujui", |w| w.plan_approval().plan_digest = OTHER, Denied::PlanChanged),
    (5, "yang disetujui bukan rencananya", |w| w.plan_approval().scope_digest = OTHER, Denied::PlanChanged),
    (5, "langkah dari rencana lain", |w| w.step_approval().plan_digest = OTHER, Denied::PlanChanged),
    (5, "nomor langkah di luar rencana", |w| w.case.ordinal = 3, Denied::PlanChanged),
    (5, "nomor langkah nol", |w| w.case.ordinal = 0, Denied::PlanChanged),
    (6, "digest langkah diubah", |w| w.case.step_digest = OTHER, Denied::StepChanged),
    (6, "langkah lain yang disetujui", |w| w.step_approval().scope_digest = OTHER, Denied::StepChanged),
    (6, "nomor langkah ditukar", |w| w.case.ordinal = 1, Denied::StepChanged),
    (7, "rencana tidak disetujui", |w| w.case.plan_approval = None, Denied::ApprovalRequired),
    (
        7,
        "persetujuan rencana belum dipakai",
        |w| w.plan_approval().state = ApprovalState::Approved,
        Denied::ApprovalRequired,
    ),
    (
        7,
        "persetujuan rencana dicabut",
        |w| w.plan_approval().state = ApprovalState::Revoked,
        Denied::ApprovalRequired,
    ),
    (7, "rencana run lain", |w| w.plan_approval().run_id = "run-2".into(), Denied::ApprovalRequired),
    (
        7,
        "rencana disetujui dengan kelas lebih ringan",
        |w| w.plan_approval().risk = Risk::ReadOnly,
        Denied::ApprovalRequired,
    ),
    (
        7,
        "rencana ditolak",
        |w| w.plan_approval().decided.as_mut().unwrap().is_approved = false,
        Denied::ApprovalRequired,
    ),
    (
        7,
        "langkah memakai persetujuan rencana",
        |w| w.step_approval().step_run_id = None,
        Denied::ApprovalRequired,
    ),
    (7, "langkah tidak disetujui", |w| w.case.step_approval = None, Denied::ApprovalRequired),
    (
        7,
        "persetujuan langkah masih menunggu",
        |w| w.step_approval().state = ApprovalState::Pending,
        Denied::ApprovalRequired,
    ),
    (
        7,
        "persetujuan langkah sudah dipakai",
        |w| w.step_approval().state = ApprovalState::Consumed,
        Denied::ApprovalRequired,
    ),
    (
        7,
        "langkah ditolak",
        |w| w.step_approval().decided.as_mut().unwrap().is_approved = false,
        Denied::ApprovalRequired,
    ),
    (7, "langkah tanpa keputusan", |w| w.step_approval().decided = None, Denied::ApprovalRequired),
    (
        7,
        "langkah disetujui lewat Telegram",
        |w| w.step_approval().decided.as_mut().unwrap().channel = Channel::Telegram,
        Denied::ApprovalRequired,
    ),
    (
        7,
        "rencana tulis disetujui lewat Telegram",
        |w| w.plan_approval().decided.as_mut().unwrap().channel = Channel::Telegram,
        Denied::ApprovalRequired,
    ),
    (
        7,
        "persetujuan milik langkah lain",
        |w| w.step_approval().step_run_id = Some("step-9".into()),
        Denied::ApprovalRequired,
    ),
    (
        7,
        "persetujuan milik run lain",
        |w| w.step_approval().run_id = "run-2".into(),
        Denied::ApprovalRequired,
    ),
    (
        7,
        "langkah disetujui dengan kelas lebih ringan",
        |w| w.step_approval().risk = Risk::ReadOnly,
        Denied::ApprovalRequired,
    ),
    (
        7,
        "persetujuan langkah kedaluwarsa",
        |w| w.step_approval().expires_at_ms = NOW - 1,
        Denied::ApprovalExpired,
    ),
    (
        7,
        "persetujuan dari masa depan",
        |w| w.step_approval().created_at_ms = NOW + 1,
        Denied::ApprovalExpired,
    ),
    (
        7,
        "persetujuan berumur panjang",
        |w| w.step_approval().created_at_ms = w.now - 300_001,
        Denied::ApprovalExpired,
    ),
    (
        8,
        "tanpa bukti kehadiran",
        |w| w.step_approval().decided.as_mut().unwrap().proof = None,
        Denied::PresenceRequired,
    ),
    (
        8,
        "bukti untuk tujuan lain",
        |w| w.step_proof().purpose = Purpose::GrantTarget,
        Denied::PresenceRequired,
    ),
    (8, "bukti untuk objek lain", |w| w.step_proof().subject = "run-2".into(), Denied::PresenceRequired),
    (8, "bukti orang lain", |w| w.step_proof().principal_id = "budi".into(), Denied::PresenceRequired),
    (8, "bukti dari sesi lain", |w| w.step_proof().session_id = "lain".into(), Denied::PresenceRequired),
    (8, "bukti kedaluwarsa", |w| w.step_proof().expires_at_ms = NOW - 1, Denied::PresenceRequired),
    (8, "bukti dari masa depan", |w| w.step_proof().verified_at_ms = NOW + 1, Denied::PresenceRequired),
    (
        8,
        "bukti berumur panjang",
        |w| w.step_proof().verified_at_ms = w.now - 300_001,
        Denied::PresenceRequired,
    ),
    (
        8,
        "rencana tulis tanpa bukti",
        |w| w.plan_approval().decided.as_mut().unwrap().proof = None,
        Denied::PresenceRequired,
    ),
    (
        8,
        "bukti rencana untuk run lain",
        |w| w.plan_proof().subject = "run-2".into(),
        Denied::PresenceRequired,
    ),
    (9, "aplikasi dimatikan", |w| w.case.grant.is_enabled = false, Denied::TargetDisabled),
    (9, "izin aplikasi berubah", |w| w.case.grant.version = 5, Denied::TargetChanged),
    (9, "izin untuk aplikasi lain", |w| w.case.grant.app.id = "com.lain".into(), Denied::TargetChanged),
    (9, "aksinya tidak diizinkan", |w| w.case.grant.allowed = vec![ActionKey::Read], Denied::TargetDisabled),
    (9, "aplikasi tidak ditemukan", |w| w.app = None, Denied::TargetMissing),
    (9, "tidak ada yang berjalan", |w| w.app.as_mut().unwrap().copies = 0, Denied::TargetMissing),
    (9, "dua salinan berjalan", |w| w.app.as_mut().unwrap().copies = 2, Denied::TargetAmbiguous),
    (9, "tanpa penanda tangan", |w| w.app.as_mut().unwrap().signer = None, Denied::TargetChanged),
    (
        9,
        "penanda tangan lain",
        |w| w.app.as_mut().unwrap().signer = Some(Signer::Team("ZZZZZ99999".into())),
        Denied::TargetChanged,
    ),
    (9, "alat pengembang", |w| w.app.as_mut().unwrap().is_developer_tool = true, Denied::TargetBlocked),
    (10, "izin OS dicabut", |w| w.is_permitted = false, Denied::PermissionMissing),
    (10, "kontrol tidak terbaca", |w| w.element = None, Denied::ElementMissing),
    (10, "kontrol hilang", |w| w.element.as_mut().unwrap().matches = 0, Denied::ElementMissing),
    (10, "kontrol kembar", |w| w.element.as_mut().unwrap().matches = 2, Denied::ElementAmbiguous),
    (10, "field rahasia", |w| w.element.as_mut().unwrap().is_secret = true, Denied::SecretField),
    (10, "kontrol tidak bisa diubah", |w| w.element.as_mut().unwrap().can_do = false, Denied::ElementMissing),
    (
        10,
        "label kontrol berganti",
        |w| w.element.as_mut().unwrap().label = Some("Kirim ke semua".into()),
        Denied::TargetChanged,
    ),
    (11, "run lain aktif", |w| w.other_runs = 1, Denied::RunActive),
    (11, "bekerja lewat sepuluh menit", |w| w.case.active_since_ms = NOW - 595_001, Denied::BudgetExceeded),
    (11, "waktu sebelumnya sudah habis", |w| w.case.active_ms = 555_001, Denied::BudgetExceeded),
    (11, "mulai di masa depan", |w| w.case.active_since_ms = NOW + 1, Denied::BudgetExceeded),
    (11, "waktu kerja negatif", |w| w.case.active_ms = -1, Denied::BudgetExceeded),
    (12, "database menolak", |w| w.consume = Err(Denied::ApprovalRequired), Denied::ApprovalRequired),
];

/// Yang diperiksa langsung ke sumbernya sampai gerbang ke-n.
const ASKED: [&[&str]; 12] = [
    &["stop"],
    &["stop", "session"],
    &["stop", "session", "lock"],
    &["stop", "session", "lock", "approver"],
    &["stop", "session", "lock", "approver"],
    &["stop", "session", "lock", "approver"],
    &["stop", "session", "lock", "approver"],
    &["stop", "session", "lock", "approver"],
    &["stop", "session", "lock", "approver", "target"],
    &["stop", "session", "lock", "approver", "target", "element"],
    &["stop", "session", "lock", "approver", "target", "element", "budget"],
    &["stop", "session", "lock", "approver", "target", "element", "budget", "consume"],
];

fn asked(world: &World) -> Vec<&'static str> {
    let mut asked = world.visited.borrow().clone();
    asked.dedup();
    asked
}

#[test]
fn a_valid_step_is_granted_after_every_gate_in_the_documented_order() {
    for action in [write("Laporan"), send()] {
        let world = World::of(action.clone());
        let step = world.authorize().unwrap_or_else(|denied| panic!("{action:?}: {denied}"));
        assert_eq!(asked(&world), ASKED[11]);
        assert_eq!(world.consumed.get(), 1);
        assert_eq!(step.scope().step.action, action);
        assert_eq!(step.scope().digest, world.case.step_digest);
    }
}

#[test]
fn each_condition_can_refuse_on_its_own_and_nothing_after_its_gate_is_asked() {
    for (gate, name, spoil, expected) in SPOILERS {
        for action in [write("Laporan"), send()] {
            let mut world = World::of(action);
            spoil(&mut world);
            assert_eq!(world.authorize().unwrap_err(), *expected, "gerbang {gate}: {name}");
            assert!(
                asked(&world).len() <= ASKED[usize::from(*gate) - 1].len(),
                "{name}: {:?}",
                asked(&world)
            );
            assert_eq!(world.consumed.get(), usize::from(*gate == 12), "{name}");
        }
    }
    let gates: std::collections::BTreeSet<_> = SPOILERS.iter().map(|spoiler| spoiler.0).collect();
    assert_eq!(gates.into_iter().collect::<Vec<_>>(), (1..=12).collect::<Vec<_>>());
}

#[test]
fn reading_needs_the_plan_but_no_approval_or_proof_of_its_own() {
    let mut world = World::of(read());
    assert!(world.case.step_approval.is_none());
    assert!(world.plan_approval().decided.as_ref().unwrap().proof.is_none());
    assert!(world.authorize().is_ok());

    // Baca-saja boleh disetujui lewat Telegram, dan tetap membutuhkan rencana yang disetujui.
    world.plan_approval().decided.as_mut().unwrap().channel = Channel::Telegram;
    assert!(world.authorize().is_ok());
    world.case.plan_approval = None;
    assert_eq!(world.authorize().unwrap_err(), Denied::ApprovalRequired);
}

fn answered_in_chat(action: Action) -> World {
    let mut world = World::of(action);
    for approval in [world.case.plan_approval.as_mut(), world.case.step_approval.as_mut()] {
        let decided = approval.unwrap().decided.as_mut().unwrap();
        (decided.channel, decided.is_chat_in_charge, decided.proof) = (Channel::Telegram, true, None);
    }
    world
}

/// Izin mengelola tim menggantikan tempat menjawab dan bukti kehadirannya, bukan gerbang yang lain.
#[test]
fn a_chat_in_charge_replaces_the_desk_and_nothing_else() {
    for action in [write("x"), send()] {
        assert!(answered_in_chat(action.clone()).authorize().is_ok());

        let mut released = answered_in_chat(action.clone());
        released.step_approval().decided.as_mut().unwrap().is_chat_in_charge = false;
        assert_eq!(released.authorize().unwrap_err(), Denied::ApprovalRequired);

        let mut stale = answered_in_chat(action.clone());
        let step = stale.step_approval();
        step.decided.as_mut().unwrap().at_ms = step.expires_at_ms;
        assert_eq!(stale.authorize().unwrap_err(), Denied::PresenceRequired);

        let mut at_desk = answered_in_chat(action);
        at_desk.step_approval().decided.as_mut().unwrap().channel = Channel::Desktop;
        assert_eq!(at_desk.authorize().unwrap_err(), Denied::PresenceRequired);
    }
    for (gate, name, spoil, denied) in SPOILERS.iter().filter(|spoiler| !matches!(spoiler.0, 7 | 8)) {
        let mut world = answered_in_chat(write("x"));
        spoil(&mut world);
        assert_eq!(world.authorize().unwrap_err(), *denied, "gerbang {gate}: {name}");
    }
}

/// Membaca percakapan atas perintah orangnya dari chat, selagi COSMUS terkunci dan otomasinya ikut berhenti.
fn ordered(action: Action) -> World {
    let mut world = answered_in_chat(action);
    world.case.is_ordered = true;
    world.lock.is_app_unlocked = false;
    world.stop = Stop { is_engaged: true, epoch: 9 };
    world
}

fn tour() -> Action {
    Action::ScreenTour { window: None, names: vec!["Tim Toko".into()], way: Way::Up, pages: 2 }
}

/// T121. Keputusan pemilik 27 Desember 2026: tetap membaca selama Mac-nya terbuka.
#[test]
fn an_ordered_reading_goes_on_behind_the_app_lock() {
    assert!(ordered(tour()).authorize().is_ok());
    let mut unlocked = ordered(tour());
    (unlocked.lock.is_app_unlocked, unlocked.stop) = (true, Stop { is_engaged: false, epoch: 7 });
    assert!(unlocked.authorize().is_ok());

    let refused: &[(&str, Spoil, Denied)] = &[
        ("bukan perintah orangnya", |w| w.case.is_ordered = false, Denied::Stopped),
        ("orangnya menghentikan otomasi", |w| w.call.is_engaged = true, Denied::Stopped),
        ("dihentikan orangnya sesudah diajukan", |w| w.call.epoch = 8, Denied::Stopped),
        ("disetujui sebelum penghentian", |w| w.step_approval().epoch = 4, Denied::Stopped),
        ("epoch yang belum pernah ada", |w| w.case.epoch = 10, Denied::Stopped),
        ("Mac-nya terkunci", |w| w.lock.is_os_interactive = false, Denied::DeviceLocked),
        (
            "chat-nya tidak lagi mengelola tim",
            |w| {
                w.step_approval().decided.as_mut().unwrap().is_chat_in_charge = false;
            },
            Denied::ApprovalRequired,
        ),
        ("belum disetujui", |w| w.case.step_approval = None, Denied::ApprovalRequired),
        ("izin aplikasinya dicabut", |w| w.case.grant.is_enabled = false, Denied::TargetDisabled),
    ];
    for (name, spoil, denied) in refused {
        let mut world = ordered(tour());
        spoil(&mut world);
        assert_eq!(world.authorize().unwrap_err(), *denied, "{name}");
    }
}

/// Balasan yang tombol Kirim-nya ditekan orangnya, selagi COSMUS terkunci. Rencananya hanya langkah itu.
fn pressed_reply() -> World {
    let mut world = ordered(reply("Baik, saya cek dulu."));
    let _ = world.case.plan.steps.remove(0);
    world.case.ordinal = 1;
    world.aim_at(&app());
    world
}

/// T126. Keputusan pemilik 27 Desember 2026: satu tombol, juga selagi COSMUS terkunci selama Mac-nya terbuka.
#[test]
fn a_reply_leaves_with_its_own_button_behind_the_app_lock() {
    assert!(pressed_reply().authorize().is_ok());

    let refused: &[(&str, Spoil, Denied)] = &[
        ("tombolnya tidak pernah ditekan", |w| w.case.is_ordered = false, Denied::Stopped),
        ("orangnya menghentikan otomasi", |w| w.call.is_engaged = true, Denied::Stopped),
        ("dihentikan orangnya sesudah ditekan", |w| w.call.epoch = 8, Denied::Stopped),
        ("Mac-nya terkunci", |w| w.lock.is_os_interactive = false, Denied::DeviceLocked),
        (
            "chat-nya tidak lagi mengelola tim",
            |w| {
                w.step_approval().decided.as_mut().unwrap().is_chat_in_charge = false;
            },
            Denied::ApprovalRequired,
        ),
        ("langkahnya belum disetujui", |w| w.case.step_approval = None, Denied::ApprovalRequired),
        ("tekanannya sudah kedaluwarsa", |w| w.now = NOW + 250_000, Denied::ApprovalExpired),
        (
            "isinya diganti sesudah ditekan",
            |w| w.case.plan.steps[0].action = reply("Baik, saya transfer."),
            Denied::PlanChanged,
        ),
        (
            "aplikasinya tidak boleh mengirim balasan",
            |w| w.case.grant.allowed.retain(|key| *key != ActionKey::ScreenReply),
            Denied::TargetDisabled,
        ),
        ("izin aplikasinya berganti", |w| w.case.grant.version = 5, Denied::TargetChanged),
        ("izin merekam layar dicabut", |w| w.can_see_screen = false, Denied::ScreenPermissionMissing),
        ("izin mengendalikan dicabut", |w| w.is_permitted = false, Denied::PermissionMissing),
    ];
    for (name, spoil, denied) in refused {
        let mut world = pressed_reply();
        spoil(&mut world);
        assert_eq!(world.authorize().unwrap_err(), *denied, "{name}");
    }
}

/// Tombolnya untuk satu pesan. Rencana yang memuat langkah lain tidak ikut berjalan di belakang kunci.
#[test]
fn a_press_never_covers_more_than_one_reply() {
    // Dunia ini berisi langkah baca di depan balasannya.
    let mut world = ordered(reply("Baik, saya cek dulu."));
    assert_eq!(world.authorize().unwrap_err(), Denied::Stopped);
    world.stop = Stop { is_engaged: false, epoch: 7 };
    assert_eq!(world.authorize().unwrap_err(), Denied::DeviceLocked);
}

/// Catatan di database saja tidak cukup: gerbangnya melihat sendiri bahwa seluruh rencananya membaca.
#[test]
fn an_order_never_covers_a_step_that_writes_presses_or_opens() {
    for action in [write("x"), send(), Action::Launch] {
        let mut world = ordered(action.clone());
        assert_eq!(world.authorize().unwrap_err(), Denied::Stopped, "{action:?}");
        world.stop = Stop { is_engaged: false, epoch: 7 };
        assert_eq!(world.authorize().unwrap_err(), Denied::DeviceLocked, "{action:?}");
    }
    // Langkah tulis di belakang langkah baca juga membatalkannya.
    let mut mixed = ordered(write("x"));
    (mixed.case.ordinal, mixed.case.step_approval) = (1, None);
    mixed.case.step_digest = mixed.case.plan.scope_digest(1).unwrap();
    assert_eq!(mixed.authorize().unwrap_err(), Denied::Stopped);
}

#[test]
fn a_send_needs_proof_made_for_that_step_alone() {
    let mut world = World::of(send());
    let step = world.step_proof();
    (step.purpose, step.subject) = (Purpose::AutomationRun, "run-1".into());
    assert_eq!(world.authorize().unwrap_err(), Denied::PresenceRequired);

    let mut world = World::of(send());
    world.step_proof().subject = "ap-lain".into();
    assert_eq!(world.authorize().unwrap_err(), Denied::PresenceRequired);
}

/// AC-36: daftar yang tertanam tetap berlaku walaupun database mengatakan aplikasinya diizinkan.
#[test]
fn a_forbidden_app_is_refused_even_when_the_database_allows_it() {
    for id in ["com.apple.Terminal", "id.cosmus.pengembangan", "com.1password.1password"] {
        let mut world = World::of(write("x"));
        rename(&mut world, id);
        assert_eq!(world.authorize().unwrap_err(), Denied::TargetBlocked, "{id}");
    }
    let mut world = World::of(write("x"));
    rename(&mut world, "com.apple.Safari");
    assert_eq!(world.authorize().unwrap_err(), Denied::TargetBlocked);
    let mut world = World::of(read());
    rename(&mut world, "com.apple.Safari");
    assert!(world.authorize().is_ok(), "browser boleh dibaca");
}

/// Rencana, langkah, dan izin yang konsisten satu sama lain, tetapi untuk aplikasi lain.
fn rename(world: &mut World, id: &str) {
    for step in &mut world.case.plan.steps {
        step.target.app.id = id.into();
    }
    world.case.grant.app.id = id.into();
    reseal(world);
}

fn reseal(world: &mut World) {
    let (plan, step) = (world.case.plan.digest(), world.case.plan.scope_digest(2).unwrap());
    (world.case.plan_digest, world.case.step_digest) = (plan, step);
    let approval = world.plan_approval();
    (approval.plan_digest, approval.scope_digest) = (plan, plan);
    if let Some(approval) = &mut world.case.step_approval {
        (approval.plan_digest, approval.scope_digest) = (plan, step);
    }
}

/// Tombol tanpa label di rencana ternyata bertuliskan sesuatu yang di luar cakupan.
#[test]
fn a_button_that_turns_out_to_delete_or_pay_is_never_pressed() {
    for label in ["Hapus permanen", "Bayar sekarang", "Delete"] {
        let mut action = send();
        let Action::Invoke { control, .. } = &mut action else { unreachable!() };
        (control.label, control.identifier) = (None, Some("aksi".into()));
        let mut world = World::of(action);
        world.element.as_mut().unwrap().label = Some(label.into());
        assert_eq!(world.authorize().unwrap_err(), Denied::Prohibited, "{label}");
    }
}

#[test]
fn a_permit_must_be_started_within_seconds() {
    let start =
        |after| World::of(write("x")).authorize().unwrap().start(Instant::now() + Duration::from_secs(after));
    assert!(start(0).is_some());
    assert!(start(4).is_some());
    assert!(start(6).is_none());
}

/// Mulai dan selesai punya batas sendiri. Ketikan panjang tidak lagi terpotong oleh batas mulainya.
#[test]
fn a_started_step_has_as_long_as_its_input_needs_and_no_longer() {
    let seconds = |action: Action| {
        let now = Instant::now();
        let started = World::of(action).authorize().unwrap().start(now).unwrap();
        (0..=600).take_while(|after| started.is_current_at(now + Duration::from_secs(*after))).count()
    };
    let typed = |value: &str| {
        let mark = Mark { text: "Judul".into(), window: None };
        seconds(Action::ScreenType { mark, place: Place::Right, value: value.into() })
    };
    assert_eq!(typed("x"), 11);
    assert_eq!(typed(&"a".repeat(1_000)), 25);
    assert_eq!(typed(&"🙂".repeat(1_000)), 40, "satu emoji dua satuan");
    // Yang tidak diketik huruf demi huruf tidak mendapat waktu tambahan.
    assert_eq!(seconds(write(&"baris ".repeat(200))), 10);
    assert_eq!(seconds(send()), 10);
}

#[test]
fn opening_an_app_needs_no_running_copy_and_no_control() {
    let mut world = World::of(Action::Launch);
    world.app.as_mut().unwrap().copies = 0;
    world.element = None;
    assert!(world.authorize().is_ok());
    world.app.as_mut().unwrap().signer = None;
    assert_eq!(world.authorize().unwrap_err(), Denied::TargetChanged);
    assert_eq!(app().signer.to_string(), "team:ABCDE12345");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 4_000, ..ProptestConfig::default() })]

    /// Kombinasi acak dari semua kerusakan. Pelaksana tiruan hanya mencatat efek bila tidak ada satu pun.
    #[test]
    fn an_effect_happens_only_when_nothing_at_all_is_wrong(
        broken in prop::collection::btree_set(0..SPOILERS.len(), 0..4),
        is_send in any::<bool>(),
    ) {
        let action = if is_send { send() } else { write("Laporan") };
        let mut world = World::of(action.clone());
        for index in &broken {
            // Perusak lain mungkin sudah menghapus bagian yang mau diubahnya.
            let spoil = std::panic::AssertUnwindSafe(|| (SPOILERS[*index].2)(&mut world));
            let _ = std::panic::catch_unwind(spoil);
        }
        let mut recorder = Recorder::default();
        if let Ok(step) = world.authorize() {
            recorder.perform(step);
        }
        prop_assert_eq!(recorder.effects.is_empty(), !broken.is_empty());
        if broken.is_empty() {
            prop_assert_eq!(recorder.effects, vec![action]);
        }
        // Persetujuan hanya boleh habis bila sebelas gerbang lain sudah lolos.
        let only_last = broken.iter().all(|index| SPOILERS[*index].0 == 12);
        prop_assert_eq!(world.consumed.get() == 1, only_last);
    }
}

/// Alasannya disimpan sebagai kata, jadi kata yang berubah membuat run lama tidak bisa dijelaskan.
#[test]
fn every_refusal_is_stored_as_its_own_word() {
    let words: std::collections::HashSet<_> = Denied::ALL.iter().map(|denied| denied.as_str()).collect();
    assert_eq!(words.len(), Denied::ALL.len());
    for denied in Denied::ALL {
        assert_eq!(Denied::parse(denied.as_str()), Some(*denied));
    }
}
