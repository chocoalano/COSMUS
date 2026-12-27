//! Memperbarui COSMUS dari Pengaturan, dari sudut pengguna. AC-61.
#![cfg(target_os = "macos")]

#[path = "../../platform_bridge/tests/bundel/mod.rs"]
mod bundel;
mod common;

use std::{fs, path::PathBuf};

use bundel::build;
use common::{Backstage, until, window::Window};
use cosmus_desktop::Screen;
use cosmus_platform_bridge::Bundle;
use cosmus_updater::{Release, SigningKey, pack};
use gpui::TestAppContext;

const ID: &str = "id.cosmus.desktop";

fn package(back: &Backstage, version: &str, key: &SigningKey) -> PathBuf {
    let built = build(&back.data, &format!("rakitan-{version}"), ID, version);
    let release = Release {
        id: ID.into(),
        version: format!("{version}+20270101.900").parse().unwrap(),
        target: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        system: "14.0".parse().unwrap(),
        schemas: cosmus_storage_sqlite::schemas(),
    };
    let file = back.data.join(format!("{version}.cosmusupdate"));
    fs::write(&file, pack(&built.path, &release, key).unwrap()).unwrap();
    file
}

/// COSMUS 0.1.0 yang terpasang, terbuka di Pengaturan. Di profil uji coba, peserta sudah memegang lisensinya.
fn settings<'a>(key: Option<&SigningKey>, cx: &'a mut TestAppContext) -> Window<'a> {
    let mut back = Backstage::new();
    if let Some(key) = key {
        let apps = back.data.join("Aplikasi");
        fs::create_dir(&apps).unwrap();
        back.updates = Some((key.public().to_string(), build(&apps, "COSMUS.app", ID, "0.1.0")));
        back.restart();
    }
    #[cfg(feature = "pilot")]
    let mut window = {
        back.licensed(14);
        Window::open(back, cx)
    };
    #[cfg(not(feature = "pilot"))]
    let mut window = {
        let mut window = Window::open(back, cx);
        window.sign_in(|_| {});
        window.create("Studio");
        window
    };
    window.click("menu-pengaturan");
    window.wait(Screen::Settings);
    window
}

fn pick(window: &mut Window, file: PathBuf) {
    window.click("pilih-pembaruan");
    until("dialog berkas", || {
        window.cx.run_until_parked();
        window.cx.did_prompt_for_paths()
    });
    window.cx.simulate_path_prompt_response(move |_| Some(vec![file]));
    window.settle();
}

fn installed(window: &Window) -> String {
    Bundle::at(&window.back.data.join("Aplikasi/COSMUS.app")).unwrap().version
}

#[gpui::test]
fn a_new_version_is_checked_shown_and_installed_only_after_a_click(cx: &mut TestAppContext) {
    let key = SigningKey::generate().unwrap();
    let mut window = settings(Some(&key), cx);
    window.wait_for("0.1.0 (20270101.900)");
    window.wait_for("tidak pernah mencari versi baru sendiri");
    let file = package(&window.back, "0.2.0", &key);
    pick(&mut window, file.clone());
    window.wait_for("COSMUS 0.2.0 (20270101.900) siap dipasang");
    assert_eq!(installed(&window), "0.1.0");

    window.click("batal-pembaruan");
    window.wait_for("tidak pernah mencari versi baru sendiri");
    assert!(!window.back.data.join("pembaruan").exists());

    pick(&mut window, file);
    window.wait_for("siap dipasang");
    let mut restarted = window.cx.expect_restart();
    window.click("pasang-pembaruan");
    window.wait_for("Pembaruan terpasang");
    let (place, arguments) = restarted.try_recv().unwrap().unwrap();
    assert_eq!(place, Some(window.back.data.join("Aplikasi/COSMUS.app")));
    assert!(arguments.is_empty());
    assert_eq!(installed(&window), "0.2.0");
}

#[gpui::test]
fn a_file_from_someone_else_is_refused_with_a_reason(cx: &mut TestAppContext) {
    let key = SigningKey::generate().unwrap();
    let mut window = settings(Some(&key), cx);
    let file = package(&window.back, "0.2.0", &SigningKey::generate().unwrap());
    pick(&mut window, file);
    window.wait_for("bukan milik penerbit COSMUS");
    assert!(!window.has("pasang-pembaruan"));
    let old = package(&window.back, "0.0.9", &key);
    pick(&mut window, old);
    window.wait_for("tidak lebih baru dari COSMUS yang terpasang");
    assert!(!window.has("pasang-pembaruan"));
    assert_eq!(installed(&window), "0.1.0");
}

#[gpui::test]
fn a_build_without_a_release_key_says_how_to_update(cx: &mut TestAppContext) {
    let mut window = settings(None, cx);
    window.wait_for("tidak bisa diperbarui dari dalam aplikasinya");
    assert!(!window.has("pilih-pembaruan"));
}
