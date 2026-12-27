//! Digest rencana dan langkah, kelas risiko, dan isi rencana yang ditolak. AC-18 dan AC-33.

mod common;

use common::{app, control, plan, read, send, target, write};
use cosmus_approval::{
    Action, Control, ControlKind, Digest, Expect, Part, Plan, PlanError, Signer, canonical,
};
use cosmus_domain::automation::{ActionKey, Risk};
use proptest::prelude::*;
use serde_json::{Value, json};

/// Digest definisi disimpan selamanya, jadi bentuk kanoniknya tidak boleh berubah diam-diam.
#[test]
fn the_canonical_form_and_its_digests_never_change() {
    let shuffled = json!({ "z": [1, true, null], "a": { "ü": "baris\n\"kutip\"", "b": -5 } });
    assert_eq!(canonical(&shuffled), r#"{"a":{"b":-5,"ü":"baris\n\"kutip\""},"z":[1,true,null]}"#);

    let plan = plan(&[read(), write("Laporan Désember 🙂"), send()]);
    assert_eq!(plan.digest().to_string(), "9728717e1afbf5a0da48785affd5c2054230cfa7a038f35d2689074f9e9a6552");
    assert_eq!(
        plan.scope_digest(2).unwrap().to_string(),
        "b87475bc5cc392f4aa2d82dbb788b9d9970fc32144df170a11a0075bf20d8ce8"
    );
    assert_eq!(Digest::parse(&plan.digest().to_string()), Some(plan.digest()));
    assert_eq!(Digest::parse("pendek"), None);
    assert_eq!(Digest::parse(&"g".repeat(64)), None);
}

#[test]
fn a_plan_survives_storage_and_unknown_fields_cannot_ride_along() {
    let plan = plan(&[Action::Launch, Action::Focus { window: None }, read(), write("x"), send()]);
    let stored = plan.to_json();
    assert_eq!(Plan::read(&stored), Ok(plan.clone()));

    let mut tampered: Value = serde_json::from_str(&stored).unwrap();
    tampered["steps"][0]["action"]["args"] = json!(["-e", "rm"]);
    assert_eq!(Plan::read(&tampered.to_string()), Err(PlanError::Unreadable));
    let mut tampered: Value = serde_json::from_str(&stored).unwrap();
    tampered["steps"][0]["action"]["key"] = json!("shell.run");
    assert_eq!(Plan::read(&tampered.to_string()), Err(PlanError::Unreadable));
    assert_eq!(Plan::read("{}"), Err(PlanError::Unreadable));
}

/// Setiap bagian yang disebut di docs/03 ikut menentukan digest langkah.
#[test]
fn every_part_of_a_step_changes_its_digest() {
    let original = plan(&[read(), write("Laporan")]);
    type Change = (&'static str, fn(&mut Plan));
    let changes: &[Change] = &[
        ("nilai", |p| p.steps[1].action = write("Laporam")),
        ("spasi di akhir nilai", |p| p.steps[1].action = write("Laporan ")),
        ("kontrol", |p| {
            p.steps[1].action =
                Action::SetText { control: control(ControlKind::TextField, "Judu1"), value: "Laporan".into() }
        }),
        ("jenis kontrol", |p| {
            p.steps[1].action =
                Action::SetText { control: control(ControlKind::TextArea, "Judul"), value: "Laporan".into() }
        }),
        ("jendela", |p| {
            let Action::SetText { control, .. } = &mut p.steps[1].action else { unreachable!() };
            control.window = None;
        }),
        ("identifier", |p| {
            let Action::SetText { control, .. } = &mut p.steps[1].action else { unreachable!() };
            control.identifier = Some("judul".into());
        }),
        ("aplikasi", |p| p.steps[1].target.app.id = "com.contoh.edit0r".into()),
        ("penanda tangan", |p| p.steps[1].target.app.signer = Signer::Apple),
        ("versi izin", |p| p.steps[1].target.grant_version = 5),
        ("nama yang ditampilkan", |p| p.steps[1].target.name = "Editor".into()),
        ("versi workflow", |p| p.version_id = "v2".into()),
        ("definisi", |p| p.definition_digest = "4".repeat(64)),
        ("langkah lain", |p| p.steps[0].action = write("x")),
        ("urutan", |p| p.steps.swap(0, 1)),
        ("jumlah langkah", |p| p.steps.push(p.steps[0].clone())),
    ];
    for (name, change) in changes {
        let mut changed = original.clone();
        change(&mut changed);
        assert_ne!(changed.digest(), original.digest(), "{name}");
        assert_ne!(changed.scope_digest(2), original.scope_digest(2), "{name}");
    }
    let twins = plan(&[write("sama"), write("sama")]);
    assert_ne!(twins.scope_digest(1), twins.scope_digest(2), "nomor langkah ikut dihitung");
    assert_eq!(original.scope_digest(0), None);
    assert_eq!(original.scope_digest(3), None);
}

#[test]
fn the_risk_comes_from_the_action_and_doubt_makes_it_heavier() {
    let press = |label: Option<&str>| {
        let control = Control {
            kind: ControlKind::Button,
            identifier: Some("b".into()),
            label: label.map(Into::into),
            window: None,
            origin: None,
        };
        Action::Invoke { control, expect: None }.risk()
    };
    assert_eq!(read().risk(), Risk::ReadOnly);
    assert_eq!(Action::Launch.risk(), Risk::UiWrite);
    assert_eq!(Action::Focus { window: None }.risk(), Risk::UiWrite);
    assert_eq!(write("x").risk(), Risk::UiWrite);
    for local in ["Batal", "Cancel", " tutup ", "Simpan…", "Save..."] {
        assert_eq!(press(Some(local)), Risk::UiWrite, "{local}");
    }
    for unsure in ["Kirim", "OK", "Simpan dan kirim", "Publish", "", "Save & Send"] {
        assert_eq!(press(Some(unsure)), Risk::ExternalSend, "{unsure}");
    }
    assert_eq!(press(None), Risk::ExternalSend, "tombol tanpa nama");
    assert_eq!(plan(&[read()]).risk(), Risk::ReadOnly);
    assert_eq!(plan(&[read(), write("x"), read()]).risk(), Risk::UiWrite);
    assert_eq!(plan(&[send(), read()]).risk(), Risk::ExternalSend);
}

#[test]
fn a_plan_outside_the_limits_is_refused() {
    let of = |action: Action| plan(&[action]).check();
    let field = |label: &str| control(ControlKind::TextField, label);
    assert_eq!(plan(&[]).check(), Err(PlanError::StepCount));
    assert_eq!(plan(&vec![read(); 20]).check(), Ok(()));
    assert_eq!(plan(&vec![read(); 21]).check(), Err(PlanError::StepCount));

    let nameless = Control {
        kind: ControlKind::Text,
        identifier: None,
        label: None,
        window: Some("W".into()),
        origin: None,
    };
    assert_eq!(of(Action::Read { control: nameless.clone() }), Err(PlanError::VagueControl));
    let expect = Some(Expect { control: nameless, text: "x".into() });
    assert_eq!(
        of(Action::Invoke { control: control(ControlKind::Button, "Kirim"), expect }),
        Err(PlanError::VagueControl)
    );
    assert_eq!(of(Action::Read { control: field(&"x".repeat(201)) }), Err(PlanError::VagueControl));
    assert_eq!(of(Action::Focus { window: Some(" ".into()) }), Err(PlanError::VagueControl));

    let set = |kind, value: &str| of(Action::SetText { control: control(kind, "Isi"), value: value.into() });
    assert_eq!(set(ControlKind::TextArea, "dua\nbaris\tdan 👩‍💻"), Ok(()));
    assert_eq!(set(ControlKind::TextField, "dua\nbaris"), Err(PlanError::BadValue));
    assert_eq!(set(ControlKind::TextArea, "bel\u{7}"), Err(PlanError::BadValue));
    assert_eq!(set(ControlKind::TextArea, "ab\r\n"), Err(PlanError::BadValue));
    assert_eq!(set(ControlKind::TextArea, &"x".repeat(16_000)), Ok(()));
    assert_eq!(set(ControlKind::TextArea, &"x".repeat(16_001)), Err(PlanError::BadValue));
    assert_eq!(set(ControlKind::Button, "x"), Err(PlanError::WrongControl));
    assert_eq!(of(Action::Invoke { control: field("x"), expect: None }), Err(PlanError::WrongControl));
    assert_eq!(of(Action::Read { control: control(ControlKind::Button, "x") }), Err(PlanError::WrongControl));
    for label in ["Hapus", "Hapus semua", "Pay now", "Empty Trash", "Beli", "Transfer"] {
        let press = Action::Invoke { control: control(ControlKind::Button, label), expect: None };
        assert_eq!(of(press), Err(PlanError::Prohibited), "{label}");
    }
    for label in ["Display", "Repay later?", "Penghapus"] {
        let press = Action::Invoke { control: control(ControlKind::Button, label), expect: None };
        assert_eq!(of(press), Ok(()), "{label}");
    }

    let mut forged = plan(&[read()]);
    forged.steps[0].target.app.id = "com.x\" or anchor trusted".into();
    assert_eq!(forged.check(), Err(PlanError::BadApp));
    let mut blocked = plan(&[read()]);
    blocked.steps[0].target.app.id = "com.apple.keychainaccess".into();
    assert_eq!(blocked.check(), Err(PlanError::Blocked));
}

/// Sisa sebuah rencana memuat langkah yang sama persis, dengan nomor dari workflow-nya.
#[test]
fn the_rest_of_a_plan_keeps_its_numbers_and_its_steps() {
    let whole = plan(&[read(), write("a"), write("b"), send()]);
    assert_eq!((whole.number(3), whole.total(), whole.has_later()), (3, 4, false));
    let rest = whole.rest(2).unwrap();
    assert_eq!(rest.steps, whole.steps[2..]);
    assert_eq!(rest.part, Some(Part { from: 3, skipped: vec![], total: 4, answers: vec![] }));
    assert_eq!((rest.number(1), rest.number(2), rest.total(), rest.has_later()), (3, 4, 4, false));
    assert_eq!(rest.check(), Ok(()));
    assert_eq!(Plan::read(&rest.to_json()), Ok(rest.clone()));
    assert_eq!(
        rest.rest(1).unwrap().part,
        Some(Part { from: 4, skipped: vec![], total: 4, answers: vec![] })
    );
    assert_eq!((whole.rest(4), whole.rest(9), rest.rest(2)), (None, None, None));

    // Langkah yang sama tanpa penanda letaknya bukan rencana yang sama.
    let bare = Plan { part: None, ..rest.clone() };
    assert_ne!(bare.digest(), rest.digest());
    assert_ne!(bare.scope_digest(1), rest.scope_digest(1));
    assert_ne!(whole.scope_digest(3), rest.scope_digest(1));
}

#[test]
fn a_part_that_skips_steps_says_so_and_stays_inside_its_workflow() {
    let part =
        |from, skipped: &[usize], total| Part { from, skipped: skipped.to_vec(), total, answers: vec![] };
    let of = |part: Part| Plan { part: Some(part), ..plan(&[read(), read()]) };
    let staged = of(part(3, &[4, 7], 8));
    assert_eq!(staged.check(), Ok(()));
    assert_eq!((staged.number(1), staged.number(2), staged.has_later()), (3, 5, true));
    assert_eq!(staged.rest(1).unwrap().part, Some(part(5, &[7], 8)));
    assert!(!of(part(3, &[4], 5)).has_later());

    for bad in [
        part(0, &[], 5),
        part(5, &[], 5),
        part(4, &[], 3),
        part(2, &[], 21),
        part(3, &[2], 8),
        part(3, &[9], 8),
        part(3, &[5, 4], 8),
        part(3, &[4, 4], 8),
        part(3, &[4, 5], 5),
        part(3, &[3], 8),
    ] {
        assert_eq!(of(bad.clone()).check(), Err(PlanError::StepCount), "{bad:?}");
    }
}

#[test]
fn a_step_waits_a_bounded_time() {
    let waiting = |seconds| {
        let mut plan = plan(&[read()]);
        plan.steps[0].wait_s = Some(seconds);
        plan
    };
    assert_eq!((waiting(1).check(), waiting(120).check()), (Ok(()), Ok(())));
    assert_eq!(
        (waiting(0).check(), waiting(121).check()),
        (Err(PlanError::BadWait), Err(PlanError::BadWait))
    );
    assert_ne!(waiting(5).scope_digest(1), waiting(6).scope_digest(1));
}

#[test]
fn a_signer_is_apple_or_a_team_and_nothing_else() {
    for text in ["apple", "team:ABCDE12345"] {
        assert_eq!(Signer::parse(text).unwrap().to_string(), text);
    }
    for text in ["", "team:", "team:abcde12345", "team:ABCDE1234", "team:ABCDE123456", "adhoc", "Apple"] {
        assert_eq!(Signer::parse(text), None, "{text}");
    }
    assert_eq!(app(), target().app);
    assert_eq!(ActionKey::parse("shell.run"), None);
}

proptest! {
    /// AC-33: satu karakter yang berbeda di nilai mana pun menghasilkan digest lain.
    #[test]
    fn one_changed_character_changes_both_digests(
        value in "[ -~éü🙂]{1,60}", at in any::<prop::sample::Index>(), new in "[a-z]",
    ) {
        let mut chars: Vec<char> = value.chars().collect();
        let at = at.index(chars.len());
        let new = new.chars().next().unwrap();
        prop_assume!(chars[at] != new);
        chars[at] = new;
        let changed: String = chars.into_iter().collect();
        let (before, after) = (plan(&[write(&value)]), plan(&[write(&changed)]));
        prop_assert_ne!(before.digest(), after.digest());
        prop_assert_ne!(before.scope_digest(1), after.scope_digest(1));
    }
}
