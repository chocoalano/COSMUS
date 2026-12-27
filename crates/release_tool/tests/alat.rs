//! Alat perakitnya dari baris perintah, dengan kunci sekali pakai di berkas. Keychain tidak disentuh.
#![cfg(unix)]
#![expect(clippy::disallowed_types, reason = "yang diuji adalah programnya")]

use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

use cosmus_updater::{Installed, PublicKey, stage};

fn run(folder: &Path, key: &str, public: Option<&str>, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_cosmus-paket"));
    command.current_dir(folder).env("COSMUS_UPDATE_KEY_FILE", folder.join(key)).args(args);
    match public {
        Some(public) => command.env("COSMUS_UPDATE_PUBLIC_KEY", public),
        None => command.env_remove("COSMUS_UPDATE_PUBLIC_KEY"),
    };
    command.output().unwrap()
}

fn said(output: &Output) -> String {
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn a_package_made_by_the_tool_is_accepted_by_the_app_with_its_public_key() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path();
    fs::create_dir_all(folder.join("COSMUS.app/Contents")).unwrap();
    fs::write(folder.join("COSMUS.app/Contents/isi"), "baru").unwrap();
    let make = |out| {
        ["buat", "--bundel", "COSMUS.app", "--id", "id.cosmus.uji", "--versi", "0.2.0+5", "--sistem", "14.0"]
            .into_iter()
            .chain(["--keluar", out])
            .collect::<Vec<_>>()
    };
    assert!(!run(folder, "kunci", None, &make("a")).status.success(), "belum ada kuncinya");

    let public = said(&run(folder, "kunci", None, &["kunci-baru"]));
    assert_eq!(said(&run(folder, "kunci", None, &["kunci-publik"])), public);
    assert!(!run(folder, "kunci", None, &["kunci-baru"]).status.success(), "kunci lama tidak diganti");
    let public = public.trim().strip_prefix("COSMUS_UPDATE_PUBLIC_KEY=").unwrap();

    assert_eq!(said(&run(folder, "kunci", Some(public), &make("a"))), "id.cosmus.uji 0.2.0+5\n");
    assert!(!folder.join("a.periksa").exists());
    let installed = Installed {
        id: "id.cosmus.uji",
        version: "0.1.0".parse().unwrap(),
        target: &format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        system: "14.0".parse().unwrap(),
        schemas: cosmus_storage_sqlite::schemas(),
    };
    let key = PublicKey::parse(public).unwrap();
    let staged = stage(&folder.join("a"), &key, &installed, &folder.join("pembaruan")).unwrap();
    assert_eq!(fs::read_to_string(staged.bundle().join("Contents/isi")).unwrap(), "baru");

    assert!(!run(folder, "kunci", Some(public), &make("a")).status.success(), "berkas lama tidak ditimpa");
    said(&run(folder, "kunci-lain", None, &["kunci-baru"]));
    assert!(
        !run(folder, "kunci-lain", Some(public), &make("b")).status.success(),
        "kuncinya bukan pasangannya"
    );
    assert!(!folder.join("b").exists());
}
