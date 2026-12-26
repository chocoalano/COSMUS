//! Program `cosmus-lisensi` yang sebenarnya, dengan berkas kunci sementara. Keychain tidak disentuh.
#![allow(clippy::disallowed_types, reason = "menjalankan program penerbit yang sebenarnya")]

use std::{
    path::Path,
    process::{Command, Output},
};

use cosmus_pilot::{Consent, Decision, Document, Facts, Participant, day_start};

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cosmus-lisensi"))
        .args(args)
        .current_dir(dir)
        .env("COSMUS_ISSUER_KEY_FILE", dir.join("kunci"))
        .env("COSMUS_ISSUER_LEDGER", dir.join("catatan.jsonl"))
        .env("PILOT_LICENSE_REFERENCE", "pemilik@contoh.id")
        .output()
        .unwrap()
}

fn proof() -> Vec<u8> {
    let document = |text| Document::fill(text, "1.0", "9 Januari 2027", &Facts::new()).unwrap();
    let consent = Consent {
        id: "CSM-AAAA1111".into(),
        participant: Participant::new("UND-7", "Sitti", "", "").unwrap(),
        decision: Decision::Accepted,
        decided_at_ms: day_start("2027-01-08").unwrap(),
        terms: document("# Syarat\n\nIsi."),
        privacy: document("# Privasi\n\nIsi."),
        app_version: "0.1.0".into(),
    };
    consent.into_evidence().pdf
}

#[test]
fn secrets_are_written_for_their_owner_only_and_never_over_another_file() {
    let dir = tempfile::tempdir().unwrap();
    let dir = dir.path();
    std::fs::write(dir.join("bukti.pdf"), proof()).unwrap();
    assert!(run(dir, &["kunci-baru"]).status.success());
    let issue = ["terbitkan", "--bukti", "bukti.pdf", "--id", "CSM-AAAA1111", "--mulai", "2100-01-09"];
    let issue = |file| run(dir, &[&issue[..], &["--hari", "14", "--keluar", file]].concat());

    // Berkas yang sudah ada menghentikan penerbitan sebelum apa pun tercatat.
    let refused = issue("bukti.pdf");
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("bukti.pdf sudah ada"));
    assert!(!dir.join("catatan.jsonl").exists());

    let issued = issue("lisensi.txt");
    assert!(issued.status.success(), "{}", String::from_utf8_lossy(&issued.stderr));
    let code = std::fs::read_to_string(dir.join("lisensi.txt")).unwrap();
    assert!(code.starts_with("COSMUS1"));
    for output in [&issued.stdout, &issued.stderr] {
        assert!(!String::from_utf8_lossy(output).contains(code.trim()), "kodenya ikut tercetak");
    }
    let record = std::fs::read_to_string(dir.join("catatan.jsonl")).unwrap();
    assert!(record.contains("UND-7") && !record.contains(code.trim()));
    #[cfg(unix)]
    for file in ["kunci", "lisensi.txt", "catatan.jsonl"] {
        let mode = std::os::unix::fs::PermissionsExt::mode(&dir.join(file).metadata().unwrap().permissions());
        assert_eq!(mode & 0o777, 0o600, "{file}");
    }

    let shown = run(dir, &["periksa", "lisensi.txt"]);
    let shown = String::from_utf8_lossy(&shown.stdout).into_owned();
    assert!(shown.contains("UND-7") && !shown.contains(code.trim()));
}
