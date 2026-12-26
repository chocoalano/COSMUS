//! Riwayat aktivitas: saringan, halaman, dan kaitannya dengan tugas dan agen.

mod common;

use common::{Studio, T0};
use cosmus_domain::{
    new_id,
    work::{Decision, Template},
};
use cosmus_storage_sqlite::{
    Activity, ActivityFilter, ActivityKind, AgentDraft, Finish, NewRole, Outcome, Pulse, Subject,
};

const ROLES: &[NewRole] = &[NewRole { key: "qa", name: "QA", description: "", instructions: "" }];

fn found(studio: &Studio, filter: &ActivityFilter) -> Vec<Activity> {
    studio.ws.activities(filter).unwrap().entries
}

fn actions(entries: &[Activity]) -> Vec<&str> {
    entries.iter().map(|entry| entry.action.as_str()).collect()
}

/// Satu checklist yang disetujui, satu yang gagal, dan satu agen baru.
fn busy() -> (Studio, String, String) {
    let studio = Studio::new();
    studio.ws.ensure_roles(ROLES, 1).unwrap();
    let good = studio.task("Checklist tayang", Template::Checklist, &[]);
    let run = studio.start(&good, 10);
    studio.work(20, None);
    studio.review(&good, &run, Decision::Approved);
    let bad = studio.task("Checklist gagal", Template::Checklist, &[]);
    let run = studio.start(&bad, 60);
    studio.ws.claim_run(T0 + 70).unwrap();
    let failed = Finish::Failed { code: "MODEL_TIMEOUT", partial: None };
    studio.ws.finish_run(&run, failed, T0 + 80).unwrap();
    let draft = AgentDraft { name: "Wulan", role_key: "qa", sprite: "mira" };
    studio.ws.create_agent(&studio.at(90), &draft, &new_id()).unwrap();
    (studio, good, bad)
}

#[test]
fn every_entry_says_who_did_what_to_which_task() {
    let (studio, _, bad) = busy();
    let all = found(&studio, &ActivityFilter::default());
    assert_eq!(all[0].action, "agent.create");
    assert_eq!((all[0].agent.as_deref(), all[0].actor.as_deref()), (Some("Wulan"), Some("pemilik")));
    let failed = &all[1];
    assert_eq!((failed.action.as_str(), failed.outcome), ("run.failed", Outcome::Failed));
    assert_eq!((failed.code.as_deref(), failed.actor.as_deref()), (Some("MODEL_TIMEOUT"), None));
    assert_eq!((failed.agent.as_deref(), failed.at_ms), (Some("Sari"), T0 + 80));
    let Subject::Task { task_id, title, run_id, .. } = &failed.subject else { panic!("{failed:?}") };
    assert_eq!((task_id, title.as_str(), run_id.is_some()), (&bad, "Checklist gagal", true));
}

#[test]
fn filters_and_pages_narrow_the_same_list() {
    let (studio, ..) = busy();
    let any = ActivityFilter::default();
    let failed = found(&studio, &ActivityFilter { outcome: Some(Outcome::Failed), ..any.clone() });
    assert_eq!(actions(&failed), ["run.failed"]);
    let crew = found(&studio, &ActivityFilter { kind: Some(ActivityKind::Crew), ..any.clone() });
    assert_eq!(actions(&crew), ["agent.create"]);
    let planner = ActivityFilter { agent_id: Some(studio.agents[0].clone()), ..any.clone() };
    assert!(found(&studio, &planner).is_empty(), "agen ini belum mengerjakan apa pun");
    let late = ActivityFilter { from_ms: Some(T0 + 60), to_ms: Some(T0 + 90), ..any.clone() };
    assert_eq!(actions(&found(&studio, &late)), ["run.failed", "run.start"]);

    let total = studio.ws.activities(&any).unwrap().total;
    let mut paged = Vec::new();
    for page in 0.. {
        let part = studio.ws.activities(&ActivityFilter { page, per_page: 3, ..any.clone() }).unwrap();
        assert_eq!((part.total, part.pages), (total, total.div_ceil(3)));
        if part.page < page {
            break;
        }
        paged.extend(part.entries);
    }
    assert_eq!(paged, found(&studio, &any), "tiap baris muncul tepat sekali");
    let nothing = ActivityFilter { from_ms: Some(T0 * 2), page: 9, ..any };
    let nothing = studio.ws.activities(&nothing).unwrap();
    assert_eq!((nothing.total, nothing.page, nothing.pages), (0, 0, 1));
}

/// Tindakan baru tanpa kelompok tetap terlihat, yaitu di kelompok terakhir.
#[test]
fn every_action_belongs_to_exactly_one_kind() {
    let (studio, ..) = busy();
    let total = studio.ws.activities(&ActivityFilter::default()).unwrap().total;
    let mut sum = 0;
    for kind in ActivityKind::ALL {
        let page = studio.ws.activities(&ActivityFilter { kind: Some(kind), ..Default::default() }).unwrap();
        assert!(page.entries.iter().all(|entry| ActivityKind::of(&entry.action) == kind));
        sum += page.total;
    }
    assert_eq!(sum, total);
    assert_eq!(ActivityKind::of("sesuatu.baru"), ActivityKind::Workspace);
}

#[test]
fn the_pulse_counts_what_is_running_and_waiting_now() {
    let studio = Studio::new();
    assert_eq!(studio.ws.pulse().unwrap(), Pulse::default());
    for title in ["Satu", "Dua"] {
        let task = studio.task(title, Template::Checklist, &[]);
        studio.start(&task, 10);
    }
    studio.ws.claim_run(T0 + 20).unwrap();
    assert_eq!(studio.ws.pulse().unwrap(), Pulse { running: 1, queued: 1, awaiting_approval: 0 });
}
