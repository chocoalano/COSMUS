#![cfg(feature = "pilot")]

mod common;

use common::{DAY, MemoryVault, T0};
use cosmus_pilot::{Claims, Consent, Decision, Document, Evidence, Facts, Participant, SCOPE};
use cosmus_storage_sqlite::{DeliveryStep, PilotStore, StoreError};

fn evidence(id: &str, version: &str, decision: Decision) -> Evidence {
    let document = |text: &str| Document::fill(text, version, "9 Januari 2027", &Facts::new()).unwrap();
    let consent = Consent {
        id: id.into(),
        participant: Participant::new("UND-7", "Sitti", "PT Contoh", "Manajer").unwrap(),
        decision,
        decided_at_ms: T0,
        terms: document("# Syarat\n\nNaskah versi {{VERSI}}."),
        privacy: document("# Privasi\n\nNaskah."),
        app_version: "0.1.0".into(),
    };
    consent.into_evidence()
}

fn claims(id: &str, evidence: &Evidence) -> Claims {
    Claims {
        id: id.into(),
        participant_id: "UND-7".into(),
        evidence_id: evidence.consent.id.clone(),
        evidence_sha256: evidence.pdf_sha256.clone(),
        scope: SCOPE.into(),
        starts_at_ms: T0,
        expires_at_ms: T0 + DAY,
        issued_at_ms: T0,
        installation_id: None,
        reference: None,
    }
}

#[test]
fn a_proof_is_read_back_byte_for_byte_after_newer_terms_and_a_restart() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let first = evidence("CSM-1", "1.0", Decision::Accepted);
    let installation = {
        let store = PilotStore::open(dir.path(), &vault, T0).unwrap();
        store.save_participant(&first.consent.participant, T0).unwrap();
        store.keep(&first).unwrap();
        store.keep(&evidence("CSM-2", "2.0", Decision::Declined)).unwrap();
        store.installation_id().unwrap()
    };
    let store = PilotStore::open(dir.path(), &vault, T0 + DAY).unwrap();
    assert_eq!(store.evidence("CSM-1").unwrap(), first);
    assert_eq!(store.participant().unwrap(), Some(first.consent.participant.clone()));
    assert_eq!(store.installation_id().unwrap(), installation);
    let ids: Vec<_> = store.consents().unwrap().into_iter().map(|entry| (entry.id, entry.decision)).collect();
    assert_eq!(ids, [("CSM-2".into(), Decision::Declined), ("CSM-1".into(), Decision::Accepted)]);
    assert!(matches!(store.evidence("CSM-3"), Err(StoreError::Missing)));

    let raw = std::fs::read(dir.path().join("pilot.db")).unwrap();
    assert!(!raw.windows(5).any(|part| part == b"Sitti"), "isinya terenkripsi");
}

#[test]
fn decisions_and_license_terms_cannot_be_rewritten() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let store = PilotStore::open(dir.path(), &vault, T0).unwrap();
    let kept = evidence("CSM-1", "1.0", Decision::Accepted);
    store.save_participant(&kept.consent.participant, T0).unwrap();
    store.keep(&kept).unwrap();
    store.delivered("CSM-1", DeliveryStep::Saved, T0).unwrap();
    store.activate(&claims("LIC-1", &kept), T0).unwrap();
    for attack in [
        "UPDATE consents SET name = 'Lain'",
        "DELETE FROM consents",
        "UPDATE participant SET id = 'UND-8'",
        "UPDATE deliveries SET step = 'chat_opened'",
        "UPDATE licenses SET expires_at_ms = expires_at_ms + 1",
        "DELETE FROM licenses",
    ] {
        assert!(store.connection().execute_batch(attack).is_err(), "{attack}");
    }
    store.end_license("LIC-1", "expired", T0 + DAY).unwrap();
    let revive = "UPDATE licenses SET state = 'active', reason = NULL, ended_at_ms = NULL";
    assert!(store.connection().execute_batch(revive).is_err());
    assert!(matches!(store.activate(&claims("LIC-1", &kept), T0), Err(StoreError::InvalidState)));
}

#[test]
fn a_proof_that_no_longer_matches_its_fingerprint_is_refused() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let store = PilotStore::open(dir.path(), &vault, T0).unwrap();
    store.keep(&evidence("CSM-1", "1.0", Decision::Accepted)).unwrap();
    let tamper = "DROP TRIGGER consents_are_final; UPDATE consents SET terms_text = 'Naskah lain'";
    store.connection().execute_batch(tamper).unwrap();
    assert!(matches!(store.evidence("CSM-1"), Err(StoreError::DamagedRow)));
}

#[test]
fn only_one_license_is_active_and_its_removal_is_recorded() {
    let (dir, vault) = (tempfile::tempdir().unwrap(), MemoryVault::default());
    let store = PilotStore::open(dir.path(), &vault, T0).unwrap();
    let kept = evidence("CSM-1", "1.0", Decision::Accepted);
    store.keep(&kept).unwrap();
    store.activate(&claims("LIC-1", &kept), T0).unwrap();
    store.activate(&claims("LIC-1", &kept), T0 + 5).unwrap();
    store.activate(&claims("LIC-2", &kept), T0 + 10).unwrap();
    store.end_license("LIC-2", "expired", T0 + DAY).unwrap();
    store.end_license("LIC-2", "lain", T0 + 2 * DAY).unwrap();
    let [second, first] = store.licenses().unwrap().try_into().unwrap();
    assert_eq!(first.ended, Some(("replaced".into(), T0 + 10)));
    assert_eq!((second.ended, second.erased_at_ms), (Some(("expired".into(), T0 + DAY)), None));
    store.license_erased(T0 + DAY + 1).unwrap();
    assert_eq!(store.licenses().unwrap()[0].erased_at_ms, Some(T0 + DAY + 1));
}
