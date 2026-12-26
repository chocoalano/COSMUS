use std::time::Duration;

use cosmus_presence::{Act, PresenceError, Proof, Purpose, Reason};

#[test]
fn the_reason_shown_by_the_os_must_say_something() {
    assert!(Reason::new("menyetujui pengiriman laporan ke Klien A").is_ok());
    for empty in ["", "   ", "\n\t"] {
        assert_eq!(Reason::new(empty).unwrap_err(), PresenceError::EmptyReason);
    }
}

/// Teks dari dokumen atau model tidak boleh menyamar sebagai kalimat dialog yang lain.
#[test]
fn a_reason_with_control_or_direction_characters_is_refused() {
    for tricky in
        ["baris satu\nbaris dua", "balik \u{202E}arah", "nol\u{200B}lebar", "isolasi \u{2066}x\u{2069}"]
    {
        assert_eq!(Reason::new(tricky).unwrap_err(), PresenceError::UnsafeReason, "{tricky:?}");
    }
}

#[test]
fn a_reason_too_long_for_the_dialog_is_refused_instead_of_cut() {
    assert!(Reason::new(&"x".repeat(400)).is_ok());
    assert_eq!(Reason::new(&"x".repeat(401)).unwrap_err(), PresenceError::UnsafeReason);
}

/// Tanpa interaksi tidak ada bukti. Memakai LocalAuthentication sungguhan tanpa memunculkan dialog.
#[cfg(target_os = "macos")]
#[test]
fn macos_gives_no_proof_without_a_person() {
    let reason = Reason::new("menjalankan tes").unwrap();
    let result = cosmus_presence::confirm_without_interaction(Purpose::UnlockApp.into(), &reason);
    assert!(matches!(result, Err(PresenceError::NotConfirmed | PresenceError::Unavailable)), "{result:?}");
}

#[cfg(not(target_os = "macos"))]
#[test]
fn an_os_without_an_adapter_says_so() {
    let reason = Reason::new("menjalankan tes").unwrap();
    assert!(!cosmus_presence::is_available());
    assert_eq!(
        cosmus_presence::confirm(Purpose::UnlockApp.into(), &reason).unwrap_err(),
        PresenceError::Unavailable
    );
}

/// AC-34: bukti untuk satu tujuan tidak bisa dipindahkan ke tujuan lain dan tidak berlaku lama.
#[test]
fn a_proof_counts_for_its_own_purpose_and_only_for_five_minutes() {
    let proof = |age_s| Proof::for_test(Purpose::UnlockApp, Duration::from_secs(age_s));
    assert!(proof(0).is_for(Purpose::UnlockApp));
    assert!(proof(299).is_for(Purpose::UnlockApp));
    assert!(!proof(301).is_for(Purpose::UnlockApp));
    assert!(!proof(0).is_for(Purpose::SetLockPin));
}

/// AC-34: bukti untuk satu run, satu langkah kirim, atau satu aplikasi tidak berlaku untuk yang lain.
#[test]
fn a_proof_for_automation_counts_only_for_the_thing_it_named() {
    let proof = |act: Act| Proof::for_test(act, Duration::ZERO);
    let run = proof(Act::on(Purpose::AutomationRun, "run-1"));
    assert!(run.is_for(Act::on(Purpose::AutomationRun, "run-1")));
    assert!(!run.is_for(Act::on(Purpose::AutomationRun, "run-2")));
    assert!(!run.is_for(Act::on(Purpose::ExternalSend, "run-1")));
    assert!(!run.is_for(Purpose::AutomationRun), "tujuan tanpa objek");
}

#[test]
fn a_purpose_that_needs_an_object_is_never_proven_without_one() {
    for purpose in Purpose::ALL {
        let bare = Proof::for_test(*purpose, Duration::ZERO);
        assert_eq!(bare.is_for(*purpose), !purpose.has_subject(), "{purpose:?}");
        let named = Proof::for_test(Act::on(*purpose, "x"), Duration::ZERO);
        assert_eq!(named.is_for(Act::on(*purpose, "x")), purpose.has_subject(), "{purpose:?}");
    }
}
