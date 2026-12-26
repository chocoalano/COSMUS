//! Audit workspace. AC-40.

mod common;

use common::{DAY, Studio, T0};
use cosmus_domain::work::Template;
use cosmus_storage_sqlite::Outcome;

fn busy_studio() -> Studio {
    let studio = Studio::new();
    for title in ["Satu", "Dua", "Tiga"] {
        studio.task(title, Template::Checklist, &[]);
    }
    assert!(studio.ws.audit_intact().unwrap());
    studio
}

/// Trigger dimatikan lebih dulu, seperti yang bisa dilakukan orang yang memegang kunci database.
fn tamper(studio: &Studio, sql: &str) {
    let drop = "DROP TRIGGER audit_no_update; DROP TRIGGER audit_delete_after_checkpoint; DROP TRIGGER audit_chain_continues;";
    studio.ws.connection().execute_batch(drop).unwrap();
    studio.ws.connection().execute_batch(sql).unwrap();
}

#[test]
fn changing_inserting_or_deleting_an_entry_is_detected() {
    let attacks = [
        "UPDATE audit_events SET outcome = 'denied' WHERE sequence = 2",
        "UPDATE audit_events SET details_json = '{}' WHERE sequence = 3",
        "UPDATE audit_events SET created_at_ms = created_at_ms + 1 WHERE sequence = 2",
        "UPDATE audit_events SET principal_id = NULL, actor_kind = 'system' WHERE sequence = 2",
        "DELETE FROM audit_events WHERE sequence = 2",
        "DELETE FROM audit_events WHERE sequence = (SELECT max(sequence) FROM audit_events)",
        "DELETE FROM audit_events",
        "INSERT INTO audit_events SELECT NULL, 'x', actor_kind, principal_id, session_id, action, subject_type, \
         subject_id, outcome, details_json, created_at_ms, entry_hash, \
         'ffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffffff' FROM audit_events ORDER BY sequence DESC LIMIT 1",
    ];
    for attack in attacks {
        let studio = busy_studio();
        tamper(&studio, attack);
        assert!(!studio.ws.audit_intact().unwrap(), "tidak terdeteksi: {attack}");
    }
}

/// Checkpoint buatan sendiri tidak bisa dipakai untuk menyembunyikan penghapusan.
#[test]
fn a_forged_checkpoint_does_not_hide_a_deletion() {
    let studio = busy_studio();
    tamper(
        &studio,
        "INSERT INTO audit_checkpoints SELECT sequence, entry_hash, 1 FROM audit_events WHERE sequence = 3;
         DELETE FROM audit_events WHERE sequence <= 3;",
    );
    assert!(!studio.ws.audit_intact().unwrap());
}

#[test]
fn old_entries_leave_only_after_a_checkpoint_that_belongs_to_the_chain() {
    let studio = busy_studio();
    let before = studio.count("audit_events");
    assert_eq!(studio.ws.prune_audit(T0 + 89 * DAY).unwrap(), 0);
    assert_eq!(studio.ws.prune_audit(T0 + 91 * DAY).unwrap(), before as usize);
    assert_eq!(studio.count("audit_checkpoints"), 1);
    assert!(studio.ws.audit_intact().unwrap());
    studio.ws.create_project(&studio.at(92 * DAY), "Sesudahnya", "k").unwrap();
    assert!(studio.ws.audit_intact().unwrap());
    // Putaran kedua membuang juga baris checkpoint yang pertama.
    assert_eq!(studio.ws.prune_audit(T0 + 190 * DAY).unwrap(), 2);
    assert!(studio.ws.audit_intact().unwrap());
    assert_eq!(studio.ws.prune_audit(T0 + 190 * DAY).unwrap(), 0);
}

/// Peristiwa menyebut ID dan hasil, bukan isi pekerjaan.
#[test]
fn entries_never_carry_what_the_user_wrote() {
    let studio = Studio::new();
    let marker = "PENANDA-7f3a";
    let waits: [String; 0] = [];
    let draft = cosmus_storage_sqlite::TaskDraft {
        title: marker,
        instructions: marker,
        ..studio.draft("", Template::Checklist, &waits)
    };
    let task = studio.ws.create_task(&studio.at(1), &studio.project, &draft, "k").unwrap();
    studio.ws.create_project(&studio.at(1), marker, "k2").unwrap();
    let new = cosmus_storage_sqlite::NewDocument { title: marker, kind: "text", text: marker };
    studio.ws.import_document(&studio.at(1), &studio.project, &new, "k3").unwrap();
    let run = studio.start(&task, 2);
    studio.ws.claim_run(T0 + 3).unwrap().unwrap();
    studio.ws.finish_run(&run, cosmus_storage_sqlite::Finish::Succeeded { text: marker }, T0 + 4).unwrap();
    let review = cosmus_storage_sqlite::NewReview {
        run_id: &run,
        expected_version: studio.seen(&task).version,
        decision: cosmus_domain::work::Decision::RevisionRequested,
        note: marker,
    };
    studio.ws.review(&studio.at(5), &review).unwrap();
    for table in ["audit_events", "event_journal", "command_dedup"] {
        let column = match table {
            "audit_events" => "action || subject_type || coalesce(subject_id, '') || details_json",
            "event_journal" => "event_type || payload_json",
            _ => "operation_scope || request_key || payload_digest || result_json",
        };
        let sql = format!("SELECT coalesce(group_concat({column}), '') FROM {table}");
        let all: String = studio.ws.connection().query_row(&sql, [], |r| r.get(0)).unwrap();
        assert!(!all.is_empty() && !all.contains(marker), "{table}: {all}");
    }
}

#[test]
fn a_refused_request_is_recorded_as_denied() {
    let studio = Studio::new();
    studio.ws.record_denial(&studio.at(5), "task.review").unwrap();
    let last = studio.ws.audit_events(1).unwrap().remove(0);
    assert_eq!((last.action.as_str(), last.outcome), ("task.review", Outcome::Denied));
    assert_eq!((last.actor.as_deref(), last.at_ms), (Some("pemilik"), T0 + 5));
}
