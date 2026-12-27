//! Paket `.app` yang dirakit dan ditandatangani ad-hoc di sini. Tidak memakai sertifikat siapa pun.
#![cfg(target_os = "macos")]
#![expect(clippy::disallowed_types, reason = "codesign hanya ada sebagai program")]

mod bundel;

use std::{fs, path::PathBuf, process::Command};

use bundel::build;
use cosmus_platform_bridge::{Bundle, os_version};

const ID: &str = "id.cosmus.uji";

#[test]
fn a_bundle_tells_who_it_is_even_after_its_place_is_reused() {
    let dir = tempfile::tempdir().unwrap();
    let old = build(dir.path(), "COSMUS.app", ID, "0.1.0");
    let place: PathBuf = dir.path().join("COSMUS.app");
    assert_eq!(
        old,
        Bundle { path: place, id: ID.into(), version: "0.1.0".into(), build: "20270101.900".into() }
    );
    fs::remove_dir_all(&old.path).unwrap();
    assert_eq!(build(dir.path(), "COSMUS.app", ID, "0.2.0").version, "0.2.0");
    assert_eq!(Bundle::at(dir.path()), None);
    assert_eq!(Bundle::own(), None, "tes ini berjalan di luar paket");
    assert!(os_version().split('.').all(|part| part.parse::<u32>().is_ok()));
}

/// Tanda tangan ad-hoc tidak menyebut pembuatnya, tetapi tetap menunjukkan bahwa isinya utuh.
#[test]
fn a_changed_unsigned_or_foreign_bundle_does_not_replace_ours() {
    let dir = tempfile::tempdir().unwrap();
    let current = build(dir.path(), "COSMUS.app", ID, "0.1.0");
    // Tanpa akhiran `.app`, seperti di folder pembaruan.
    let new = build(dir.path(), "bundel", ID, "0.2.0");
    assert!(new.is_from_same_maker(&current));
    assert!(!build(dir.path(), "lain", "id.cosmus.lain", "0.2.0").is_from_same_maker(&current));
    let resource = new.path.join("Contents/Resources/isi.txt");
    fs::write(&resource, "diubah").unwrap();
    assert!(!new.is_from_same_maker(&current), "berkas di dalamnya diubah");
    fs::write(&resource, "0.2.0").unwrap();
    assert!(new.is_from_same_maker(&current));
    fs::write(new.path.join("Contents/Resources/tambahan"), "x").unwrap();
    assert!(!new.is_from_same_maker(&current), "ada berkas yang tidak ditandatangani");
    fs::remove_file(new.path.join("Contents/Resources/tambahan")).unwrap();
    fs::remove_dir_all(new.path.join("Contents/_CodeSignature")).unwrap();
    assert!(!new.is_from_same_maker(&current), "tanpa tanda tangan");
}

/// Yang terpasang ditandatangani sebuah tim, jadi penggantinya harus dari tim yang sama. Memakai aplikasi pihak ketiga
/// yang kebetulan terpasang, dan tanpa satu pun tidak ada yang diperiksa di sini.
#[test]
fn an_unnamed_maker_never_replaces_a_named_one() {
    let dir = tempfile::tempdir().unwrap();
    let apps = fs::read_dir("/Applications").into_iter().flatten().flatten();
    let known = apps.filter_map(|entry| Bundle::at(&entry.path())).filter(|app| {
        let details = Command::new("/usr/bin/codesign").args(["-dv", "--verbose=2"]).arg(&app.path).output();
        details.is_ok_and(|out| {
            String::from_utf8_lossy(&out.stderr).contains("Authority=Developer ID Application")
        })
    });
    for app in known.take(1) {
        let copy = build(dir.path(), "tiruan", &app.id, "99.0.0");
        assert!(!copy.is_from_same_maker(&app), "{}", app.id);
    }
}
