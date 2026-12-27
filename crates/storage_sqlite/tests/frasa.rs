//! Frasa singkat milik ruang kerja. AC-58.

mod common;

use common::Studio;
use cosmus_domain::phrase::PHRASES;
use cosmus_storage_sqlite::StoreError;

const MEANING: &str = "Raka rangkum semua grup WhatsApp hari ini.\nSebut keputusannya.";

#[test]
fn a_phrase_is_found_only_by_the_whole_text() {
    let studio = Studio::new();
    studio.ws.save_phrase(&studio.at(1), " Laporan  mingguan ", MEANING).unwrap();
    let found = |text: &str| studio.ws.phrase_for(text).unwrap().map(|phrase| phrase.meaning);
    for text in ["laporan mingguan", "LAPORAN   MINGGUAN.", "\nLaporan mingguan!\n"] {
        assert_eq!(found(text).as_deref(), Some(MEANING), "{text:?}");
    }
    for text in ["", "laporan", "laporan mingguan toko", "buat laporan mingguan", "laporan%", "%"] {
        assert_eq!(found(text), None, "{text:?}");
    }

    // Frasa yang sama ditulis lagi mengganti artinya, bukan menambah yang kedua.
    studio.ws.save_phrase(&studio.at(2), "laporan mingguan", "Ringkas penjualan.").unwrap();
    assert_eq!(found("Laporan mingguan").as_deref(), Some("Ringkas penjualan."));
    let [phrase] = &studio.ws.phrases().unwrap()[..] else { panic!("satu frasa") };
    studio.ws.remove_phrase(&studio.at(3), &phrase.id).unwrap();
    assert_eq!(found("laporan mingguan"), None);
    assert!(matches!(studio.ws.remove_phrase(&studio.at(4), &phrase.id), Err(StoreError::Missing)));

    // Tercatat tanpa tulisannya.
    let audit = format!("{:?}", studio.ws.audit_events(50).unwrap());
    assert!(audit.contains("phrase.save") && audit.contains("phrase.remove"), "{audit}");
    assert!(!audit.to_lowercase().contains("mingguan") && !audit.contains("Ringkas penjualan"), "{audit}");
}

/// T169: ditolak dengan alasan yang bisa dijelaskan, sebelum sampai ke database.
#[test]
fn a_phrase_never_holds_a_command_and_has_a_limit() {
    let studio = Studio::new();
    for (words, meaning) in
        [("/run", MEANING), ("laporan", "/run laporan"), ("laporan", " \n/accept 1a2b3c4d")]
    {
        let saved = studio.ws.save_phrase(&studio.at(1), words, meaning);
        assert!(matches!(saved, Err(StoreError::InvalidText)), "{words} {meaning}");
    }
    for number in 0..PHRASES {
        studio.ws.save_phrase(&studio.at(2), &format!("frasa {number}"), MEANING).unwrap();
    }
    let more = studio.ws.save_phrase(&studio.at(3), "satu lagi", MEANING);
    assert!(matches!(more, Err(StoreError::InvalidState)));
    studio.ws.save_phrase(&studio.at(3), "Frasa 7", "Arti baru.").unwrap();
    assert_eq!(studio.ws.phrases().unwrap().len(), PHRASES);
}
