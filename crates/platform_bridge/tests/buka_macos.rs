//! Membuka aplikasi sungguhan. Tidak ikut berjalan otomatis karena terlihat di layar:
//! `cargo test -p cosmus-platform-bridge --test buka_macos -- --ignored`
#![cfg(target_os = "macos")]

#[path = "../../approval/tests/common/mod.rs"]
mod gates;

use std::cell::Cell;

use cosmus_approval::{Action, App, Signer};
use cosmus_domain::automation::Platform;
use cosmus_platform_bridge::{BridgeError, Desktop, NativeDesktop, Outcome};
use gates::World;
use objc2_app_kit::NSRunningApplication;
use objc2_foundation::NSString;

/// AC-53: alamatnya terbuka di browser yang disetujui, dan terbukti dari alamat yang disebut jendelanya.
#[test]
#[ignore = "membuka Safari dan satu halaman di internet, hanya untuk mesin GitHub"]
fn an_address_opens_in_the_approved_browser_and_is_proven_there() {
    let desktop = NativeDesktop::default();
    let safari = App { platform: Platform::MacOs, id: "com.apple.Safari".into(), signer: Signer::Apple };
    let open = |app: &App, address: &str, may_go_on: &dyn Fn() -> bool| {
        let mut world = World::of(Action::OpenUrl { address: address.into() });
        world.aim_at(app);
        desktop.perform(world.authorize().unwrap(), may_go_on)
    };
    let other = App { signer: Signer::Team("ABCDE12345".into()), ..safari.clone() };
    let page = "https://example.com/";
    assert_eq!(open(&other, page, &|| true), Outcome::NotDone(BridgeError::AppChanged));
    assert_eq!(open(&safari, page, &|| true), Outcome::Verified);
    let missing = "https://tidak-ada.example.com/";
    assert_eq!(open(&safari, missing, &|| true), Outcome::Uncertain);
}

#[test]
#[ignore = "membuka Kalkulator di latar belakang, lalu menutupnya"]
fn an_app_is_opened_only_when_its_signer_is_the_approved_one() {
    let desktop = NativeDesktop::default();
    let calculator =
        App { platform: Platform::MacOs, id: "com.apple.calculator".into(), signer: Signer::Apple };
    let seen = desktop.app(&calculator).unwrap();
    assert_eq!((seen.signer, seen.copies), (Some(Signer::Apple), 0), "tutup dulu Kalkulatornya");
    let launch = |app: &App, may_go_on: &dyn Fn() -> bool| {
        let mut world = World::of(Action::Launch);
        world.aim_at(app);
        desktop.perform(world.authorize().unwrap(), may_go_on)
    };

    let other = App { signer: Signer::Team("ABCDE12345".into()), ..calculator.clone() };
    assert_eq!(launch(&other, &|| true), Outcome::NotDone(BridgeError::AppChanged));
    let asked = Cell::new(0);
    let stopped = launch(&calculator, &|| {
        asked.set(asked.get() + 1);
        asked.get() == 1
    });
    assert_eq!(stopped, Outcome::NotDone(BridgeError::Withdrawn));
    assert_eq!(desktop.app(&calculator).unwrap().copies, 0, "belum terbuka");

    assert_eq!(launch(&calculator, &|| true), Outcome::Verified);
    let id = NSString::from_str(&calculator.id);
    let opened = NSRunningApplication::runningApplicationsWithBundleIdentifier(&id);
    assert_eq!(opened.len(), 1);
    assert!(!opened.firstObject().unwrap().isActive(), "tidak merebut fokus");
    assert!(opened.firstObject().unwrap().terminate());
}
