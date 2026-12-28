//! Menguji tombol papan ketik dan daftar pilihan pada jendela milik tes ini sendiri. Kejadiannya hanya masuk ke antrean
//! proses ini, sehingga tidak ada aplikasi lain yang menerima tombol. Izinnya tetap dari dua belas gerbang.
//!
//! Hanya berjalan dengan `COSMUS_UJI_KLIK=1`, di mesin yang tidak sedang dipakai orang: ketikan hanya sampai ke jendela
//! yang di depan, jadi jendela tes ini mengambil fokusnya.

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
    use std::{
        cell::Cell,
        env, process,
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    use cosmus_approval::{Action, Control, ControlKind, Expect, SeenElement, Stroke};
    use cosmus_platform_bridge::{BridgeError, Desktop, NativeDesktop, Outcome};
    use dispatch2::DispatchQueue;
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
    use objc2_app_kit::{
        NSAccessibility, NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSButton, NSMenu,
        NSPopUpButton, NSSecureTextField, NSTextField, NSView, NSWindow, NSWindowStyleMask,
    };
    use objc2_core_foundation::CGPoint;
    use objc2_core_graphics::{CGEvent, CGEventTapLocation, CGEventType, CGMouseButton};
    use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, ns_string};

    use super::gates::{World, app};

    define_class!(
        // SAFETY: NSObject tidak punya syarat turunan, dan kelas ini tidak menimpa `dealloc`.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = Retained<NSTextField>]
        struct Presser;

        // SAFETY: NSObjectProtocol tidak punya syarat tambahan.
        unsafe impl NSObjectProtocol for Presser {}

        impl Presser {
            #[unsafe(method(press:))]
            fn press(&self, button: &NSButton) {
                self.ivars().setStringValue(&button.title());
            }
        }
    );

    define_class!(
        // SAFETY: NSPopUpButton boleh diturunkan, dan kelas ini tidak menimpa `dealloc`.
        #[unsafe(super(NSPopUpButton))]
        #[thread_kind = MainThreadOnly]
        struct List;

        // SAFETY: NSObjectProtocol tidak punya syarat tambahan.
        unsafe impl NSObjectProtocol for List {}

        impl List {
            /// macOS menyampaikan tekanan dari proses lain lewat thread utama. Dari proses yang sama tidak, jadi
            /// diteruskan di sini. Tanpa menunggu, karena daftarnya menahan thread itu selama terbuka.
            #[unsafe(method(accessibilityPerformPress))]
            fn press(&self) -> bool {
                // SAFETY: `open` ada di kelas ini dan tidak menerima argumen.
                #[expect(unsafe_code)]
                let () = unsafe {
                    msg_send![
                        self,
                        performSelectorOnMainThread: sel!(open),
                        withObject: None::<&NSObject>,
                        waitUntilDone: false,
                    ]
                };
                true
            }

            #[unsafe(method(open))]
            fn open(&self) {
                // SAFETY: tanpa pengirim, dan tombol ini tidak punya aksi yang membacanya.
                #[expect(unsafe_code)]
                unsafe {
                    self.performClick(None);
                }
            }
        }
    );

    define_class!(
        // SAFETY: NSMenu boleh diturunkan, dan kelas ini tidak menimpa `dealloc`.
        #[unsafe(super(NSMenu))]
        #[thread_kind = MainThreadOnly]
        struct Choices;

        // SAFETY: NSObjectProtocol tidak punya syarat tambahan.
        unsafe impl NSObjectProtocol for Choices {}

        impl Choices {
            /// Diteruskan ke thread utama, seperti tekanan pada [`List`].
            #[unsafe(method(accessibilityPerformCancel))]
            fn cancel(&self) -> bool {
                // SAFETY: `cancelTracking` milik NSMenu dan tidak menerima argumen.
                #[expect(unsafe_code)]
                let () = unsafe {
                    msg_send![
                        self,
                        performSelectorOnMainThread: sel!(cancelTracking),
                        withObject: None::<&NSObject>,
                        waitUntilDone: false,
                    ]
                };
                true
            }
        }
    );

    /// Yang sebenarnya terjadi di jendelanya, bukan yang dilaporkan adapter.
    struct Desk {
        windows: Vec<Retained<NSWindow>>,
        status: Retained<NSTextField>,
        city: Retained<List>,
    }

    thread_local! {
        static DESK: Cell<Option<&'static Desk>> = const { Cell::new(None) };
    }

    /// Bertanya atau mengubah jendelanya di thread utama.
    fn on_desk<T: Send + 'static>(ask: impl FnOnce(&Desk) -> T + Send + 'static) -> T {
        let (sender, answer) = mpsc::channel();
        DispatchQueue::main().exec_async(move || {
            let desk = DESK.get().expect("jendelanya sudah ada");
            sender.send(ask(desk)).expect("masih ditunggu");
        });
        answer.recv_timeout(Duration::from_secs(5)).expect("thread utama menjawab")
    }

    pub fn run() {
        if env::var("COSMUS_UJI_KLIK").is_ok_and(|value| value == "1") {
            show();
        } else {
            println!("papan_ketik_macos: dilewati, karena COSMUS_UJI_KLIK tidak diisi");
        }
    }

    fn show() {
        let mtm = MainThreadMarker::new().expect("tes ini berjalan di thread utama");
        let ns_app = NSApplication::sharedApplication(mtm);
        ns_app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        let status = NSTextField::labelWithString(ns_string!("Draf"), mtm);
        status.setAccessibilityIdentifier(Some(ns_string!("status")));
        status.setFrame(frame(10.));
        let presser = Presser::alloc(mtm).set_ivars(status.clone());
        // SAFETY: `init` milik NSObject dan ivar-nya sudah diisi.
        #[expect(unsafe_code)]
        let presser: Retained<Presser> = unsafe { msg_send![super(presser), init] };

        // Enter menekan tombol utama jendelanya, dan hanya namanya yang membedakan keempatnya.
        let kinds = [("Formulir", "Simpan"), ("Arsip", "Hapus"), ("Masuk", "Lanjut"), ("Bebas", "")];
        let windows: Vec<_> = kinds
            .iter()
            .map(|(title, main)| {
                let window = window(mtm, title);
                let content = window.contentView().unwrap();
                let first = field(&content, "nama", 220.);
                let second = field(&content, "kota", 190.);
                for (from, to) in [(&first, &second), (&second, &first)] {
                    // SAFETY: kedua kolom hidup selama jendelanya, yang tidak pernah ditutup.
                    #[expect(unsafe_code)]
                    unsafe {
                        from.setNextKeyView(Some(to));
                    }
                }
                if *title == "Masuk" {
                    let secret = NSSecureTextField::new(mtm);
                    secret.setFrame(frame(150.));
                    content.addSubview(&secret);
                }
                if !main.is_empty() {
                    // SAFETY: selector-nya ada pada `presser`, yang hidup selama proses ini berjalan.
                    #[expect(unsafe_code)]
                    let button = unsafe {
                        NSButton::buttonWithTitle_target_action(
                            &NSString::from_str(main),
                            Some(&presser),
                            Some(sel!(press:)),
                            mtm,
                        )
                    };
                    button.setKeyEquivalent(ns_string!("\r"));
                    button.setFrame(frame(110.));
                    content.addSubview(&button);
                }
                window
            })
            .collect();

        let content = windows[0].contentView().unwrap();
        content.addSubview(&status);
        // SAFETY: `initWithFrame:pullsDown:` milik NSPopUpButton, dan kelas turunannya tidak punya ivar.
        #[expect(unsafe_code)]
        let city: Retained<List> = unsafe {
            msg_send![super(List::alloc(mtm).set_ivars(())), initWithFrame: frame(70.), pullsDown: false]
        };
        // SAFETY: `init` milik NSMenu, dan kelas turunannya tidak punya ivar.
        #[expect(unsafe_code)]
        let choices: Retained<Choices> = unsafe { msg_send![super(Choices::alloc(mtm).set_ivars(())), init] };
        city.setMenu(Some(&choices));
        for name in ["Jakarta", "Bandung", "Hapus semua", "Medan"] {
            city.addItemWithTitle(&NSString::from_str(name));
        }
        city.setAutoenablesItems(false);
        city.itemWithTitle(ns_string!("Medan")).unwrap().setEnabled(false);
        city.setAccessibilityIdentifier(Some(ns_string!("daftar-kota")));
        content.addSubview(&city);
        windows.iter().for_each(|window| window.orderFront(None));
        ns_app.activate();
        DESK.set(Some(Box::leak(Box::new(Desk { windows, status, city }))));

        thread::spawn(|| {
            thread::sleep(Duration::from_millis(700));
            take_the_front();
            let is_ok = checks();
            println!("papan_ketik_macos: {}", if is_ok { "ok" } else { "GAGAL" });
            process::exit(i32::from(!is_ok));
        });
        ns_app.run();
    }

    fn frame(y: f64) -> NSRect {
        NSRect::new(NSPoint::new(10., y), NSSize::new(200., 26.))
    }

    fn window(mtm: MainThreadMarker, title: &str) -> Retained<NSWindow> {
        // SAFETY: jendela dibuat di thread utama dan tidak dilepas saat ditutup karena tidak pernah ditutup.
        #[expect(unsafe_code)]
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(200., 200.), NSSize::new(300., 260.)),
                NSWindowStyleMask::Titled,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setTitle(&NSString::from_str(title));
        window
    }

    fn field(content: &NSView, id: &str, y: f64) -> Retained<NSTextField> {
        let field = NSTextField::textFieldWithString(ns_string!(""), content.mtm());
        field.setAccessibilityIdentifier(Some(&NSString::from_str(id)));
        field.setFrame(frame(y));
        content.addSubview(&field);
        field
    }

    fn control(kind: ControlKind, id: &str, window: &str) -> Control {
        Control { kind, identifier: Some(id.into()), label: None, window: Some(window.into()), origin: None }
    }

    fn key(stroke: Stroke, id: &str, window: &str, expected: Option<&str>) -> Action {
        let status = control(ControlKind::Text, "status", "Formulir");
        let expect = expected.map(|text| Expect { control: status, text: text.into() });
        Action::Key { control: control(ControlKind::TextField, id, window), stroke, expect }
    }

    fn choose(choice: &str) -> Action {
        let control = control(ControlKind::PopUp, "daftar-kota", "Formulir");
        Action::Select { control, choice: choice.into() }
    }

    fn desktop() -> NativeDesktop {
        NativeDesktop::for_own_window(app(), app().signer)
    }

    fn seen(action: &Action) -> SeenElement {
        desktop().element(&app(), action).unwrap()
    }

    /// Izinnya dinilai dari yang terlihat di jendelanya, seperti di aplikasinya.
    fn perform(action: Action) -> Outcome {
        let mut world = World::of(action.clone());
        world.element = Some(seen(&action));
        desktop().perform(world.authorize().unwrap(), &|| true)
    }

    /// Izinnya diberikan saat jendelanya masih tampak aman, lalu jendelanya ternyata lain.
    fn perform_as_if_safe(action: Action) -> Outcome {
        let mut world = World::of(action);
        world.element = Some(seen(&key(Stroke::Enter, "nama", "Formulir", None)));
        desktop().perform(world.authorize().unwrap(), &|| true)
    }

    /// macOS tidak membiarkan sebuah program maju sendiri, jadi judul jendelanya diklik satu kali.
    fn take_the_front() {
        let (x, y) = on_desk(|desk| {
            desk.windows[0].orderFrontRegardless();
            let area = desk.windows[0].frame();
            let screen = desk.windows[0].screen().expect("jendelanya terlihat").frame();
            (
                area.origin.x + area.size.width / 2.,
                screen.size.height - area.origin.y - area.size.height + 10.,
            )
        });
        for kind in [CGEventType::MouseMoved, CGEventType::LeftMouseDown, CGEventType::LeftMouseUp] {
            let event = CGEvent::new_mouse_event(None, kind, CGPoint::new(x, y), CGMouseButton::Left);
            CGEvent::post(CGEventTapLocation::HIDEventTap, Some(&event.unwrap()));
            thread::sleep(Duration::from_millis(100));
        }
        thread::sleep(Duration::from_millis(500));
    }

    fn come_forward(title: &'static str) {
        on_desk(move |desk| {
            let window = desk.windows.iter().find(|window| window.title().to_string() == title).unwrap();
            window.makeKeyAndOrderFront(None);
            desk.status.setStringValue(ns_string!("Draf"));
        });
        let started = Instant::now();
        let is_key = move || {
            on_desk(move |desk| {
                desk.windows.iter().any(|window| window.isKeyWindow() && window.title().to_string() == title)
            })
        };
        while !is_key() {
            assert!(started.elapsed() < Duration::from_secs(5), "jendela {title} tidak pernah di depan");
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn status() -> String {
        on_desk(|desk| desk.status.stringValue().to_string())
    }

    /// Kolom yang sedang diketik di jendela depan. Selama mengetik, yang fokus adalah penyunting di dalam kolomnya.
    fn typing_in() -> Option<String> {
        on_desk(|desk| {
            let window = desk.windows.iter().find(|window| window.isKeyWindow())?;
            let fields = window.contentView()?.subviews();
            let fields = fields.iter().filter_map(|view| view.downcast::<NSTextField>().ok());
            let field = { fields }.find(|field| field.currentEditor().is_some())?;
            field.accessibilityIdentifier().map(|id| id.to_string())
        })
    }

    fn checks() -> bool {
        let checks: &[(&str, fn())] = &[
            ("tab_moves_to_the_next_field_and_back", tab_moves_to_the_next_field_and_back),
            ("enter_presses_the_button_that_was_judged", enter_presses_the_button_that_was_judged),
            ("enter_never_presses_a_prohibited_button", enter_never_presses_a_prohibited_button),
            ("a_key_goes_nowhere_once_a_person_types", a_key_goes_nowhere_once_a_person_types),
            ("a_key_stays_out_of_another_field", a_key_stays_out_of_another_field),
            ("chooses_exactly_one_option", chooses_exactly_one_option),
            ("an_unclear_option_closes_the_list_again", an_unclear_option_closes_the_list_again),
        ];
        let mut is_ok = true;
        for (name, check) in checks {
            let started = Instant::now();
            let has_passed = std::panic::catch_unwind(check).is_ok();
            println!(
                "{name}: {} ({} ms)",
                if has_passed { "ok" } else { "GAGAL" },
                started.elapsed().as_millis()
            );
            is_ok &= has_passed;
        }
        is_ok
    }

    fn tab_moves_to_the_next_field_and_back() {
        come_forward("Formulir");
        assert_eq!(perform(key(Stroke::Tab, "nama", "Formulir", None)), Outcome::Verified);
        assert_eq!(typing_in().as_deref(), Some("kota"));
        assert_eq!(perform(key(Stroke::BackTab, "kota", "Formulir", None)), Outcome::Verified);
        assert_eq!(typing_in().as_deref(), Some("nama"));
        assert_eq!(perform(key(Stroke::Escape, "nama", "Formulir", None)), Outcome::Uncertain);
        assert_eq!(status(), "Draf", "tidak satu pun menekan tombolnya");
    }

    fn enter_presses_the_button_that_was_judged() {
        come_forward("Formulir");
        let enter = key(Stroke::Enter, "nama", "Formulir", Some("Simpan"));
        assert_eq!(seen(&enter).enters.as_deref(), Some("Simpan"));
        assert_eq!(perform(enter), Outcome::Verified);
        assert_eq!(status(), "Simpan");
    }

    fn enter_never_presses_a_prohibited_button() {
        for title in ["Arsip", "Masuk"] {
            come_forward(title);
            let enter = key(Stroke::Enter, "nama", title, None);
            let mut world = World::of(enter.clone());
            world.element = Some(seen(&enter));
            assert!(world.authorize().is_err(), "{title}");
            // Jendelanya berubah sesudah izinnya diberikan.
            assert_eq!(perform_as_if_safe(enter), Outcome::NotDone(BridgeError::Moved), "{title}");
            assert_eq!(status(), "Draf", "{title}");
        }
        // Tanpa tombol utama, tidak ada yang menyebutkan akibatnya.
        come_forward("Bebas");
        assert_eq!(seen(&key(Stroke::Enter, "nama", "Bebas", None)).enters, None);
    }

    fn a_key_goes_nowhere_once_a_person_types() {
        come_forward("Formulir");
        let enter = key(Stroke::Enter, "nama", "Formulir", None);
        let mut world = World::of(enter.clone());
        world.element = Some(seen(&enter));
        let typed = Cell::new(0);
        let step = world.authorize().unwrap();
        // Orangnya mulai mengetik tepat sesudah COSMUS menunggu perangkatnya sepi.
        let outcome = desktop().perform(step, &|| {
            typed.set(typed.get() + 1);
            if typed.get() > 1 {
                desktop().pretend_a_key();
            }
            true
        });
        assert_eq!(outcome, Outcome::NotDone(BridgeError::PersonActive), "ditanya {} kali", typed.get());
        assert_eq!(status(), "Draf");
    }

    fn a_key_stays_out_of_another_field() {
        come_forward("Formulir");
        let tab = key(Stroke::Tab, "nama", "Formulir", None);
        let mut world = World::of(tab.clone());
        world.element = Some(seen(&tab));
        let step = world.authorize().unwrap();
        let asked = Cell::new(0);
        // Yang pertama saat menunggu perangkatnya sepi, dan yang kedua sebelum meminta fokusnya.
        // Aplikasinya memindahkan fokusnya sendiri sesudah kolomnya terbukti memegangnya.
        let outcome = desktop().perform(step, &|| {
            asked.set(asked.get() + 1);
            if asked.get() == 3 {
                on_desk(|desk| {
                    let fields = desk.windows[0].contentView().unwrap().subviews();
                    let other = fields.iter().find(|view| {
                        view.accessibilityIdentifier().is_some_and(|id| id.to_string() == "kota")
                    });
                    desk.windows[0].makeFirstResponder(other.as_deref().map(|view| &**view));
                });
            }
            true
        });
        assert_eq!(outcome, Outcome::NotDone(BridgeError::Unproven));
        assert_eq!(typing_in().as_deref(), Some("kota"));
    }

    fn chosen() -> String {
        on_desk(|desk| desk.city.titleOfSelectedItem().unwrap().to_string())
    }

    fn chooses_exactly_one_option() {
        come_forward("Formulir");
        assert_eq!(perform(choose("Bandung")), Outcome::Verified);
        assert_eq!(chosen(), "Bandung");
        assert_eq!(perform(choose("Bandung")), Outcome::Verified, "sudah terpilih");
    }

    fn an_unclear_option_closes_the_list_again() {
        come_forward("Formulir");
        let before = chosen();
        assert_eq!(perform(choose("Surabaya")), Outcome::NotDone(BridgeError::NotFound));
        assert_eq!(perform(choose("Medan")), Outcome::NotDone(BridgeError::NotWritable), "sedang mati");
        assert_eq!(chosen(), before);
        // Daftarnya tertutup, jadi pilihan berikutnya masih bisa.
        assert_eq!(perform(choose("Jakarta")), Outcome::Verified);
    }
}
