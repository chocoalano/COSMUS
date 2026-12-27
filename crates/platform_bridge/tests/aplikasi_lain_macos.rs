//! Mengendalikan aplikasi Apple yang sungguhan lewat jalur yang dipakai orang: identitasnya diperiksa OS, dan izin
//! Aksesibilitas serta Perekaman Layarnya izin yang sebenarnya.
//!
//! Hanya berjalan dengan `COSMUS_UJI_KLIK=1`, di mesin yang tidak sedang dipakai orang: penunjuknya bergerak, dan TextEdit
//! serta Kalkulatornya ditutup paksa sesudahnya.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    macos::run();
}

#[cfg(target_os = "macos")]
#[path = "../../approval/tests/common/mod.rs"]
mod gates;

#[cfg(target_os = "macos")]
mod macos {
    use std::{env, panic::catch_unwind, process, thread, time::Duration};

    use cosmus_approval::{Action, App, Control, ControlKind, Mark, Pane, Place, Signer, Way};
    use cosmus_domain::automation::Platform;
    use cosmus_platform_bridge::{BridgeError, Desktop, NativeDesktop, Outcome};
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy, NSRunningApplication};
    use objc2_foundation::NSString;

    use super::gates::World;

    const EDITOR: &str = "com.apple.TextEdit";
    const CALCULATOR: &str = "com.apple.calculator";

    pub fn run() {
        if env::var("COSMUS_UJI_KLIK").is_ok_and(|value| value == "1") {
            let mtm = MainThreadMarker::new().expect("tes ini berjalan di thread utama");
            let ns_app = NSApplication::sharedApplication(mtm);
            ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
            thread::spawn(check_all);
            ns_app.run();
        }
        println!("aplikasi_lain_macos: dilewati, karena COSMUS_UJI_KLIK tidak diisi");
    }

    fn check_all() {
        let desktop = NativeDesktop::default();
        println!(
            "izin {:?} {:?} {:?}",
            desktop.permission(),
            desktop.screen_permission(),
            desktop.input_permission()
        );
        let checks: [(&str, fn()); 7] = [
            ("opens_an_app", opens_an_app),
            ("writes_and_reads_a_field", writes_and_reads_a_field),
            ("reads_the_screen", reads_the_screen),
            ("types_where_it_looks", types_where_it_looks),
            ("scrolls_to_the_end", scrolls_to_the_end),
            ("presses_what_it_sees", presses_what_it_sees),
            ("brings_a_window_to_the_front", brings_a_window_to_the_front),
        ];
        let mut has_passed = true;
        for (name, check) in checks {
            let is_ok = catch_unwind(check).is_ok();
            println!("test {name} ... {}", if is_ok { "ok" } else { "GAGAL" });
            has_passed &= is_ok;
        }
        for id in [EDITOR, CALCULATOR] {
            for app in &NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(id))
            {
                app.forceTerminate();
            }
        }
        println!("aplikasi_lain_macos: {}", if has_passed { "ok" } else { "GAGAL" });
        process::exit(i32::from(!has_passed));
    }

    fn app(id: &str) -> App {
        App { platform: Platform::MacOs, id: id.into(), signer: Signer::Apple }
    }

    /// Gambarnya sesekali terlambat diberikan OS, dan itu berarti belum ada yang dilakukan.
    fn perform(id: &str, action: &Action) -> Outcome {
        for _ in 0..5 {
            let mut world = World::of(action.clone());
            world.aim_at(&app(id));
            let outcome = NativeDesktop::default().perform(world.authorize().unwrap(), &|| true);
            if outcome != Outcome::NotDone(BridgeError::TargetUnavailable) {
                return outcome;
            }
            thread::sleep(Duration::from_millis(500));
        }
        panic!("layarnya tidak terbaca");
    }

    fn read(id: &str, action: &Action) -> String {
        match perform(id, action) {
            Outcome::Read(text) => text,
            other => panic!("{other:?}"),
        }
    }

    fn page() -> Control {
        // Aplikasinya sesekali terlambat menjawab, seperti di `perform`.
        let ask = |_| {
            let found = NativeDesktop::default().controls(&app(EDITOR));
            if found == Err(BridgeError::TargetUnavailable) {
                thread::sleep(Duration::from_millis(500));
                return None;
            }
            Some(found.unwrap())
        };
        let controls = (0..5).find_map(ask).expect("aplikasinya tidak menjawab");
        let page = controls.iter().find(|control| control.kind == ControlKind::TextArea);
        page.unwrap_or_else(|| panic!("{controls:?}")).clone()
    }

    fn opens_an_app() {
        for id in [EDITOR, CALCULATOR] {
            assert_eq!(perform(id, &Action::Launch), Outcome::Verified, "{id}");
        }
        thread::sleep(Duration::from_secs(3));
    }

    fn writes_and_reads_a_field() {
        let write = Action::SetText { control: page(), value: "Stok kopi tinggal 40 kg".into() };
        assert_eq!(perform(EDITOR, &write), Outcome::Verified);
        assert_eq!(read(EDITOR, &Action::Read { control: page() }).trim(), "Stok kopi tinggal 40 kg");
    }

    fn reads_the_screen() {
        let text = read(EDITOR, &Action::ScreenRead { window: None });
        assert!(text.contains("Stok kopi tinggal 40 kg"), "{text}");
    }

    fn types_where_it_looks() {
        let mark = Mark { text: "Stok kopi tinggal 40 kg".into(), window: page().window };
        let write = Action::ScreenType { mark, place: Place::On, value: "besok ".into() };
        let outcome = perform(EDITOR, &write);
        assert_eq!(outcome, Outcome::Verified, "{}", read(EDITOR, &Action::ScreenRead { window: None }));
        let text = read(EDITOR, &Action::Read { control: page() });
        assert!(text.contains("besok ") && text.len() == "Stok kopi tinggal 40 kgbesok ".len(), "{text}");
    }

    fn scrolls_to_the_end() {
        let rows: Vec<_> = (100..190).map(|n| format!("Baris laporan nomor {n}")).collect();
        let write = Action::SetText { control: page(), value: rows.join("\n") };
        assert_eq!(perform(EDITOR, &write), Outcome::Verified);
        // Letak gulirnya sesudah diisi tidak pasti, jadi dibawa ke atas dulu.
        let go = |way| Action::ScreenScroll { window: None, pane: Pane::Middle, way, pages: 10 };
        read(EDITOR, &go(Way::Up));
        let text = read(EDITOR, &go(Way::Down));
        let missing: Vec<_> = rows.iter().filter(|row| !text.contains(*row)).collect();
        assert!(missing.is_empty(), "tidak terbaca: {missing:?}");
    }

    fn presses_what_it_sees() {
        let window = NativeDesktop::default().marks(&app(CALCULATOR)).unwrap()[0].window.clone();
        let press = Action::ScreenPress { mark: Mark { text: "8".into(), window }, expect: Some("8".into()) };
        assert_eq!(perform(CALCULATOR, &press), Outcome::Verified);
    }

    /// Menurut daftar aplikasi milik macOS. `NSWorkspace` di dalam proses tes ini tidak selalu ikut diperbarui.
    #[expect(clippy::disallowed_types, reason = "bertanya ke macOS dari luar proses yang diuji")]
    fn in_front() -> String {
        let ask = |parts: &[&str]| {
            let answer = process::Command::new("/usr/bin/lsappinfo").args(parts).output().unwrap();
            String::from_utf8(answer.stdout).unwrap().trim().to_owned()
        };
        ask(&["info", "-only", "bundleid", &ask(&["front"])])
    }

    fn brings_a_window_to_the_front() {
        for id in [EDITOR, CALCULATOR] {
            assert_eq!(perform(id, &Action::Focus { window: None }), Outcome::Verified, "{id}");
            // macOS mengabarkannya ke proses lain sedikit sesudahnya.
            let mut front = String::new();
            let is_there = (0..20).any(|_| {
                thread::sleep(Duration::from_millis(100));
                front = in_front();
                front.contains(id)
            });
            assert!(is_there, "{id} tidak pernah di depan, yang di depan: {front}");
        }
    }
}
