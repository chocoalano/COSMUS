//! Mengompilasi jembatan Swift. `DictationTranscriber` tidak tersedia untuk Objective-C atau C.

#![expect(clippy::disallowed_types, reason = "hanya memanggil compiler Swift milik Xcode saat membangun")]

use std::{env, path::PathBuf, process::Command};

/// Sama dengan `LSMinimumSystemVersion` di `rilis.plist`. Yang lebih baru diperiksa saat berjalan.
const OLDEST: &str = "14.0";

fn main() {
    println!("cargo::rerun-if-changed=swift");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        _ => "x86_64",
    };
    let sdk = xcrun(&["--show-sdk-path"]);
    let mut sources = vec!["swift/suara.swift"];
    if env::var_os("CARGO_FEATURE_TEST_SUPPORT").is_some() {
        sources.push("swift/tes.swift");
    }
    let done = clean("xcrun")
        .args(["--sdk", "macosx", "swiftc", "-parse-as-library", "-emit-library", "-static", "-O"])
        .args(["-whole-module-optimization", "-gnone", "-swift-version", "6"])
        .args(["-module-name", "CosmusVoice", "-target", &format!("{arch}-apple-macosx{OLDEST}")])
        // Cache bawaannya di folder rumah, dan alamatnya bisa ikut tertanam.
        .arg("-module-cache-path")
        .arg(out.join("modul"))
        .args(&sources)
        .arg("-o")
        .arg(out.join("libcosmus_voice_swift.a"))
        .status()
        .expect("xcrun tidak bisa dijalankan. Pasang Xcode atau Command Line Tools");
    assert!(done.success(), "jembatan suara gagal dikompilasi. SDK macOS 26 atau lebih baru diperlukan");
    println!("cargo::rustc-link-search=native={}", out.display());
    println!("cargo::rustc-link-lib=static=cosmus_voice_swift");
    // Pustaka Swift-nya milik macOS. Di sini hanya daftar isinya, untuk linker.
    println!("cargo::rustc-link-search=native={sdk}/usr/lib/swift");
}

/// Tanpa variabel yang mengarahkan compiler ke SDK lain.
fn clean(program: &str) -> Command {
    let mut command = Command::new(program);
    for name in ["SDKROOT", "CPATH", "LIBRARY_PATH", "MACOSX_DEPLOYMENT_TARGET", "CCC_OVERRIDE_OPTIONS"] {
        command.env_remove(name);
    }
    command
}

fn xcrun(args: &[&str]) -> String {
    let found = clean("xcrun").args(["--sdk", "macosx"]).args(args).output().expect("xcrun");
    assert!(found.status.success(), "SDK macOS tidak ditemukan");
    String::from_utf8(found.stdout).expect("alamat SDK").trim().to_owned()
}
