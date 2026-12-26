//! Perlindungan proses COSMUS sendiri. `docs/02-architecture.md` bagian "Batas proses".

#[cfg(unix)]
#[test]
fn an_ordinary_user_is_not_elevated() {
    let is_root = std::env::var("USER").is_ok_and(|user| user == "root");
    assert_eq!(cosmus_platform_bridge::is_elevated(), is_root);
}

/// Dibandingkan dengan tingkat integritas yang disebut Windows sendiri, karena mesin CI berjalan sebagai administrator.
#[cfg(windows)]
#[test]
#[allow(clippy::disallowed_types, reason = "jawaban pembandingnya hanya ada di program Windows")]
fn elevation_matches_what_windows_says() {
    let groups = std::process::Command::new("whoami").arg("/groups").output().unwrap();
    assert!(groups.status.success());
    let is_high = String::from_utf8_lossy(&groups.stdout).contains("S-1-16-12288");
    assert_eq!(cosmus_platform_bridge::is_elevated(), is_high);
}

/// Isi memori memuat kunci database dan token, jadi tidak boleh tertulis saat proses jatuh.
#[cfg(unix)]
#[test]
fn a_crash_leaves_no_memory_on_disk() {
    use rustix::process::{Resource, getrlimit};
    cosmus_platform_bridge::forbid_core_dumps().unwrap();
    let limit = getrlimit(Resource::Core);
    assert_eq!((limit.current, limit.maximum), (Some(0), Some(0)), "batasnya juga tidak bisa dinaikkan lagi");
}
