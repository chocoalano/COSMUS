//! Gambar untuk rekaman sesi Kendali AI, dari jendela milik tes ini sendiri. Jendelanya tampil sebentar tanpa mengambil
//! fokus, dan tidak ada klik atau ketikan yang dikirim. T160.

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
    use std::{cell::Cell, process, sync::mpsc, thread, time::Duration};

    use cosmus_domain::film::{FRAME_BYTES, FRAME_SIDE};
    use cosmus_platform_bridge::{BridgeError, Desktop, NativeDesktop, OsSession};
    use dispatch2::DispatchQueue;
    use objc2::{MainThreadMarker, MainThreadOnly, rc::Retained};
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSSecureTextField, NSTextField,
        NSWindow, NSWindowStyleMask,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString, ns_string};

    use super::gates::app;

    struct Desk {
        window: Retained<NSWindow>,
        secret: Retained<NSSecureTextField>,
        small: Retained<NSWindow>,
    }

    thread_local! {
        static DESK: Cell<Option<&'static Desk>> = const { Cell::new(None) };
    }

    pub fn run() {
        let mtm = MainThreadMarker::new().expect("tes ini berjalan di thread utama");
        let ns_app = NSApplication::sharedApplication(mtm);
        ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        let window = window(mtm, "Stok", NSSize::new(420., 240.));
        let label = NSTextField::labelWithString(ns_string!("Stok 40 dus"), mtm);
        label.setFrame(NSRect::new(NSPoint::new(20., 180.), NSSize::new(200., 20.)));
        window.contentView().unwrap().addSubview(&label);
        let secret = NSSecureTextField::new(mtm);
        secret.setFrame(NSRect::new(NSPoint::new(20., 100.), NSSize::new(200., 24.)));
        let small = self::window(mtm, "Kecil", NSSize::new(120., 60.));
        let small_label = NSTextField::labelWithString(ns_string!("Kecil"), mtm);
        small.contentView().unwrap().addSubview(&small_label);
        for window in [&window, &small] {
            window.orderFrontRegardless();
        }
        DESK.set(Some(Box::leak(Box::new(Desk { window, secret, small }))));
        thread::spawn(|| {
            thread::sleep(Duration::from_millis(500));
            let passed = std::panic::catch_unwind(checks).is_ok();
            println!("rekaman_macos: {}", if passed { "ok" } else { "GAGAL" });
            process::exit(i32::from(!passed));
        });
        ns_app.run();
    }

    fn window(mtm: MainThreadMarker, title: &str, size: NSSize) -> Retained<NSWindow> {
        // SAFETY: jendela dibuat di thread utama dan tidak dilepas saat ditutup karena tidak pernah ditutup.
        #[expect(unsafe_code)]
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(120., 160.), size),
                NSWindowStyleMask::Titled,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setTitle(&NSString::from_str(title));
        window
    }

    /// Mengubah jendelanya di thread utama, lalu memberi waktu untuk digambar.
    fn change(change: impl FnOnce(&Desk) + Send + 'static) {
        let (sender, done) = mpsc::channel();
        DispatchQueue::main().exec_async(move || {
            change(DESK.get().unwrap());
            sender.send(()).unwrap();
        });
        done.recv().unwrap();
        thread::sleep(Duration::from_millis(400));
    }

    /// Lebar dan tinggi yang tertulis di JPEG-nya.
    fn size(picture: &[u8]) -> (u32, u32) {
        assert!(picture.starts_with(&[0xFF, 0xD8]), "bukan JPEG");
        let mut at = 2;
        loop {
            let (kind, length) = (picture[at + 1], u16::from_be_bytes([picture[at + 2], picture[at + 3]]));
            if (0xC0..=0xC2).contains(&kind) {
                let side = |from: usize| u32::from(u16::from_be_bytes([picture[from], picture[from + 1]]));
                return (side(at + 7), side(at + 5));
            }
            at += 2 + usize::from(length);
        }
    }

    fn checks() {
        let desktop = NativeDesktop::for_own_window(app(), app().signer);
        if desktop.session() != OsSession::Interactive {
            assert!(std::env::var_os("CI").is_none(), "layarnya terkunci di mesin CI");
            println!("DILEWATI: layarnya terkunci, jadi macOS tidak menyerahkan jendela mana pun");
            return;
        }
        let picture = desktop.picture(&app()).expect("jendela tanpa kolom rahasia");
        let (width, height) = size(&picture);
        println!("{width}x{height}, {} byte", picture.len());
        assert!(picture.len() <= FRAME_BYTES && width <= FRAME_SIDE);
        // Yang terbesar, bukan yang di depannya.
        assert!(width > height && width >= 420, "{width}x{height}");

        change(|desk| desk.window.contentView().unwrap().addSubview(&desk.secret));
        assert_eq!(desktop.picture(&app()), Err(BridgeError::Forbidden), "kolom rahasianya terlihat");
        change(|desk| desk.secret.removeFromSuperview());
        assert!(desktop.picture(&app()).is_ok());
        // Kolom rahasia di jendela lain milik aplikasinya juga menahannya.
        change(|desk| desk.small.contentView().unwrap().addSubview(&desk.secret));
        assert_eq!(desktop.picture(&app()), Err(BridgeError::Forbidden));
        change(|desk| desk.small.orderOut(None));
        assert!(desktop.picture(&app()).is_ok(), "jendela yang tertutup tidak lagi terlihat");
    }
}
