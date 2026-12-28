//! Suara milik macOS yang sebenarnya, tanpa mikrofon dan tanpa bunyi. Kalimatnya dibuat pembacanya ke berkas, lalu
//! dikenali lewat jalur yang sama dengan mikrofon.
//!
//! Paket bahasanya hanya diunduh bila `COSMUS_UJI_UNDUH=1`, yaitu di mesin CI. Tanpa paket itu pengenalnya dilewati.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use std::{sync::mpsc, time::Duration};

    use cosmus_voice::{
        Heard, Hearing, system,
        testing::{Language, hear_file, install_language, language, recognises_installed, render},
    };

    const SAID: &str = "Tolong ringkas laporan penjualan minggu ini.";
    const WAIT: Duration = Duration::from_secs(60);

    let voice = system();
    // Program tes ini tidak menjelaskan izin mikrofon, jadi tidak pernah boleh memintanya.
    assert_eq!((voice.hearing(), voice.prepare()), (Hearing::Unsupported, Hearing::Unsupported));
    assert!(!voice.listen(Box::new(|_| panic!("mikrofonnya terbuka"))));
    voice.stop();
    println!("mikrofon tanpa penjelasan izin ... ok");

    // macOS menyebut paketnya belum ada sampai aplikasinya sendiri memesannya.
    match recognises_installed() {
        Some(is_ready) => assert!(is_ready, "bahasa yang sudah terpasang dianggap belum ada"),
        None => println!("DILEWATI: belum ada paket bahasa di Mac ini"),
    }

    if !voice.can_read() {
        println!("DILEWATI: Mac ini tidak punya suara bahasa Indonesia");
        return;
    }
    let folder = std::env::temp_dir().join(format!("cosmus-suara-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("kalimat.caf");
    assert!(render(SAID, &file) > 10_000, "pembacanya tidak menghasilkan suara");
    println!("suara bahasa Indonesia ... ok");

    let is_allowed = std::env::var("COSMUS_UJI_UNDUH").as_deref() == Ok("1");
    if language() == Language::Missing && is_allowed {
        assert!(install_language(), "paket bahasanya gagal diunduh");
    }
    if language() == Language::Installed {
        let (told, heard) = mpsc::channel();
        assert!(hear_file(&file, Box::new(move |news| told.send(news).unwrap())));
        assert!(!hear_file(&file, Box::new(|_| panic!("yang kedua ikut didengarkan"))));
        let mut last = String::new();
        loop {
            match heard.recv_timeout(WAIT).expect("pengenalnya tidak selesai") {
                Heard::Text(text) => last = text,
                Heard::Failed => panic!("pengenalnya gagal"),
                Heard::Ended => break,
            }
        }
        let found = last.to_lowercase();
        assert!(["ringkas", "laporan", "penjualan"].iter().all(|word| found.contains(word)), "{last}");
        println!("mengenali kalimat dari berkas ... ok");
    } else {
        println!("DILEWATI: paket bahasa Indonesia belum terpasang ({:?})", language());
    }
    std::fs::remove_dir_all(&folder).unwrap();
}
