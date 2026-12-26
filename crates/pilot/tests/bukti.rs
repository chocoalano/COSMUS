use cosmus_pilot::{
    Consent, Decision, Document, Facts, FieldError, LegalError, Part, Participant, Phone, chat_url, date,
    hex_digest, marks_of, moment, new_code,
};

/// 9 Januari 2027 pukul 09.05 WIB
const AT: i64 = 1_799_460_300_000;

fn document(text: &str) -> Document {
    Document::fill(text, "1.0", "9 Januari 2027", &Facts::new()).unwrap()
}

fn consent() -> Consent {
    Consent {
        id: "CSM-7K3M9QRT".into(),
        participant: Participant::new("und-7", "Sitti  Nurhaliza", "PT Contoh (Tbk)", "Manajer").unwrap(),
        decision: Decision::Accepted,
        decided_at_ms: AT,
        terms: document("# Syarat\n\n## Masa aktif\n\nBaris satu\nbaris dua.\n\n- Butir satu\n- Butir dua"),
        privacy: document("# Privasi\n\nIsi."),
        app_version: "0.1.0".into(),
    }
}

fn contains(pdf: &[u8], text: &str) -> bool {
    pdf.windows(text.len()).any(|part| part == text.as_bytes())
}

#[test]
fn times_are_written_in_western_indonesia_time() {
    assert_eq!(moment(AT), "9 Januari 2027 pukul 09.05 WIB");
    // 17.00 UTC sudah berganti hari di WIB, dan 2028 adalah tahun kabisat.
    assert_eq!(date(1_835_456_400_000), "1 Maret 2028");
    assert_eq!(date(1_835_456_399_999), "29 Februari 2028");
    assert_eq!(moment(0), "1 Januari 1970 pukul 07.00 WIB");
}

#[test]
fn a_participant_needs_a_printable_name_and_a_whole_organization() {
    let participant = Participant::new(" und-7 ", " Sitti   Nurhaliza ", "", "").unwrap();
    assert_eq!((participant.id.as_str(), participant.name.as_str()), ("UND-7", "Sitti Nurhaliza"));
    assert!(participant.organization.is_none());
    assert!(Participant::new("", "José", "", "").unwrap().id.starts_with("PST-"));
    let long = "a".repeat(81);
    for (invitation, name, organization, capacity, error) in [
        ("", "S", "", "", FieldError::Name),
        ("", "李小龙", "", "", FieldError::Name),
        ("", long.as_str(), "", "", FieldError::Name),
        ("", "Sitti", "PT Contoh", "", FieldError::Organization),
        ("", "Sitti", "", "Manajer", FieldError::Organization),
        ("a/b", "Sitti", "", "", FieldError::Invitation),
        (long.as_str(), "Sitti", "", "", FieldError::Invitation),
    ] {
        assert_eq!(
            Participant::new(invitation, name, organization, capacity),
            Err(error),
            "{name:.10} {invitation:.10}"
        );
    }
}

#[test]
fn a_document_with_an_empty_blank_is_never_shown() {
    let template =
        "# Syarat\n\nOleh {{NAMA}}, {{ALAMAT}}, {{NAMA}}. Versi {{VERSI}} berlaku {{TANGGAL_BERLAKU}}.";
    let mut facts = Facts::from([("NAMA".into(), "PT Contoh".into()), ("ALAMAT".into(), "  ".into())]);
    let refused = Document::fill(template, "1.0", "9 Januari 2027", &facts);
    assert_eq!(refused, Err(LegalError::Unfilled(vec!["ALAMAT".into()])));
    facts.insert("ALAMAT".into(), "Jakarta".into());
    let filled = Document::fill(template, "1.0", "9 Januari 2027", &facts).unwrap();
    assert!(filled.text.ends_with("Oleh PT Contoh, Jakarta, PT Contoh. Versi 1.0 berlaku 9 Januari 2027."));
    facts.insert("ALAMAT".into(), "東京".into());
    assert_eq!(Document::fill(template, "1.0", "x", &facts), Err(LegalError::Unprintable));
}

#[test]
fn wrapped_lines_become_one_paragraph() {
    let consent = consent();
    let expected = vec![
        Part::Title("Syarat"),
        Part::Heading("Masa aktif"),
        Part::Paragraph("Baris satu baris dua.".into()),
        Part::Item("Butir satu".into()),
        Part::Item("Butir dua".into()),
    ];
    assert_eq!(consent.terms.parts(), expected);
}

#[test]
fn the_same_record_always_gives_the_same_pdf() {
    let (first, second) = (consent().into_evidence(), consent().into_evidence());
    assert_eq!(first, second);
    assert_eq!(first.pdf_sha256, hex_digest(&first.pdf));
    let changed = Consent { decided_at_ms: AT + 1, ..consent() }.into_evidence();
    assert_ne!(changed.pdf_sha256, first.pdf_sha256);
    let newer = Consent { terms: document("# Syarat\n\nBaru."), ..consent() };
    assert_ne!(newer.digest(), consent().digest(), "naskahnya ikut terikat");
}

#[test]
fn the_pdf_carries_what_the_owner_has_to_match() {
    let consent = consent();
    let (digest, terms) = (consent.digest(), consent.terms.digest());
    let evidence = consent.into_evidence();
    for text in [
        "CSM-7K3M9QRT",
        "UND-7",
        "Sitti Nurhaliza",
        r"PT Contoh \(Tbk\)",
        "Manajer",
        "9 Januari 2027 pukul 09.05 WIB",
        "Baris satu baris dua.",
        &digest,
        &terms,
    ] {
        assert!(contains(&evidence.pdf, text), "{text}");
    }
    let marks = marks_of(&evidence.pdf).unwrap();
    assert_eq!((marks.evidence_id.as_str(), marks.participant_id.as_str()), ("CSM-7K3M9QRT", "UND-7"));
    assert_eq!(marks.record_sha256, digest);
    assert_eq!(marks_of(b"%PDF-1.4 bukan bukti"), None);
    assert_eq!(marks_of(b"CosmusBukti (X)"), None);
}

#[test]
fn a_long_document_continues_on_more_pages() {
    let text = format!("# Syarat\n\n{}", "Kalimat yang cukup panjang untuk mengisi baris. ".repeat(400));
    let evidence = Consent { terms: document(&text), ..consent() }.into_evidence();
    assert!(contains(&evidence.pdf, "halaman 1 dari 6") || contains(&evidence.pdf, "/Count"));
    let pages = evidence.pdf.windows(11).filter(|part| part == b"/Type /Page").count() - 1;
    assert!(pages >= 4, "{pages} halaman");
}

#[test]
fn only_an_international_number_becomes_a_chat() {
    let phone = Phone::parse("+62 812-0000-0001").unwrap();
    assert_eq!(phone.to_string(), "+6281200000001");
    for text in ["", "081200000001", "+62", "62812abc00000", "+628120000000011111"] {
        assert_eq!(Phone::parse(text), None, "{text}");
    }
    let url = chat_url(&phone, "CSM-7K3M9QRT");
    assert!(url.starts_with("https://wa.me/6281200000001?text=Halo%2C%20saya"));
    assert!(url.contains("CSM-7K3M9QRT"));
    assert!(!url.contains(' ') && !url.contains("Sitti"));
}

#[test]
fn codes_are_unique_and_easy_to_dictate() {
    let codes: std::collections::HashSet<_> = (0..200).map(|_| new_code("CSM").unwrap()).collect();
    assert_eq!(codes.len(), 200);
    assert!(codes.iter().all(|code| code.len() == 12 && !code[4..].contains(['I', 'L', 'O', 'U'])));
}
