//! Pengenal tulisan macOS terhadap gambar bawaan yang jelas. Tidak menangkap layar, jadi tidak perlu izin apa pun.
#![cfg(target_os = "macos")]

use std::time::{Duration, Instant};

use cosmus_platform_bridge::{Desktop, NativeDesktop};

/// Pembacaan pertama dari binari yang baru memuat pengenalnya lebih dulu, dan itu bisa memakan waktu beberapa menit.
#[test]
fn the_system_reads_a_clear_sample() {
    let started = Instant::now();
    let mut last = NativeDesktop::default().check_reader();
    while last.is_err() && started.elapsed() < Duration::from_secs(120) {
        std::thread::sleep(Duration::from_secs(5));
        last = NativeDesktop::default().check_reader();
    }
    println!("pengenal tulisan: {last:?} sesudah {} ms", started.elapsed().as_millis());
    // Pengenal yang teliti bisa gagal disiapkan di disk yang penuh. Membaca harus tetap bisa.
    assert!(last.is_ok(), "{last:?}");
    let started = Instant::now();
    NativeDesktop::default().check_reader().unwrap();
    println!("pembacaan berikutnya: {} ms", started.elapsed().as_millis());
}
