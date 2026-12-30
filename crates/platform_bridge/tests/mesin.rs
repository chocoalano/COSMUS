//! Profil perangkat yang sebenarnya. Tes ini hanya membandingkan angka yang harus selalu benar.

use std::path::Path;

use cosmus_platform_bridge::device;
#[cfg(any(target_os = "macos", windows))]
use cosmus_platform_bridge::memory_of;

#[cfg(any(target_os = "macos", windows))]
#[test]
fn the_device_is_read_from_the_system() {
    let device = device(&std::env::temp_dir());
    let total = device.ram_total.expect("RAM total harus terbaca");
    assert!(total >= 4 << 30, "{total}");
    assert!(device.ram_available.is_some_and(|free| free > 0 && free <= total), "{device:?}");
    assert!(device.disk_free.is_some_and(|free| free > 0), "{device:?}");
    let is_apple = device.chip.as_deref().is_some_and(|chip| chip.starts_with("Apple"));
    assert!(
        is_apple || cfg!(windows) && device.chip.as_deref().is_some_and(|chip| chip.len() > 3),
        "{device:?}"
    );
    assert_eq!(device.is_memory_shared, cfg!(target_os = "macos"));
}

/// Berjalan tanpa izin Aksesibilitas atau Pemantauan Input. Proses tes ini tidak mengirim masukan apa pun.
#[cfg(target_os = "macos")]
#[test]
fn the_time_since_the_last_input_needs_no_permission() {
    let idle = cosmus_platform_bridge::user_idle().expect("macOS selalu bisa menjawab");
    assert!(idle < std::time::Duration::from_secs(365 * 24 * 3600), "{idle:?}");
}

#[test]
fn a_folder_that_does_not_exist_has_no_free_space() {
    assert_eq!(device(Path::new("/tidak/ada/di/sini")).disk_free, None);
}

/// Batas memori runtime bergantung pada angka ini, jadi ia harus mengikuti pemakaian yang sebenarnya.
#[cfg(any(target_os = "macos", windows))]
#[test]
fn the_memory_of_a_process_grows_with_what_it_writes() {
    let before = memory_of(std::process::id()).unwrap();
    let filled = std::hint::black_box(vec![7_u8; 64 << 20]);
    let after = memory_of(std::process::id()).unwrap();
    assert!(after >= before + (60 << 20), "{before} lalu {after}");
    drop(filled);
    assert_eq!(memory_of(u32::MAX), None);
}

/// Penjaga dan runtime model adalah proses anak, dan bebannya ditampilkan sebagai beban COSMUS.
#[cfg(target_os = "macos")]
#[test]
#[allow(clippy::disallowed_types, reason = "butuh proses anak yang sebenarnya")]
fn a_child_process_counts_as_our_own() {
    let alone = cosmus_platform_bridge::own_load().unwrap().processes;
    let mut child = std::process::Command::new("/bin/sleep").arg("5").spawn().unwrap();
    let with_child = cosmus_platform_bridge::own_load().unwrap().processes;
    child.kill().unwrap();
    child.wait().unwrap();
    assert!(with_child > alone, "{with_child} {alone}");
}
