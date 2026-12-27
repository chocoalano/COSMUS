//! Aksi lewat layar: risikonya, batasnya, dan gerbangnya. AC-17, AC-18, AC-33, dan AC-34.

mod common;

use std::time::Instant;

use common::{World, plan, read, reply};
use cosmus_approval::{Action, Around, Denied, Frame, Mark, Place, Plan, PlanError, Spot, looks_same};
use cosmus_domain::automation::{ActionKey, Risk};

fn mark(text: &str) -> Mark {
    Mark { text: text.into(), window: Some("Laporan".into()) }
}

fn look() -> Action {
    Action::ScreenRead { window: Some("Laporan".into()) }
}

fn type_at(label: &str, value: &str) -> Action {
    Action::ScreenType { mark: mark(label), place: Place::Right, value: value.into() }
}

fn press(label: &str) -> Action {
    Action::ScreenPress { mark: mark(label), expect: Some("Tersimpan".into()) }
}

fn drag(from: &str, to: &str) -> Action {
    Action::ScreenDrag { from: mark(from), to: mark(to), expect: Some("Selesai (1)".into()) }
}

/// T84: COSMUS tidak tahu arti tombol di sebuah gambar, juga bila tulisannya terdengar aman.
#[test]
fn every_click_through_the_screen_counts_as_sending() {
    assert_eq!(look().risk(), Risk::ReadOnly);
    for action in [press("Simpan"), press("Batal"), type_at("Judul", "x"), drag("Kartu", "Selesai")] {
        assert_eq!(action.risk(), Risk::ExternalSend, "{action:?}");
    }
    let keys = [look().key(), type_at("Judul", "x").key(), press("Simpan").key()];
    assert_eq!(keys, [ActionKey::ScreenRead, ActionKey::ScreenType, ActionKey::ScreenPress]);
}

#[test]
fn a_screen_step_outside_the_limits_is_refused() {
    let of = |action: Action| plan(&[action]).check();
    for action in [look(), Action::ScreenRead { window: None }, type_at("Judul", "Rapat"), press("Simpan")] {
        assert_eq!(of(action.clone()), Ok(()), "{action:?}");
    }
    let long = "x".repeat(201);
    assert_eq!(of(Action::ScreenRead { window: Some(long.clone()) }), Err(PlanError::VagueControl));
    for text in ["", " ", &long, "bel\u{7}", "…", "?!"] {
        assert_eq!(of(press(text)), Err(PlanError::VagueControl), "{text:?}");
    }
    // Enter bisa mengirim, dan Tab bisa memindahkan kolomnya.
    for value in ["", "dua\nbaris", "tab\t", "\u{1b}", &"x".repeat(1_001)] {
        assert_eq!(of(type_at("Judul", value)), Err(PlanError::BadValue), "{value:?}");
    }
    assert_eq!(of(type_at("Judul", &"x".repeat(1_000))), Ok(()));
    let expect = Some(" ".into());
    assert_eq!(of(Action::ScreenPress { mark: mark("Simpan"), expect }), Err(PlanError::BadValue));
    for label in ["Hapus", "Bayar sekarang", "Kata sandi", "Password:"] {
        assert_eq!(of(press(label)), Err(PlanError::Prohibited), "{label}");
        assert_eq!(of(type_at(label, "x")), Err(PlanError::Prohibited), "{label}");
    }
}

/// T85, juga untuk label dari aksesibilitas.
#[test]
fn lookalike_letters_do_not_hide_a_prohibited_button() {
    // а dan е di sini huruf Kiril, υ huruf Yunani, dan ı huruf Turki.
    for label in [
        "Hаpus",
        "НAPUS",
        "Hapυs",
        "De1ete",
        "DeIete",
        "Dеlete",
        "Bе1i",
        "Ｈａｐｕｓ",
        "Ha\u{301}pus",
        "Hápus",
        "Ap|a? Hapus",
        "Sıgn in",
        "L0gin",
    ] {
        assert_eq!(plan(&[press(label)]).check(), Err(PlanError::Prohibited), "{label}");
        assert!(cosmus_approval::is_prohibited(label), "{label}");
    }
    assert!(cosmus_approval::is_prohibited("Ha\u{200B}pus"), "karakter tak terlihat");
    assert!(cosmus_approval::is_prohibited("Hapus|"), "kursor di belakangnya");
    for label in ["Simpan", "Kirim", "Penghapus", "Lihat 10 pesan", "Olah"] {
        assert_eq!(plan(&[press(label)]).check(), Ok(()), "{label}");
    }
}

#[test]
fn a_misread_letter_is_still_the_same_text() {
    for (mark, seen) in [("Simpan", "Sımpan"), ("Nomor 10", "Nomor lO"), ("Tulis pesan…", "tulis  pesan")]
    {
        assert!(looks_same(mark, seen), "{mark} {seen}");
    }
    for (mark, seen) in [("Simpan", "Simpan sebagai"), ("Kirim", "Kirim?a"), ("Save & Send", "Save Send")] {
        assert!(!looks_same(mark, seen), "{mark} {seen}");
    }
}

#[test]
fn every_part_of_a_screen_step_changes_its_digest() {
    let typed = |text: &str, window: Option<&str>, place, value: &str| {
        let mark = Mark { text: text.into(), window: window.map(Into::into) };
        plan(&[Action::ScreenType { mark, place, value: value.into() }])
    };
    let pressed = |text: &str, expect: Option<&str>| {
        plan(&[Action::ScreenPress { mark: mark(text), expect: expect.map(Into::into) }])
    };
    let dragged = |from: &str, to: &str, expect: Option<&str>| {
        plan(&[Action::ScreenDrag { from: mark(from), to: mark(to), expect: expect.map(Into::into) }])
    };
    let all = [
        plan(&[look()]),
        plan(&[Action::ScreenRead { window: None }]),
        typed("Judul", Some("Laporan"), Place::Right, "Rapat"),
        typed("Judu1", Some("Laporan"), Place::Right, "Rapat"),
        typed("Judul", None, Place::Right, "Rapat"),
        typed("Judul", Some("Laporan"), Place::Below, "Rapat"),
        typed("Judul", Some("Laporan"), Place::On, "Rapat"),
        typed("Judul", Some("Laporan"), Place::Right, "Rapat "),
        pressed("Simpan", None),
        pressed("Simpan", Some("Tersimpan")),
        pressed("Simpan", Some("Terkirim")),
        dragged("Kartu", "Selesai", None),
        dragged("Selesai", "Kartu", None),
        dragged("Kartu", "Arsip", None),
        dragged("Kartu", "Selesai", Some("Selesai (1)")),
    ];
    for (index, one) in all.iter().enumerate() {
        assert_eq!(Plan::read(&one.to_json()), Ok(one.clone()));
        for other in &all[index + 1..] {
            assert_ne!(one.scope_digest(1), other.scope_digest(1), "{one:?} {other:?}");
        }
    }
}

/// Balasan selalu dihitung mengirim, menyebut satu penerima utuh, dan isinya tidak bisa diganti di tengah jalan.
#[test]
fn a_reply_names_one_person_and_keeps_its_words() {
    let to = |name: &str, value: &str| {
        plan(&[Action::ScreenReply { window: None, name: name.into(), value: value.into() }])
    };
    assert_eq!(reply("Baik").risk(), Risk::ExternalSend);
    assert_eq!(to("Tim Toko", "Baik, saya cek dulu.").check(), Ok(()));
    // Nama yang terpotong di layar bisa berarti orang lain.
    for name in ["", " ", "Tim To…", "Tim To...", "?!", "Tim\nToko"] {
        assert_eq!(to(name, "Baik").check(), Err(PlanError::BadName), "{name:?}");
    }
    // Enter di tengah isinya akan mengirim separuh pesan.
    for value in ["", "  ", "Baik\nTerima kasih", "tab\t", &"x".repeat(1_001)] {
        assert_eq!(to("Tim Toko", value).check(), Err(PlanError::BadValue), "{value:?}");
    }
    assert_eq!(reply("Baik").value_mut(), None);

    let all = [
        to("Tim Toko", "Baik"),
        to("Tim Toko 2", "Baik"),
        to("Tim Toko", "Baik."),
        plan(&[Action::ScreenReply {
            window: Some("WhatsApp".into()),
            name: "Tim Toko".into(),
            value: "Baik".into(),
        }]),
    ];
    for (index, one) in all.iter().enumerate() {
        assert_eq!(Plan::read(&one.to_json()), Ok(one.clone()));
        for other in &all[index + 1..] {
            assert_ne!(one.scope_digest(1), other.scope_digest(1), "{one:?} {other:?}");
        }
    }
}

/// T155: hanya dari satu tulisan ke tulisan lain di jendela yang sama, dan tidak pernah ke tempat sampah.
#[test]
fn a_drag_has_two_clear_places_and_never_ends_in_the_bin() {
    let of = |action: Action| plan(&[action]).check();
    assert_eq!(of(drag("Kartu stok", "Selesai")), Ok(()));
    for (from, to) in [("", "Selesai"), ("Kartu", "?!"), ("Kartu", "Kartu"), ("Selesai", "Se1esai")] {
        assert_eq!(of(drag(from, to)), Err(PlanError::VagueControl), "{from:?} {to:?}");
    }
    let elsewhere = Mark { window: Some("Lain".into()), ..mark("Selesai") };
    let across = Action::ScreenDrag { from: mark("Kartu"), to: elsewhere, expect: None };
    assert_eq!(of(across), Err(PlanError::VagueControl), "jendela lain");
    for bin in ["Sampah", "Tempat Sampah", "Trash", "Tr\u{430}sh", "Bin", "Spam", "Hapus", "Bayar"] {
        assert_eq!(of(drag("Kartu", bin)), Err(PlanError::Prohibited), "{bin}");
    }
    assert_eq!(of(drag("Hapus", "Selesai")), Err(PlanError::Prohibited));
    assert_eq!(of(drag("Kartu", "Bin 12")), Ok(()), "rak gudang");
    let blank = Action::ScreenDrag { from: mark("Kartu"), to: mark("Selesai"), expect: Some(" ".into()) };
    assert_eq!(of(blank), Err(PlanError::BadValue));

    let drag = drag("Kartu", "Selesai");
    assert!(!drag.may_be_steered(), "model tidak pernah memilihnya");
    assert!(ActionKey::PLANNABLE.contains(&drag.key()) && !ActionKey::IN_BROWSER.contains(&drag.key()));
    let unproven = Action::ScreenDrag { from: mark("Kartu"), to: mark("Selesai"), expect: None };
    assert!(unproven.lacks_proof() && !drag.lacks_proof());
    let refused = |label: &str| {
        let mut world = World::of(drag.clone());
        world.element.as_mut().unwrap().label = Some(label.into());
        world.authorize().err()
    };
    assert_eq!(refused("Kartu"), None);
    assert_eq!(refused("Kartu lain"), Some(Denied::TargetChanged));
    assert_eq!(refused("Hapus"), Some(Denied::Prohibited), "nama sebenarnya di salah satu ujungnya");
    // Tarikan dinilai seperti tekanan: dari yang tertulis di sekitarnya.
    let mut unread = World::of(drag.clone());
    unread.element.as_mut().unwrap().around = None;
    assert_eq!(unread.authorize().unwrap_err(), Denied::ImpactUnknown);
    let mut asked = World::of(drag.clone());
    let texts = vec!["Hapus semua kartu?".into()];
    asked.element.as_mut().unwrap().around = Some(Around { frame: Frame::Dialog, texts });
    assert_eq!(asked.authorize().unwrap_err(), Denied::ProhibitedHere);
    let mut moved = World::of(drag.clone());
    moved.asked_spot = Some(Spot { window: 7, size: (460, 380), at: (80, 120) });
    moved.element.as_mut().unwrap().spot = Some(Spot { window: 7, size: (460, 380), at: (80, 220) });
    assert_eq!(moved.authorize().unwrap_err(), Denied::TargetMoved);
}

#[test]
fn the_screen_has_its_own_permission() {
    for action in [press("Simpan"), type_at("Judul", "x"), drag("Kartu", "Selesai"), look()] {
        let mut world = World::of(action.clone());
        let _ = world.authorize().unwrap();
        world.can_see_screen = false;
        assert_eq!(world.authorize().unwrap_err(), Denied::ScreenPermissionMissing);

        let mut world = World::of(action.clone());
        world.is_permitted = false;
        let is_looking = action == look();
        assert_eq!(world.authorize().err(), (!is_looking).then_some(Denied::PermissionMissing), "{action:?}");
    }
    let mut world = World::of(read());
    world.can_see_screen = false;
    let _ = world.authorize().unwrap();
}

/// T83: yang terlihat sekarang harus masih yang disetujui.
#[test]
fn a_mark_must_still_say_what_was_approved() {
    let with = |label: Option<&str>| {
        let mut world = World::of(press("Simpan"));
        world.element.as_mut().unwrap().label = label.map(Into::into);
        world.authorize().err()
    };
    assert_eq!(with(Some("Simpan")), None);
    assert_eq!(with(Some("Sımpan")), None);
    assert_eq!(with(Some("Kirim")), Some(Denied::TargetChanged));
    assert_eq!(with(None), Some(Denied::TargetChanged));
    assert_eq!(with(Some("Hapus semua")), Some(Denied::Prohibited), "nama tombol yang sebenarnya");

    let mut twins = World::of(press("Simpan"));
    twins.element.as_mut().unwrap().matches = 2;
    assert_eq!(twins.authorize().unwrap_err(), Denied::ElementAmbiguous);
    let mut secret = World::of(type_at("Judul", "x"));
    secret.element.as_mut().unwrap().is_secret = true;
    assert_eq!(secret.authorize().unwrap_err(), Denied::SecretField);
}

/// Yang bergeser sesudah pertanyaannya diajukan butuh jawaban baru.
#[test]
fn a_target_that_moved_since_the_question_is_not_touched() {
    let asked = Spot { window: 7, size: (460, 380), at: (80, 120) };
    let with = |asked: Option<Spot>, now: Option<Spot>| {
        let mut world = World::of(press("Simpan"));
        world.asked_spot = asked;
        world.element.as_mut().unwrap().spot = now;
        world.authorize()
    };
    let refused = |now: Spot| with(Some(asked), Some(now)).err();
    assert_eq!(refused(asked), None);
    assert_eq!(refused(Spot { at: (83, 118), ..asked }), None, "pembacaan layar tidak persis sama");
    assert_eq!(refused(Spot { at: (80, 140), ..asked }), Some(Denied::TargetMoved));
    assert_eq!(refused(Spot { at: (100, 120), ..asked }), Some(Denied::TargetMoved));
    assert_eq!(refused(Spot { size: (460, 500), ..asked }), Some(Denied::TargetMoved));
    assert_eq!(refused(Spot { window: 8, ..asked }), Some(Denied::TargetMoved), "jendela lain");
    assert_eq!(with(Some(asked), None).err(), Some(Denied::TargetMoved), "letaknya tidak diketahui lagi");
    // Aplikasinya belum terlihat saat ditanyakan. Letaknya tetap diikat sejak gerbang ini sampai kliknya.
    let started = with(None, Some(asked)).unwrap().start(Instant::now()).unwrap();
    assert_eq!(started.spot(), Some(asked));
}

/// Browser hanya boleh dibaca, juga lewat layar.
#[test]
fn a_read_only_app_can_be_seen_but_not_clicked() {
    let mut browser = common::app();
    browser.id = "com.google.Chrome".into();
    let blocked = Some(Denied::TargetBlocked);
    for (action, denied) in [(look(), None), (press("Simpan"), blocked), (drag("Kartu", "Selesai"), blocked)]
    {
        let mut world = World::of(action.clone());
        if action == look() {
            world.case.plan = plan(&[read(), look()]);
        }
        for step in &mut world.case.plan.steps {
            step.target.app = browser.clone();
        }
        world.case.grant.app = browser.clone();
        world.app.as_mut().unwrap().signer = Some(browser.signer.clone());
        let (digest, scope) = (world.case.plan.digest(), world.case.plan.scope_digest(2).unwrap());
        (world.case.plan_digest, world.case.step_digest) = (digest, scope);
        for (approval, scope) in
            [(world.case.plan_approval.as_mut(), digest), (world.case.step_approval.as_mut(), scope)]
        {
            if let Some(approval) = approval {
                (approval.plan_digest, approval.scope_digest) = (digest, scope);
            }
        }
        assert_eq!(world.authorize().err(), denied, "{action:?}");
    }
}
