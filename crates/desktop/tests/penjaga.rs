//! Binary aplikasinya sendiri juga menjadi penjaga runtime. AC-39.

use std::{
    process::Stdio,
    thread::sleep,
    time::{Duration, Instant},
};

/// Tanpa pintu ini, uji load akan membuka jendela COSMUS kedua dan bukan runtime.
#[test]
#[expect(clippy::disallowed_types, reason = "menjalankan binary aplikasi sebagai penjaga")]
fn the_app_binary_becomes_the_guard_before_anything_else() {
    let mut guard = std::process::Command::new(env!("CARGO_BIN_EXE_cosmus"))
        .arg(cosmus_local_runtime::guard::ARGUMENT)
        .env_clear()
        // Bila pintunya hilang, konfigurasi ini membuat aplikasi berhenti sebelum menyentuh data atau vault.
        .env("COSMUS_MAX_CONTEXT_TOKENS", "0")
        .stdin(Stdio::null())
        .spawn()
        .unwrap();
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(5) {
        if let Some(status) = guard.try_wait().unwrap() {
            assert_eq!(status.code(), Some(71), "kode milik penjaga yang permintaannya tidak lengkap");
            return;
        }
        sleep(Duration::from_millis(20));
    }
    guard.kill().unwrap();
    guard.wait().unwrap();
    panic!("aplikasinya terbuka, bukan penjaganya");
}
