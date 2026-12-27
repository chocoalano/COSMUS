//! Dipakai juga oleh tes pembaruan di app_core dan desktop.
#![allow(dead_code, reason = "tiap berkas tes memakai sebagian")]

use std::{fs, path::Path};

use cosmus_platform_bridge::Bundle;

/// Paket `.app` kecil yang ditandatangani ad-hoc.
pub fn build(folder: &Path, name: &str, id: &str, version: &str) -> Bundle {
    let path = folder.join(name);
    fs::create_dir_all(path.join("Contents/MacOS")).unwrap();
    fs::create_dir_all(path.join("Contents/Resources")).unwrap();
    fs::copy("/usr/bin/true", path.join("Contents/MacOS/cosmus")).unwrap();
    fs::write(path.join("Contents/Resources/isi.txt"), version).unwrap();
    let facts = [
        ("CFBundleIdentifier", id),
        ("CFBundleExecutable", "cosmus"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", "20270101.900"),
    ];
    let facts: String =
        facts.iter().map(|(key, value)| format!("<key>{key}</key><string>{value}</string>")).collect();
    let plist = format!("<?xml version=\"1.0\"?><plist version=\"1.0\"><dict>{facts}</dict></plist>");
    fs::write(path.join("Contents/Info.plist"), plist).unwrap();
    sign(&path);
    Bundle::at(&path).unwrap()
}

#[expect(clippy::disallowed_types, reason = "codesign hanya ada sebagai program")]
pub fn sign(path: &Path) {
    let done = std::process::Command::new("/usr/bin/codesign")
        .args(["--force", "--sign", "-"])
        .arg(path)
        .output()
        .unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
}
