//! Menguji adapter AX pada jendela milik tes ini sendiri. macOS mengizinkan proses membaca elemennya sendiri tanpa
//! izin Accessibility, sehingga tidak ada aplikasi lain yang disentuh. Izinnya tetap dari dua belas gerbang.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    if terbuka::is_open("aksesibilitas_macos") {
        macos::run();
    }
}

#[cfg(target_os = "macos")]
mod terbuka;

#[cfg(target_os = "macos")]
#[path = "../../approval/tests/common/mod.rs"]
mod gates;

#[cfg(target_os = "macos")]
mod macos {
    use std::{
        cell::Cell,
        process, thread,
        time::{Duration, Instant},
    };

    use cosmus_approval::{
        Action, App, ApprovedStep, Control, ControlKind, Denied, Expect, Frame, SeenElement, Shortcut, Signer,
    };
    use cosmus_domain::automation::Platform;
    use cosmus_platform_bridge::{BridgeError, Desktop, NativeDesktop, Outcome};
    use dispatch2::DispatchQueue;
    use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained, sel};
    use objc2_app_kit::{
        NSAccessibility, NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSButton,
        NSEventModifierFlags, NSMenu, NSMenuItem, NSSecureTextField, NSTextField, NSView, NSWindow,
        NSWindowStyleMask,
    };
    use objc2_foundation::{NSObject, NSObjectProtocol, NSPoint, NSRect, NSSize, NSString, NSURL, ns_string};

    use super::gates::{World, app};

    define_class!(
        // SAFETY: NSObject tidak punya syarat turunan, dan kelas ini tidak menimpa `dealloc`.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = Retained<NSTextField>]
        struct Sender;

        // SAFETY: NSObjectProtocol tidak punya syarat tambahan.
        unsafe impl NSObjectProtocol for Sender {}

        impl Sender {
            #[unsafe(method(send:))]
            fn send(&self, _: &NSButton) {
                self.ivars().setStringValue(ns_string!("Terkirim"));
            }

            /// Menuliskan nama butir menunya, supaya terlihat tepat butir mana yang ditekan.
            #[unsafe(method(tell:))]
            fn tell(&self, item: &NSMenuItem) {
                self.ivars().setStringValue(&item.title());
            }
        }
    );

    pub fn run() {
        let mtm = MainThreadMarker::new().expect("tes ini berjalan di thread utama");
        let ns_app = NSApplication::sharedApplication(mtm);
        ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
        let window = window(mtm, "Laporan");
        let content = window.contentView().unwrap();
        field(&content, "awal", "nama", 10.);
        field(&content, "a", "kembar", 40.);
        field(&content, "b", "kembar", 70.);
        field(&content, "tetap", "terkunci", 100.).setEnabled(false);
        let secret = NSSecureTextField::new(mtm);
        secret.setStringValue(ns_string!("sandi-asli"));
        secret.setAccessibilityIdentifier(Some(ns_string!("sandi")));
        secret.setFrame(frame(130.));
        content.addSubview(&secret);

        let status = NSTextField::labelWithString(ns_string!("Draf"), mtm);
        status.setAccessibilityIdentifier(Some(ns_string!("status")));
        status.setFrame(frame(160.));
        content.addSubview(&status);
        // Sebagian aplikasi menamai teks dengan isinya sendiri.
        let note = NSTextField::labelWithString(ns_string!("Rahasia dagang"), mtm);
        note.setAccessibilityLabel(Some(ns_string!("Rahasia dagang")));
        note.setAccessibilityIdentifier(Some(ns_string!("catatan")));
        note.setFrame(frame(280.));
        content.addSubview(&note);
        let sender = Sender::alloc(mtm).set_ivars(status);
        // SAFETY: `init` milik NSObject dan ivar-nya sudah diisi.
        #[expect(unsafe_code)]
        let sender: Retained<Sender> = unsafe { msg_send![super(sender), init] };
        for (title, y) in [("Kirim", 190.), ("Hapus", 220.), ("Diam", 250.)] {
            let action = (title == "Kirim").then_some(sel!(send:));
            // SAFETY: selector-nya ada pada `sender`, yang hidup selama proses ini berjalan.
            #[expect(unsafe_code)]
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(title),
                    Some(&sender),
                    action,
                    mtm,
                )
            };
            button.setFrame(frame(y));
            content.addSubview(&button);
        }
        window.orderFront(None);
        ns_app.setMainMenu(Some(&menu_bar(mtm, &sender)));
        let site = page(mtm);
        site.orderFront(None);
        let other = self::window(mtm, "Lain");
        field(&other.contentView().unwrap(), "jauh", "nama", 10.);
        other.orderFront(None);

        // Tombolnya bernama umum. Hanya pertanyaannya yang menyebutkan akibatnya.
        let mut dialogs = Vec::new();
        for (title, question) in
            [("Konfirmasi", "Hapus 3 faktur?"), ("Info", "Laporan disimpan"), ("Kosong", "")]
        {
            let dialog = self::window(mtm, title);
            // SAFETY: NSWindow menerima NSString untuk subrole-nya, menurut NSAccessibility.
            #[expect(unsafe_code)]
            let () = unsafe { msg_send![&*dialog, setAccessibilitySubrole: ns_string!("AXDialog")] };
            let content = dialog.contentView().unwrap();
            let question = NSTextField::labelWithString(&NSString::from_str(question), mtm);
            question.setFrame(frame(100.));
            content.addSubview(&question);
            // SAFETY: selector-nya ada pada `sender`, yang hidup selama proses ini berjalan.
            #[expect(unsafe_code)]
            let button = unsafe {
                NSButton::buttonWithTitle_target_action(
                    ns_string!("OK"),
                    Some(&sender),
                    Some(sel!(send:)),
                    mtm,
                )
            };
            button.setFrame(frame(40.));
            content.addSubview(&button);
            dialog.orderFront(None);
            dialogs.push((dialog, question));
        }

        thread::spawn(|| {
            thread::sleep(Duration::from_millis(500));
            let passed = std::panic::catch_unwind(checks).is_ok();
            println!("aksesibilitas_macos: {}", if passed { "ok" } else { "GAGAL" });
            process::exit(i32::from(!passed));
        });
        ns_app.run();
    }

    /// Bilah menu dengan butir kembar, butir terlarang, pintasan, dan submenu.
    fn menu_bar(mtm: MainThreadMarker, sender: &Sender) -> Retained<NSMenu> {
        let item = |title: &str, key: &str| {
            // SAFETY: selector-nya ada pada `sender`, yang hidup selama proses ini berjalan.
            #[expect(unsafe_code)]
            unsafe {
                let item = NSMenuItem::initWithTitle_action_keyEquivalent(
                    NSMenuItem::alloc(mtm),
                    &NSString::from_str(title),
                    Some(sel!(tell:)),
                    &NSString::from_str(key),
                );
                item.setTarget(Some(sender));
                item
            }
        };
        let menu = |title: &str, items: Vec<Retained<NSMenuItem>>| {
            let menu = NSMenu::initWithTitle(NSMenu::alloc(mtm), &NSString::from_str(title));
            menu.setAutoenablesItems(false);
            items.iter().for_each(|item| menu.addItem(item));
            menu
        };
        let opener = |title: &str, items: Vec<Retained<NSMenuItem>>| {
            let opener = NSMenuItem::new(mtm);
            opener.setTitle(&NSString::from_str(title));
            opener.setSubmenu(Some(&menu(title, items)));
            opener
        };
        let redo = item("Ulangi", "z");
        redo.setKeyEquivalentModifierMask(NSEventModifierFlags::Command | NSEventModifierFlags::Shift);
        let dead = item("Buka Berkas…", "o");
        dead.setEnabled(false);
        let export = opener("Ekspor", vec![item("Gambar", ""), item("Teks", "")]);
        let remove = opener("Hapus", vec![item("Semua", "")]);
        let file = opener(
            "Berkas",
            vec![item("Cetak", ""), item("Cetak…", ""), item("Dokumen Baru", "n"), dead, export, remove],
        );
        let edit =
            opener("Edit", vec![item("Urungkan", "z"), redo, item("Balas", "s"), item("Hapus Baris", "a")]);
        let twins = opener("Lihat", vec![item("Besar", "f"), item("besar", "f")]);
        let services = opener("Layanan", vec![item("Ringkas", "")]);
        let own = opener("Editor", vec![services]);
        menu("Utama", vec![own, file, edit, twins])
    }

    /// Jendela berisi satu halaman, dengan bingkai dari situs lain di dalamnya. Bilah alamatnya di luar halaman.
    fn page(mtm: MainThreadMarker) -> Retained<NSWindow> {
        let window = window(mtm, "Toko");
        let content = window.contentView().unwrap();
        field(&content, "https://toko.contoh.id", "alamat", 270.);
        let area = |address: &str, inside: &NSView, height: f64| {
            let area = NSView::initWithFrame(
                NSView::alloc(mtm),
                NSRect::new(NSPoint::new(0., 0.), NSSize::new(300., height)),
            );
            area.setAccessibilityElement(true);
            let url = NSURL::URLWithString(&NSString::from_str(address)).unwrap();
            area.setAccessibilityURL(Some(&url));
            // SAFETY: NSView menerima NSString untuk perannya, menurut NSAccessibility.
            #[expect(unsafe_code)]
            let () = unsafe { msg_send![&*area, setAccessibilityRole: ns_string!("AXWebArea")] };
            inside.addSubview(&area);
            area
        };
        let shop = area("https://toko.contoh.id/pesanan?no=7", &content, 260.);
        field(&shop, "", "penerima", 200.);
        field(&shop, "", "kota", 230.);
        let ad = area("https://iklan.contoh.com/x", &shop, 90.);
        field(&ad, "", "penerima", 50.);
        field(&ad, "", "surel", 20.);
        let odd = area("about:blank", &shop, 110.);
        field(&odd, "", "tanpa-situs", 90.);
        window
    }

    fn frame(y: f64) -> NSRect {
        NSRect::new(NSPoint::new(10., y), NSSize::new(200., 24.))
    }

    fn window(mtm: MainThreadMarker, title: &str) -> Retained<NSWindow> {
        // SAFETY: jendela dibuat di thread utama dan tidak dilepas saat ditutup karena tidak pernah ditutup.
        #[expect(unsafe_code)]
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(0., 0.), NSSize::new(300., 300.)),
                NSWindowStyleMask::Titled,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setTitle(&NSString::from_str(title));
        window
    }

    fn field(content: &NSView, text: &str, id: &str, y: f64) -> Retained<NSTextField> {
        let field = NSTextField::textFieldWithString(&NSString::from_str(text), content.mtm());
        field.setAccessibilityIdentifier(Some(&NSString::from_str(id)));
        field.setFrame(frame(y));
        content.addSubview(&field);
        field
    }

    fn by_id(kind: ControlKind, id: &str) -> Control {
        Control {
            kind,
            identifier: Some(id.into()),
            label: None,
            window: Some("Laporan".into()),
            origin: None,
        }
    }

    fn read(id: &str) -> Action {
        Action::Read { control: by_id(ControlKind::TextField, id) }
    }

    fn write(id: &str, value: &str) -> Action {
        Action::SetText { control: by_id(ControlKind::TextField, id), value: value.into() }
    }

    fn press(label: &str, expected: Option<&str>) -> Action {
        let control = Control {
            kind: ControlKind::Button,
            identifier: None,
            label: Some(label.into()),
            window: Some("Laporan".into()),
            origin: None,
        };
        let expect =
            expected.map(|text| Expect { control: by_id(ControlKind::Text, "status"), text: text.into() });
        Action::Invoke { control, expect }
    }

    fn desktop() -> NativeDesktop {
        NativeDesktop::for_own_window(app(), app().signer)
    }

    fn perform(action: Action) -> Outcome {
        let is_shortcut = matches!(action, Action::Shortcut { .. });
        let mut world = World::of(action);
        if is_shortcut {
            // Sebuah pintasan tidak menyebutkan nama butirnya. Gerbangnya selalu melihat nama yang aman.
            world.element.as_mut().unwrap().label = Some("Simpan".into());
        }
        desktop().perform(world.authorize().unwrap(), &|| true)
    }

    fn seen(action: &Action) -> SeenElement {
        desktop().element(&app(), action).unwrap()
    }

    fn checks() {
        // Dibuat paling awal supaya sudah lewat umurnya saat dipakai.
        let old = (Instant::now(), World::of(write("nama", "terlambat")).authorize().unwrap());
        reads_and_writes_exactly_one_control();
        presses_and_proves_the_result();
        refuses_a_general_name_in_a_harmful_dialog();
        lists_controls_without_their_contents();
        refuses_a_menu_while_an_unclear_dialog_is_open();
        presses_exactly_one_menu_item();
        carries_out_a_shortcut_as_its_menu_item();
        writes_only_into_the_named_site();
        withdraws_right_before_the_effect(old);
        never_touches_an_app_it_cannot_verify();
    }

    fn reads_and_writes_exactly_one_control() {
        let not_done = |error| Outcome::NotDone(error);
        assert_eq!(perform(read("nama")), Outcome::Read("awal".into()));
        assert_eq!(perform(write("nama", "Laporan Désember 🙂")), Outcome::Verified);
        assert_eq!(perform(read("nama")), Outcome::Read("Laporan Désember 🙂".into()));
        assert_eq!(perform(read("tidak-ada")), not_done(BridgeError::NotFound));
        assert_eq!(perform(write("kembar", "x")), not_done(BridgeError::Ambiguous));
        assert_eq!(perform(write("terkunci", "x")), not_done(BridgeError::NotWritable));
        assert_eq!(perform(read("terkunci")), Outcome::Read("tetap".into()));
        assert_eq!(perform(read("sandi")), not_done(BridgeError::SecretField));
        assert_eq!(perform(write("sandi", "x")), not_done(BridgeError::SecretField));

        // Tanpa jendela, dua kontrol di dua jendela sama-sama cocok.
        let anywhere = Control { window: None, ..by_id(ControlKind::TextField, "nama") };
        assert_eq!(perform(Action::Read { control: anywhere.clone() }), not_done(BridgeError::Ambiguous));
        assert_eq!(seen(&Action::Read { control: anywhere }).matches, 2);

        assert_eq!(seen(&write("nama", "")).matches, 1);
        assert!(seen(&write("nama", "")).can_do);
        assert!(!seen(&write("terkunci", "")).can_do);
        assert!(seen(&read("sandi")).is_secret);
        assert_eq!(seen(&read("tidak-ada")).matches, 0);
    }

    fn refuses_a_general_name_in_a_harmful_dialog() {
        let ok = |window: &str| {
            let Action::Invoke { mut control, expect } = press("OK", Some("Terkirim")) else {
                unreachable!()
            };
            control.window = Some(window.into());
            Action::Invoke { control, expect }
        };
        // Gerbangnya melihat jendela yang sebenarnya, dan adapternya menolak lagi walaupun gerbangnya tertipu.
        for (window, denied) in [
            ("Konfirmasi", Some(Denied::ProhibitedHere)),
            ("Kosong", Some(Denied::ImpactUnknown)),
            ("Info", None),
        ] {
            let found = seen(&ok(window));
            assert_eq!(found.around.as_ref().unwrap().frame, Frame::Dialog, "{window}");
            let mut world = World::of(ok(window));
            world.element = Some(found);
            assert_eq!(world.authorize().err(), denied, "{window}");
        }
        assert_eq!(perform(ok("Konfirmasi")), Outcome::NotDone(BridgeError::NotWritable));
        assert_eq!(perform(ok("Info")), Outcome::Uncertain, "ditekan, tetapi tandanya sudah ada");
        let around = seen(&press("Kirim", None)).around.unwrap();
        assert_eq!(around.frame, Frame::Window);
        assert!(around.texts.iter().any(|text| text == "Terkirim"), "{:?}", around.texts);
    }

    fn presses_and_proves_the_result() {
        let kirim = seen(&press("Kirim", None));
        assert_eq!((kirim.matches, kirim.can_do, kirim.label.as_deref()), (1, true, Some("Kirim")));
        assert_eq!(perform(press("Diam", Some("Terkirim"))), Outcome::Uncertain, "tidak ada yang berubah");
        assert_eq!(perform(press("Diam", None)), Outcome::Uncertain, "tidak ada yang membuktikan");
        assert_eq!(perform(press("Kirim", Some("Terkirim"))), Outcome::Verified);
        // Tulisan dari penekanan sebelumnya tidak membuktikan penekanan ini.
        assert_eq!(perform(press("Kirim", Some("Terkirim"))), Outcome::Uncertain);
    }

    /// Untuk menunya sendiri, macOS hanya menjawab sebuah proses dari thread utamanya.
    fn on_main<T: Send>(ask: impl FnOnce() -> T + Send) -> T {
        let mut answer = None;
        DispatchQueue::main().exec_sync(|| answer = Some(ask()));
        answer.unwrap()
    }

    fn menu(path: &[&str]) -> Action {
        Action::Menu {
            window: None,
            path: path.iter().map(|name| (*name).to_owned()).collect(),
            expect: None,
        }
    }

    fn shortcut(shortcut: Shortcut) -> Action {
        Action::Shortcut { window: None, shortcut, expect: None }
    }

    /// Nama butir yang benar-benar ditekan, yang ditulis butir itu sendiri ke statusnya.
    fn is_carried_out(action: Action, title: &str) -> bool {
        assert_eq!(
            on_main(|| perform(action)),
            Outcome::Uncertain,
            "tanpa tanda, hasilnya tidak pernah pasti"
        );
        let since = Instant::now();
        while since.elapsed() < Duration::from_secs(3) {
            if status() == title {
                return true;
            }
            thread::sleep(Duration::from_millis(20));
        }
        false
    }

    fn status() -> String {
        let Outcome::Read(text) = perform(Action::Read { control: by_id(ControlKind::Text, "status") })
        else {
            panic!("statusnya selalu terbaca")
        };
        text
    }

    fn bring_forward(title: &'static str) {
        on_main(move || {
            let mtm = MainThreadMarker::new().unwrap();
            let windows = NSApplication::sharedApplication(mtm).windows();
            let window = windows.iter().find(|window| window.title().to_string() == title).unwrap();
            window.makeMainWindow();
        });
        assert_eq!(on_main(|| seen(&menu(&["Berkas", "Cetak"]))).window.as_deref(), Some(title));
    }

    /// Butirnya biasa saja, tetapi dialog di depannya tidak menyebutkan apa yang sedang ditanyakan.
    fn refuses_a_menu_while_an_unclear_dialog_is_open() {
        bring_forward("Kosong");
        let print = menu(&["Berkas", "Cetak"]);
        let mut world = World::of(print.clone());
        world.element = Some(on_main(|| seen(&print)));
        assert_eq!(world.authorize().err(), Some(Denied::ImpactUnknown));
        assert_eq!(on_main(|| perform(print)), Outcome::NotDone(BridgeError::Moved));
        bring_forward("Laporan");
    }

    fn presses_exactly_one_menu_item() {
        assert!(is_carried_out(menu(&["Berkas", "Ekspor", "Teks"]), "Teks"));
        assert!(is_carried_out(menu(&["berkas", "ekspor", "gambar"]), "Gambar"));
        // "Cetak" dan "Cetak…" berdampingan. Yang ditulis persis yang ditekan.
        assert!(is_carried_out(menu(&["Berkas", "Cetak…"]), "Cetak…"));
        assert!(is_carried_out(menu(&["Berkas", "Cetak"]), "Cetak"));

        let seen = |path: &[&str]| on_main(|| seen(&menu(path)));
        let refused = |action| match on_main(|| perform(action)) {
            Outcome::NotDone(error) => error,
            other => panic!("{other:?}"),
        };
        assert_eq!(refused(menu(&["Berkas", "Tidak ada"])), BridgeError::NotFound);
        assert_eq!(refused(menu(&["Berkas", "Ekspor"])), BridgeError::NotFound, "hanya membuka submenu");
        assert_eq!((seen(&["Lihat", "BESAR"]).matches, seen(&["Apple", "Tentang Mac Ini"]).matches), (2, 0));
        assert_eq!(refused(menu(&["Lihat", "BESAR"])), BridgeError::Ambiguous);
        assert!(!seen(&["Berkas", "Buka Berkas…"]).can_do, "sedang mati");
        assert_eq!(refused(menu(&["Berkas", "Buka Berkas…"])), BridgeError::Moved);
        let elsewhere = Action::Menu {
            window: Some("Toko".into()),
            path: vec!["Berkas".into(), "Cetak".into()],
            expect: None,
        };
        assert_eq!(refused(elsewhere), BridgeError::NotFound, "jendela itu bukan yang utama");
        thread::sleep(Duration::from_millis(300));
        assert_eq!(status(), "Cetak", "yang ditolak tidak menekan apa pun");
    }

    fn carries_out_a_shortcut_as_its_menu_item() {
        let seen = |chosen| on_main(|| seen(&shortcut(chosen)));
        let known =
            [(Shortcut::New, "Dokumen Baru"), (Shortcut::Undo, "Urungkan"), (Shortcut::Redo, "Ulangi")];
        for (chosen, title) in known {
            assert_eq!(seen(chosen).label.as_deref(), Some(title));
            assert!(is_carried_out(shortcut(chosen), title), "{chosen:?}");
        }
        assert_eq!(seen(Shortcut::Find).matches, 2, "dua butir memakai pintasan yang sama");
        assert_eq!(seen(Shortcut::Open).matches, 0, "sedang mati");
        assert_eq!(seen(Shortcut::SelectAll).matches, 0, "dipasangkan ke butir terlarang");
        // Gerbangnya menolak lebih dulu. Di sini gerbangnya sengaja tertipu.
        let save = on_main(|| perform(shortcut(Shortcut::Save)));
        assert_eq!(save, Outcome::NotDone(BridgeError::Moved), "⌘S dipasangkan ke Balas");
        thread::sleep(Duration::from_millis(300));
        assert_eq!(status(), "Ulangi");
    }

    fn browser() -> App {
        App { id: "com.google.Chrome".into(), ..app() }
    }

    fn on_site(origin: Option<&str>, id: &str) -> Control {
        Control { window: None, origin: origin.map(Into::into), ..by_id(ControlKind::TextField, id) }
    }

    /// Menjalankan langkah browser, dengan gerbang yang melihat elemen sebenarnya bila `is_honest`.
    fn browse(action: Action, is_honest: bool) -> Result<Outcome, Denied> {
        let desktop = NativeDesktop::for_own_window(browser(), app().signer);
        let mut world = World::of(action.clone());
        world.aim_at(&browser());
        if is_honest {
            world.element = desktop.element(&browser(), &action);
        }
        world.authorize().map(|step| desktop.perform(step, &|| true))
    }

    fn writes_only_into_the_named_site() {
        const SHOP: Option<&str> = Some("https://toko.contoh.id");
        let write = |origin, id| Action::SetText { control: on_site(origin, id), value: "Ani".into() };
        let read = |origin, id| Action::Read { control: on_site(origin, id) };
        // Bingkai iklannya juga punya kolom "penerima".
        assert_eq!(browse(write(SHOP, "penerima"), true), Ok(Outcome::Verified));
        assert_eq!(browse(read(SHOP, "penerima"), true), Ok(Outcome::Read("Ani".into())));
        assert_eq!(
            browse(read(Some("https://iklan.contoh.com"), "penerima"), true),
            Ok(Outcome::Read(String::new()))
        );
        assert_eq!(
            browse(write(SHOP, "surel"), true),
            Err(Denied::ElementMissing),
            "kolom milik bingkai lain"
        );
        assert_eq!(browse(write(SHOP, "tanpa-situs"), true), Err(Denied::ElementMissing));
        assert_eq!(browse(write(SHOP, "alamat"), true), Err(Denied::ElementMissing), "bilah alamatnya");
        assert_eq!(browse(write(None, "alamat"), true), Err(Denied::TargetBlocked));
        // Adapternya menolak lagi walaupun gerbangnya tertipu.
        for id in ["surel", "tanpa-situs", "alamat"] {
            assert_eq!(browse(write(SHOP, id), false), Ok(Outcome::NotDone(BridgeError::NotFound)), "{id}");
        }

        let controls = NativeDesktop::for_own_window(browser(), app().signer).controls(&browser()).unwrap();
        let sites = |id: &str| {
            let found = controls.iter().filter(|control| control.identifier.as_deref() == Some(id));
            found.map(|control| control.origin.as_deref()).collect::<Vec<_>>()
        };
        assert_eq!(sites("kota"), [SHOP]);
        assert_eq!(sites("surel"), [Some("https://iklan.contoh.com")]);
        assert_eq!((sites("alamat"), sites("tanpa-situs")), (vec![None], vec![None]));
        let plain = desktop().controls(&app()).unwrap();
        assert!(plain.iter().all(|control| control.origin.is_none()), "di aplikasi biasa tidak ada situs");
    }

    fn lists_controls_without_their_contents() {
        let controls = desktop().controls(&app()).unwrap();
        let listed = format!("{controls:?}");
        for content in ["Désember", "sandi", "tetap", "Terkirim", "jauh", "Rahasia"] {
            assert!(!listed.contains(content), "{content} ikut di {listed}");
        }
        assert!(listed.contains("catatan"), "penandanya tetap ditawarkan");
        assert!(!listed.contains("Hapus"), "tombol di luar cakupan tidak ditawarkan");
        assert!(!listed.contains("kembar"), "yang tidak bisa dibedakan tidak ditawarkan");
        for control in &controls {
            let action = match control.kind {
                kind if kind.is_pressable() => Action::Invoke { control: control.clone(), expect: None },
                _ => Action::Read { control: control.clone() },
            };
            assert_eq!(seen(&action).matches, 1, "{control:?}");
        }
        let windows: Vec<_> = controls
            .iter()
            .filter(|control| control.identifier.as_deref() == Some("nama"))
            .map(|control| control.window.as_deref())
            .collect();
        assert_eq!(windows.len(), 2);
        assert!(windows.contains(&Some("Laporan")) && windows.contains(&Some("Lain")));
        let status = controls.iter().find(|control| control.identifier.as_deref() == Some("status")).unwrap();
        assert_eq!(
            (status.kind, &status.window),
            (ControlKind::Text, &None),
            "judul jendela hanya bila perlu"
        );
    }

    fn withdraws_right_before_the_effect((made, old): (Instant, ApprovedStep)) {
        let asked = Cell::new(0);
        let permit = World::of(write("nama", "terlambat")).authorize().unwrap();
        let outcome = desktop().perform(permit, &|| {
            asked.set(asked.get() + 1);
            asked.get() == 1
        });
        assert_eq!(
            outcome,
            Outcome::NotDone(BridgeError::Withdrawn),
            "berhenti setelah kontrolnya ditemukan"
        );
        assert_eq!(asked.get(), 2);

        thread::sleep(Duration::from_millis(5_100).saturating_sub(made.elapsed()));
        assert_eq!(desktop().perform(old, &|| true), Outcome::NotDone(BridgeError::Withdrawn));
        assert_eq!(perform(read("nama")), Outcome::Read("Laporan Désember 🙂".into()));
    }

    fn never_touches_an_app_it_cannot_verify() {
        let real = NativeDesktop::default();
        let not_done = |error| Outcome::NotDone(error);
        let permit = || World::of(write("nama", "x")).authorize().unwrap();
        assert_eq!(real.app(&app()), None, "tidak terpasang");
        assert_eq!(real.perform(permit(), &|| true), not_done(BridgeError::AppChanged));
        let launch = World::of(Action::Launch).authorize().unwrap();
        assert_eq!(real.perform(launch, &|| true), not_done(BridgeError::AppChanged));

        // Aplikasi yang sama, tetapi sudah ditandatangani orang lain.
        let resigned = NativeDesktop::for_own_window(app(), Signer::Team("LAINLAIN00".into()));
        assert_eq!(resigned.perform(permit(), &|| true), not_done(BridgeError::AppChanged));
        assert_eq!(perform(read("nama")), Outcome::Read("Laporan Désember 🙂".into()));

        // Finder selalu berjalan dan bertanda tangan Apple.
        let finder = App { platform: Platform::MacOs, id: "com.apple.finder".into(), signer: Signer::Apple };
        let seen = real.app(&finder).unwrap();
        assert_eq!((seen.signer, seen.copies), (Some(Signer::Apple), 1));
        assert!(real.running().iter().all(|found| !found.app.id.is_empty()));
        assert_eq!(real.controls(&finder), Err(BridgeError::Forbidden), "pengelola file");
        assert_eq!(real.element(&finder, &read("nama")), None);
    }
}
