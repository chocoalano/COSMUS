//! Definisi workflow hanya berisi yang dikenal, dan rencananya hanya berisi nilai literal.

use cosmus_approval::{Action, App, Control, ControlKind, PlanError, Signer, Target};
use cosmus_domain::automation::{Platform, Risk};
use cosmus_workflow_engine::{Change, Definition, FlowError, StepDraft};

fn control(kind: ControlKind, label: &str) -> Control {
    Control { kind, identifier: None, label: Some(label.into()), window: None, origin: None }
}

fn write(value: &str) -> Action {
    Action::SetText { control: control(ControlKind::TextArea, "Isi"), value: value.into() }
}

fn step(target: &str, action: Action, ask: Option<&str>) -> StepDraft {
    StepDraft { ask: ask.map(Into::into), ..StepDraft::new(target, action) }
}

fn target(id: &str, bundle: &str, grant_version: u32) -> Target {
    let app = App { platform: Platform::MacOs, id: bundle.into(), signer: Signer::Apple };
    Target { id: id.into(), name: "Editor".into(), app, grant_version }
}

/// Baca, isi dengan nilai tetap, lalu isi dengan nilai yang ditanyakan.
fn definition() -> Definition {
    let read = Action::Read { control: control(ControlKind::TextArea, "Isi") };
    Definition::new(vec![
        step("tg-1", read, None),
        step("tg-1", write("tetap"), None),
        step("tg-2", write(""), Some("Judul laporan")),
    ])
}

fn targets() -> Vec<Target> {
    vec![target("tg-2", "com.contoh.dua", 7), target("tg-1", "com.contoh.satu", 3)]
}

#[test]
fn a_definition_survives_storage_unchanged() {
    let definition = definition();
    definition.check().unwrap();
    let read = Definition::read(&definition.to_json()).unwrap();
    assert_eq!(read, definition);
    assert_eq!(read.digest(), definition.digest());
    assert_eq!(definition.risk(), Risk::UiWrite);
}

#[test]
fn a_definition_with_something_unknown_is_refused() {
    let json = definition().to_json();
    let cases = [
        json.replace(r#""schema":1"#, r#""schema":2"#),
        json.replace(r#""schema":1"#, r#""schema":1,"auto_approve":true"#),
        json.replace(r#""ask":"Judul laporan""#, r#""ask":"Judul laporan","risk":"read_only""#),
        json.replace("ui.read", "shell.run"),
        json.replace(r#""key":"ui.read""#, r#""key":"ui.read","command":"ls""#),
        "[]".into(),
        String::new(),
    ];
    for case in cases {
        assert_ne!(case, json);
        assert_eq!(Definition::read(&case).unwrap_err(), FlowError::Plan(PlanError::Unreadable), "{case}");
    }
}

#[test]
fn the_plan_takes_every_target_and_value_literally() {
    let definition = definition();
    let asks: Vec<_> = definition.asks().collect();
    assert_eq!(asks, [(3, "Judul laporan", true)]);

    let values = ["Laporan \u{202E}akhir".to_owned()];
    let plan = definition.plan("v-1", &targets(), &values).unwrap();
    assert_eq!(plan.version_id, "v-1");
    assert_eq!(plan.definition_digest, definition.digest().to_string());
    let seen: Vec<_> =
        plan.steps.iter().map(|step| (step.target.app.id.as_str(), step.target.grant_version)).collect();
    assert_eq!(seen, [("com.contoh.satu", 3), ("com.contoh.satu", 3), ("com.contoh.dua", 7)]);
    assert_eq!(plan.steps[1].action, write("tetap"));
    assert_eq!(plan.steps[2].action, write(&values[0]));
    assert_eq!(definition.values_in(&plan).unwrap(), values, "nilai lama bisa diajukan ulang");
}

#[test]
fn a_plan_is_refused_when_a_target_or_value_is_missing_or_extra() {
    let definition = definition();
    let value = || "x".to_owned();
    let plan = |targets: &[Target], values: &[String]| definition.plan("v", targets, values).unwrap_err();
    assert_eq!(plan(&targets()[..1], &[value()]), FlowError::UnknownTarget);
    assert_eq!(plan(&targets(), &[]), FlowError::Values);
    assert_eq!(plan(&targets(), &[value(), value()]), FlowError::Values);
    assert_eq!(plan(&targets(), &["\u{7}".into()]), FlowError::Plan(PlanError::BadValue));
    let blocked = [target("tg-1", "com.apple.Terminal", 1), target("tg-2", "com.contoh.dua", 1)];
    assert_eq!(plan(&blocked, &[value()]), FlowError::Plan(PlanError::Blocked));

    let mut other = definition.plan("v", &targets(), &[value()]).unwrap();
    other.definition_digest = "0".repeat(64);
    assert_eq!(definition.values_in(&other), None, "nilainya milik definisi lain");
}

#[test]
fn a_definition_must_be_clear_before_it_is_stored() {
    let press = Action::Invoke { control: control(ControlKind::Button, "Hapus semua"), expect: None };
    let read = Action::Read { control: control(ControlKind::TextArea, "Isi") };
    let cases = [
        (vec![], FlowError::Plan(PlanError::StepCount)),
        (vec![step("t", Action::Launch, None); 21], FlowError::Plan(PlanError::StepCount)),
        (vec![step("t", press, None)], FlowError::Plan(PlanError::Prohibited)),
        (vec![step("t", read, Some("Isi"))], FlowError::BadQuestion),
        (vec![step("t", write("sudah ada"), Some("Isi"))], FlowError::BadQuestion),
        (vec![step("t", write(""), Some("a\u{202E}b"))], FlowError::BadQuestion),
        (vec![step("", Action::Launch, None)], FlowError::UnknownTarget),
    ];
    for (steps, expected) in cases {
        let definition = Definition::new(steps);
        assert_eq!(definition.check().unwrap_err(), expected);
        assert_eq!(Definition::read(&definition.to_json()).unwrap_err(), expected);
    }
}

/// Yang ditinjau sebelum sebuah versi aktif: langkah yang tetap, baru, dan hilang, menurut urutannya.
#[test]
fn a_new_version_shows_exactly_which_steps_changed() {
    let of = |values: &[&str]| {
        Definition::new(values.iter().map(|value| step("tg-1", write(value), None)).collect())
    };
    let seen = |new: &[&str], old: Option<&[&str]>| -> Vec<(Change, String)> {
        let (new, old) = (of(new), old.map(of));
        let changes = new.changes(old.as_ref());
        let value = |step: &StepDraft| match &step.action {
            Action::SetText { value, .. } => value.clone(),
            _ => panic!("langkah lain"),
        };
        changes.into_iter().map(|(change, step)| (change, value(step))).collect()
    };
    let list = |items: &[(Change, &str)]| -> Vec<(Change, String)> {
        items.iter().map(|(change, value)| (*change, (*value).to_owned())).collect()
    };
    use Change::{Added, Removed, Same};
    assert_eq!(seen(&["a", "b"], None), list(&[(Added, "a"), (Added, "b")]));
    assert_eq!(seen(&["a", "b"], Some(&["a", "b"])), list(&[(Same, "a"), (Same, "b")]));
    assert_eq!(
        seen(&["a", "x", "c"], Some(&["a", "b", "c"])),
        list(&[(Same, "a"), (Removed, "b"), (Added, "x"), (Same, "c")])
    );
    assert_eq!(seen(&["b", "a"], Some(&["a", "b"])), list(&[(Removed, "a"), (Same, "b"), (Added, "a")]));
    assert_eq!(seen(&["c"], Some(&["a", "b", "c", "d"])).iter().filter(|(c, _)| *c == Removed).count(), 3);
}
