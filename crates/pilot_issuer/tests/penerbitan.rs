use cosmus_pilot::{
    Consent, Decision, Document, Evidence, Facts, License, Participant, SigningKey, day_start,
    digest_reference,
};
use cosmus_pilot_issuer::{IssueError, Ledger, Request, issue};

const DAY: i64 = 86_400_000;

fn evidence(id: &str) -> Evidence {
    let document = |text| Document::fill(text, "1.0", "9 Januari 2027", &Facts::new()).unwrap();
    let consent = Consent {
        id: id.into(),
        participant: Participant::new("UND-7", "Sitti", "", "").unwrap(),
        decision: Decision::Accepted,
        decided_at_ms: day_start("2027-01-08").unwrap(),
        terms: document("# Syarat\n\nIsi."),
        privacy: document("# Privasi\n\nIsi."),
        app_version: "0.1.0".into(),
    };
    consent.into_evidence()
}

fn request<'a>(pdf: &'a [u8], evidence_id: &'a str) -> Request<'a> {
    Request {
        pdf,
        evidence_id,
        starts_at_ms: day_start("2027-01-09").unwrap(),
        days: 14,
        installation_id: None,
        reference: Some("pemilik@contoh.id"),
        may_replace: false,
        now_ms: day_start("2027-01-08").unwrap() + 1,
    }
}

#[test]
fn a_received_proof_becomes_one_recorded_license() {
    let (dir, key) = (tempfile::tempdir().unwrap(), SigningKey::generate().unwrap());
    let ledger = Ledger::at(&dir.path().join("a/catatan.jsonl"));
    let evidence = evidence("CSM-AAAA1111");
    let (code, issued) = issue(&key, &ledger, &request(&evidence.pdf, " csm-aaaa1111 ")).unwrap();

    let license = License::read(&code, &key.public()).unwrap();
    assert_eq!(license.is_for("UND-7", "CSM-AAAA1111", &evidence.pdf_sha256, "mac"), Ok(()));
    assert_eq!(license.claims().expires_at_ms - license.claims().starts_at_ms, 14 * DAY);
    assert_eq!(license.claims().reference, Some(digest_reference("pemilik@contoh.id")));
    assert_eq!(ledger.read().unwrap(), [issued]);
    let written = std::fs::read_to_string(dir.path().join("a/catatan.jsonl")).unwrap();
    assert!(!written.contains(&code), "kodenya tidak disimpan di catatan");

    let twice = issue(&key, &ledger, &request(&evidence.pdf, "CSM-AAAA1111"));
    assert!(matches!(twice, Err(IssueError::AlreadyIssued(..))));
    let again = Request { may_replace: true, ..request(&evidence.pdf, "CSM-AAAA1111") };
    issue(&key, &ledger, &again).unwrap();
    assert_eq!(ledger.read().unwrap().len(), 2);
}

#[test]
fn a_proof_that_does_not_match_gets_no_license() {
    let (dir, key) = (tempfile::tempdir().unwrap(), SigningKey::generate().unwrap());
    let ledger = Ledger::at(&dir.path().join("catatan.jsonl"));
    let pdf = evidence("CSM-AAAA1111").pdf;
    let refused = |request: &Request<'_>| issue(&key, &ledger, request).unwrap_err();
    assert!(
        matches!(refused(&request(&pdf, "CSM-BBBB2222")), IssueError::OtherEvidence(id) if id == "CSM-AAAA1111")
    );
    assert!(matches!(refused(&request(b"%PDF-1.4 lain", "CSM-AAAA1111")), IssueError::NotEvidence));
    for days in [0, -1, 367] {
        assert!(matches!(refused(&Request { days, ..request(&pdf, "CSM-AAAA1111") }), IssueError::Duration));
    }
    let late = Request { now_ms: day_start("2027-02-01").unwrap(), ..request(&pdf, "CSM-AAAA1111") };
    assert!(matches!(refused(&late), IssueError::Past));
    assert_eq!(ledger.read().unwrap(), []);
}

#[test]
fn a_damaged_ledger_stops_issuing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("catatan.jsonl");
    std::fs::write(&path, "bukan json\n").unwrap();
    let pdf = evidence("CSM-AAAA1111").pdf;
    let key = SigningKey::generate().unwrap();
    let refused = issue(&key, &Ledger::at(&path), &request(&pdf, "CSM-AAAA1111"));
    assert!(matches!(refused, Err(IssueError::BrokenLedger(1))));
}

#[test]
fn only_real_days_are_accepted() {
    assert_eq!(day_start("2027-01-09"), Some(1_799_427_600_000));
    for text in ["2027-02-30", "2027-13-01", "9-1-2027", "", "2027-01"] {
        assert_eq!(day_start(text), None, "{text}");
    }
}
