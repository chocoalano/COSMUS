//! Agen dan peran buatan pengguna. Tugas dan riwayat lama harus tetap tersambung.

mod common;

use common::Studio;
use cosmus_domain::{
    new_id,
    work::{Decision, TaskStatus, Template},
};
use cosmus_storage_sqlite::{Agent, AgentDraft, CrewError, HandOver, NewRole, RoleDraft, StoreError};

const ROLES: &[NewRole] = &[
    NewRole { key: "planner", name: "Planner", description: "", instructions: "Susun langkahnya." },
    NewRole { key: "coder", name: "Coder", description: "", instructions: "" },
    NewRole { key: "qa", name: "QA", description: "", instructions: "" },
];
const WRITER: RoleDraft<'_> = RoleDraft {
    name: "Penulis rilis",
    description: "Menulis catatan rilis.",
    instructions: "Tulis tiga kalimat.",
};

fn studio() -> Studio {
    let studio = Studio::new();
    studio.ws.ensure_roles(ROLES, 1).unwrap();
    studio
}

fn agent(studio: &Studio, id: &str) -> Agent {
    studio.ws.agents().unwrap().into_iter().find(|agent| agent.id == id).unwrap()
}

fn crew_error(result: Result<impl std::fmt::Debug, StoreError>) -> CrewError {
    match result.unwrap_err() {
        StoreError::Crew(error) => error,
        other => panic!("{other}"),
    }
}

/// Meminta satu checklist, yang selalu bisa berjalan tanpa model.
fn request(studio: &Studio, task: &str, after: i64) -> Result<String, StoreError> {
    studio.try_start(task, after, &[], &new_id())
}

#[test]
fn a_new_agent_with_a_new_role_survives_a_restart() {
    let mut studio = studio();
    let role = studio.ws.create_role(&studio.at(1), &WRITER, "k-peran").unwrap();
    let draft = AgentDraft { name: "  Wulan  ", role_key: &role, sprite: "mira" };
    let id = studio.ws.create_agent(&studio.at(2), &draft, "k-agen").unwrap();
    assert_eq!(studio.ws.create_agent(&studio.at(3), &draft, "k-agen").unwrap(), id, "klik ganda");
    studio.reopen();

    let made = agent(&studio, &id);
    assert_eq!((made.name.as_str(), made.role_name.as_str()), ("Wulan", "Penulis rilis"));
    assert_eq!((made.sprite.as_str(), made.home_room.as_str(), made.is_active), ("mira", "hall", true));
    assert_eq!(studio.ws.agents().unwrap().len(), 4);

    let renamed = AgentDraft { name: "Wulan Sari", role_key: "qa", sprite: "sari" };
    studio.ws.update_agent(&studio.at(4), &id, made.version, &renamed).unwrap();
    let stale = studio.ws.update_agent(&studio.at(5), &id, made.version, &renamed);
    assert!(matches!(stale, Err(StoreError::VersionConflict)));
    studio.reopen();
    let changed = agent(&studio, &id);
    assert_eq!((changed.name.as_str(), changed.role_name.as_str()), ("Wulan Sari", "QA"));
    assert_eq!(changed.home_room, "qa", "pindah ke ruang rekan seperannya");
    assert!(studio.ws.audit_intact().unwrap());
}

#[test]
fn unusable_names_and_roles_are_refused() {
    let studio = studio();
    let by = studio.at(1);
    let long = "x".repeat(2_001);
    let name = |name| studio.ws.create_agent(&by, &AgentDraft { name, role_key: "qa", sprite: "raka" }, "k");
    assert!(matches!(name(" "), Err(StoreError::InvalidTitle)));
    assert!(matches!(name("a\u{202E}b"), Err(StoreError::InvalidTitle)));
    let unknown = AgentDraft { name: "A", role_key: "tidak-ada", sprite: "raka" };
    assert!(matches!(studio.ws.create_agent(&by, &unknown, "k"), Err(StoreError::Missing)));

    let taken = RoleDraft { name: "qa", ..WRITER };
    assert_eq!(crew_error(studio.ws.create_role(&by, &taken, "k")), CrewError::RoleNameTaken);
    let wordy = RoleDraft { instructions: &long, ..WRITER };
    assert!(matches!(studio.ws.create_role(&by, &wordy, "k"), Err(StoreError::InvalidText)));
    assert_eq!((studio.ws.agents().unwrap().len(), studio.ws.roles().unwrap().len()), (3, 3));
}

#[test]
fn the_office_has_thirty_seats() {
    let studio = studio();
    let draft = AgentDraft { name: "Agen", role_key: "qa", sprite: "raka" };
    for number in 0..27 {
        studio.ws.create_agent(&studio.at(1), &draft, &format!("k-{number}")).unwrap();
    }
    assert_eq!(crew_error(studio.ws.create_agent(&studio.at(2), &draft, "k-lebih")), CrewError::OfficeFull);
    let leaves = agent(&studio, &studio.agents[0]);
    studio.ws.dismiss_agent(&studio.at(3), &leaves.id, leaves.version, HandOver::Unassigned).unwrap();
    studio.ws.create_agent(&studio.at(4), &draft, "k-lebih").unwrap();
}

#[test]
fn a_run_keeps_the_instructions_it_was_asked_with() {
    let studio = studio();
    let checker = studio.agents[2].clone();
    let role = studio.ws.roles().unwrap().into_iter().find(|role| role.key == "qa").unwrap();
    let first = RoleDraft { name: "QA", description: "", instructions: "Periksa angka." };
    studio.ws.update_role(&studio.at(1), "qa", role.version, &first).unwrap();
    let task = studio.task("Checklist", Template::Checklist, &[]);
    let run = request(&studio, &task, 2).unwrap();

    let second = RoleDraft { instructions: "Periksa ejaan.", ..first };
    studio.ws.update_role(&studio.at(3), "qa", role.version + 1, &second).unwrap();
    let old = agent(&studio, &checker);
    let renamed = AgentDraft { name: "Sekar", role_key: "qa", sprite: "sari" };
    studio.ws.update_agent(&studio.at(4), &checker, old.version, &renamed).unwrap();

    let job = studio.ws.claim_run(studio.at(5).now_ms).unwrap().unwrap();
    assert_eq!((job.run_id.as_str(), job.agent_name.as_str()), (run.as_str(), "Sari"));
    assert_eq!(job.role.unwrap().instructions, "Periksa angka.");
    let stored: String = studio
        .ws
        .connection()
        .query_row("SELECT snapshot_json FROM task_runs WHERE id = ?1", [&run], |row| row.get(0))
        .unwrap();
    let stored: serde_json::Value = serde_json::from_str(&stored).unwrap();
    assert_eq!((&stored["agent_version"], &stored["role"]["version"]), (&old.version.into(), &2.into()));
}

#[test]
fn a_paused_agent_takes_no_new_work() {
    let studio = studio();
    let checker = agent(&studio, &studio.agents[2]);
    let task = studio.task("Checklist", Template::Checklist, &[]);
    studio.ws.set_agent_active(&studio.at(2), &checker.id, checker.version, false).unwrap();
    assert!(!agent(&studio, &checker.id).is_active);
    assert_eq!(crew_error(request(&studio, &task, 3)), CrewError::Inactive);
    let draft = studio.draft("Baru", Template::Checklist, &[]);
    let refused = studio.ws.create_task(&studio.at(4), &studio.project, &draft, "k-baru");
    assert_eq!(crew_error(refused), CrewError::Inactive);
    // Isi tugasnya masih bisa diperbaiki.
    let version = studio.seen(&task).version;
    let edited = studio.draft("Checklist 2", Template::Checklist, &[]);
    studio.ws.update_task(&studio.at(5), &task, version, &edited).unwrap();

    studio.ws.set_agent_active(&studio.at(6), &checker.id, checker.version + 1, true).unwrap();
    request(&studio, &task, 7).unwrap();
}

#[test]
fn an_agent_with_a_live_run_stays_until_it_ends() {
    let studio = studio();
    let checker = agent(&studio, &studio.agents[2]);
    let task = studio.task("Checklist", Template::Checklist, &[]);
    let run = request(&studio, &task, 2).unwrap();
    let load = studio.ws.agent_load(&checker.id).unwrap();
    assert_eq!((load.open_tasks, load.live_runs, load.all_runs), (1, 1, 1));
    let dismiss = |after| {
        studio.ws.dismiss_agent(&studio.at(after), &checker.id, checker.version, HandOver::Unassigned)
    };
    assert_eq!(crew_error(dismiss(3)), CrewError::Busy);
    assert_eq!(studio.ws.agents().unwrap().len(), 3);

    studio.ws.cancel_run(&studio.at(4), &run).unwrap();
    dismiss(5).unwrap();
    assert_eq!(studio.ws.agents().unwrap().len(), 2);
}

#[test]
fn dismissing_hands_over_open_tasks_and_keeps_the_history() {
    let mut studio = studio();
    let done = studio.task("Selesai", Template::Checklist, &[]);
    let run = request(&studio, &done, 2).unwrap();
    studio.work(3, None);
    studio.review(&done, &run, Decision::Approved);
    let open = studio.task("Terbuka", Template::Checklist, &[]);
    let (leaves, heir) = (agent(&studio, &studio.agents[2]), studio.agents[0].clone());

    let to_self =
        studio.ws.dismiss_agent(&studio.at(5), &leaves.id, leaves.version, HandOver::To(&leaves.id));
    assert!(matches!(to_self, Err(StoreError::InvalidState)));
    studio.ws.dismiss_agent(&studio.at(6), &leaves.id, leaves.version, HandOver::To(&heir)).unwrap();
    studio.reopen();

    assert_eq!(studio.seen(&open).agent_id.as_ref(), Some(&heir));
    assert_eq!(studio.seen(&open).status, TaskStatus::Ready);
    let kept = studio.seen(&done);
    assert_eq!((kept.agent_id.as_ref(), kept.status), (Some(&leaves.id), TaskStatus::Approved));
    assert_eq!(studio.ws.agent_load(&leaves.id).unwrap().all_runs, 1);
    assert!(studio.ws.agent_xp().unwrap().contains_key(&leaves.id));

    // Tanpa penerima, tugas yang siap kembali menjadi draf.
    let next = agent(&studio, &heir);
    studio.ws.dismiss_agent(&studio.at(7), &heir, next.version, HandOver::Unassigned).unwrap();
    let left = studio.seen(&open);
    assert_eq!((left.agent_id, left.status), (None, TaskStatus::Draft));
    assert!(studio.ws.audit_intact().unwrap());
    // Kantor yang pernah terisi tidak diisi ulang.
    studio.ws.ensure_office(&[], 1).unwrap();
    assert_eq!(studio.ws.agents().unwrap().len(), 1);
}

#[test]
fn a_role_in_use_cannot_be_archived() {
    let studio = studio();
    let role = studio.ws.create_role(&studio.at(1), &WRITER, "k").unwrap();
    let draft = AgentDraft { name: "Wulan", role_key: &role, sprite: "mira" };
    let id = studio.ws.create_agent(&studio.at(2), &draft, "k").unwrap();
    assert_eq!(crew_error(studio.ws.archive_role(&studio.at(3), &role, 1)), CrewError::RoleInUse);
    studio.ws.dismiss_agent(&studio.at(4), &id, 1, HandOver::Unassigned).unwrap();
    studio.ws.archive_role(&studio.at(5), &role, 1).unwrap();
    assert_eq!(studio.ws.roles().unwrap().len(), 3);
    // Namanya bisa dipakai lagi, dan peran bawaan yang sudah ada tidak ditimpa.
    studio.ws.create_role(&studio.at(6), &WRITER, "k-2").unwrap();
    studio.ws.ensure_roles(ROLES, 7).unwrap();
    assert_eq!(studio.ws.roles().unwrap().len(), 4);
}
