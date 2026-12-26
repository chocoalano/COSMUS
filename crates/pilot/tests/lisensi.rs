use cosmus_pilot::{Claims, License, LicenseError, PublicKey, SCOPE, SigningKey, digest_reference};

const START: i64 = 1_799_427_600_000;
const DAY: i64 = 86_400_000;

fn claims() -> Claims {
    Claims {
        id: "LIC-1".into(),
        participant_id: "UND-7".into(),
        evidence_id: "CSM-AAAA".into(),
        evidence_sha256: "ab".repeat(32),
        scope: SCOPE.into(),
        starts_at_ms: START,
        expires_at_ms: START + 14 * DAY,
        issued_at_ms: START - DAY,
        installation_id: None,
        reference: None,
    }
}

fn key(seed: u8) -> SigningKey {
    SigningKey::from_seed(&[seed; 32])
}

#[test]
fn a_license_is_read_even_when_a_chat_app_wrapped_it() {
    let code = key(1).issue(&claims());
    let wrapped: String =
        code.as_bytes().chunks(40).map(|part| format!("{}\n ", str::from_utf8(part).unwrap())).collect();
    let license = License::read(&wrapped, &key(1).public()).unwrap();
    assert_eq!(license.claims(), &claims());
    assert_eq!(license.code(), code, "yang disimpan adalah bentuk aslinya");
}

#[test]
fn a_changed_or_foreign_license_is_refused() {
    let code = key(1).issue(&claims());
    assert_eq!(License::read(&code, &key(2).public()), Err(LicenseError::Forged));

    // Masa aktif diperpanjang tanpa kunci penerbit.
    let longer = Claims { expires_at_ms: START + 900 * DAY, ..claims() };
    let forged = key(9).issue(&longer);
    let (payload, _) = forged.rsplit_once('.').unwrap();
    let (_, signature) = code.rsplit_once('.').unwrap();
    assert_eq!(License::read(&format!("{payload}.{signature}"), &key(1).public()), Err(LicenseError::Forged));

    for text in ["", "COSMUS1", "COSMUS1..", "COSMUS2.e30.AA", &code[..code.len() - 9], &"A".repeat(5_000)] {
        let refused = License::read(text, &key(1).public());
        assert!(
            matches!(refused, Err(LicenseError::Malformed | LicenseError::Forged)),
            "{text:.20}: {refused:?}"
        );
    }
}

#[test]
fn a_license_that_ends_before_it_starts_is_malformed() {
    let code = key(1).issue(&Claims { expires_at_ms: START, ..claims() });
    assert_eq!(License::read(&code, &key(1).public()), Err(LicenseError::Malformed));
}

#[test]
fn a_license_belongs_to_one_participant_evidence_and_installation() {
    let read = |claims: &Claims| License::read(&key(1).issue(claims), &key(1).public()).unwrap();
    let digest = "ab".repeat(32);
    let free = read(&claims());
    assert_eq!(free.is_for("UND-7", "CSM-AAAA", &digest, "mac-1"), Ok(()));
    assert_eq!(free.is_for("UND-8", "CSM-AAAA", &digest, "mac-1"), Err(LicenseError::OtherParticipant));
    assert_eq!(free.is_for("UND-7", "CSM-BBBB", &digest, "mac-1"), Err(LicenseError::OtherEvidence));
    assert_eq!(free.is_for("UND-7", "CSM-AAAA", &"cd".repeat(32), "mac-1"), Err(LicenseError::OtherEvidence));

    let bound = read(&Claims { installation_id: Some("mac-1".into()), ..claims() });
    assert_eq!(bound.is_for("UND-7", "CSM-AAAA", &digest, "mac-1"), Ok(()));
    assert_eq!(bound.is_for("UND-7", "CSM-AAAA", &digest, "mac-2"), Err(LicenseError::OtherInstallation));

    let elsewhere = read(&Claims { scope: "produksi".into(), ..claims() });
    assert_eq!(elsewhere.is_for("UND-7", "CSM-AAAA", &digest, "mac-1"), Err(LicenseError::OtherScope));
}

#[test]
fn a_license_ends_exactly_on_time() {
    let license = License::read(&key(1).issue(&claims()), &key(1).public()).unwrap();
    let end = START + 14 * DAY;
    assert_eq!(license.check(START - DAY), Err(LicenseError::NotStarted));
    assert_eq!(license.check(START), Ok(()));
    assert_eq!(license.check(end - 1), Ok(()));
    assert_eq!(license.check(end), Err(LicenseError::Expired));
}

#[test]
fn the_code_and_reference_stay_out_of_what_is_printed() {
    let reference = "pemilik@contoh.id";
    let digest = digest_reference(reference);
    assert_eq!(digest, digest_reference(" Pemilik@Contoh.id "));
    let code = key(1).issue(&Claims { reference: Some(digest), ..claims() });
    let license = License::read(&code, &key(1).public()).unwrap();
    assert!(!format!("{license:?}").contains(&code[10..40]));
    assert!(!code.contains(reference));
}

#[test]
fn a_public_key_survives_the_build_configuration() {
    let public = key(1).public();
    assert_eq!(PublicKey::parse(&format!(" {public}\n")), Some(public));
    for text in ["", "abc", "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"] {
        assert_eq!(PublicKey::parse(text), None, "{text}");
    }
}
