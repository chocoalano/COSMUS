//! T107 dan T111: menggulir dan membuka percakapan di jendela milik tes ini sendiri, tanpa izin apa pun dan tanpa menyentuh aplikasi lain. Yang diperiksa
//! adalah letak gulirannya yang sebenarnya, bukan yang dilaporkan adapter.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    if terbuka::is_open("gulir_macos") {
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
        cell::{Cell, RefCell},
        process,
        sync::{
            atomic::{AtomicBool, Ordering},
            mpsc,
        },
        thread,
        time::Duration,
    };

    use cosmus_approval::{Action, Pane, Way};
    use cosmus_platform_bridge::{BridgeError, Desktop, NativeDesktop, Outcome};
    use dispatch2::DispatchQueue;
    use objc2::{
        DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
        rc::Retained,
        runtime::{NSObject, NSObjectProtocol},
        sel,
    };
    use objc2_app_kit::{
        NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSButton, NSScrollView, NSSlider,
        NSTextField, NSView, NSWindow, NSWindowStyleMask,
    };
    use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

    use super::gates::{World, app};

    const ROWS: usize = 40;
    const ROW: f64 = 24.;
    const TALL: f64 = ROWS as f64 * ROW;

    /// Isi jendela obrolannya: judul, baris pesannya, dan nama yang pernah diklik.
    struct Talks {
        heading: Retained<NSTextField>,
        list: Retained<NSScrollView>,
        lines: Vec<Retained<NSTextField>>,
        clicked: RefCell<Vec<String>>,
    }

    impl Talks {
        fn show(&self, name: &str) {
            // Emoji di sebuah nama terbaca lain di daftar dan di judulnya.
            let title = if name == "Arisan RW 8" { "Arisan RW 36" } else { name };
            self.heading.setStringValue(&NSString::from_str(title));
            let texts = messages(name);
            // Pesan terakhirnya selalu di baris paling bawah.
            let blank = self.lines.len() - texts.len();
            for (index, line) in self.lines.iter().enumerate() {
                let text = index.checked_sub(blank).map_or("", |index| &texts[index]);
                line.setStringValue(&NSString::from_str(text));
            }
            let clip = self.list.contentView();
            clip.scrollToPoint(NSPoint::ZERO);
            self.list.reflectScrolledClipView(&clip);
        }
    }

    define_class!(
        // SAFETY: NSObject tidak punya syarat turunan, dan kelas ini tidak menimpa `dealloc`.
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[ivars = Talks]
        struct Rows;

        // SAFETY: NSObjectProtocol tidak punya syarat tambahan.
        unsafe impl NSObjectProtocol for Rows {}

        impl Rows {
            #[unsafe(method(open:))]
            fn open(&self, row: &NSButton) {
                let name = row.title().to_string();
                self.ivars().clicked.borrow_mut().push(name.clone());
                if name != "Macet" {
                    self.ivars().show(&name);
                }
            }
        }
    );

    struct Desk {
        rows: Retained<Rows>,
        talk: Retained<NSWindow>,
        sound: Retained<NSWindow>,
        list: Retained<NSScrollView>,
        slider: Retained<NSSlider>,
        cover: Retained<NSWindow>,
    }

    thread_local! {
        static DESK: Cell<Option<&'static Desk>> = const { Cell::new(None) };
    }

    fn on_desk<T: Send + 'static>(ask: impl FnOnce(&Desk) -> T + Send + 'static) -> T {
        let (sender, answer) = mpsc::channel();
        DispatchQueue::main().exec_async(move || {
            let desk = DESK.get().expect("jendelanya sudah ada");
            sender.send(ask(desk)).expect("masih ditunggu");
        });
        answer.recv_timeout(Duration::from_secs(5)).expect("thread utama menjawab")
    }

    pub fn run() {
        let mtm = MainThreadMarker::new().expect("tes ini berjalan di thread utama");
        let ns_app = NSApplication::sharedApplication(mtm);
        ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);

        let talk = window(mtm, "Obrolan", 100., NSSize::new(520., 460.), NSWindowStyleMask::Titled);
        let content = talk.contentView().unwrap();
        let heading = label(&content, "Grup Keluarga", 200., 425.);
        label(&content, "Tulis pesan", 200., 12.);
        label(&content, "Siap", 16., 300.);
        let list = NSScrollView::new(mtm);
        list.setFrame(NSRect::new(NSPoint::new(180., 45.), NSSize::new(330., 370.)));
        list.setHasVerticalScroller(true);
        let pages = NSView::new(mtm);
        pages.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(310., TALL)));
        let place =
            |(index, text): (usize, &String)| label(&pages, text, 20., TALL - (index + 1) as f64 * ROW);
        let lines = rows().iter().enumerate().map(place).collect();
        list.setDocumentView(Some(&pages));
        content.addSubview(&list);
        let talks = Talks { heading, list: list.clone(), lines, clicked: RefCell::default() };
        let buttons = Rows::alloc(mtm).set_ivars(talks);
        // SAFETY: `init` milik NSObject dan ivar-nya sudah diisi.
        #[expect(unsafe_code)]
        let buttons: Retained<Rows> = unsafe { msg_send![super(buttons), init] };
        for (name, y) in [
            ("Grup Keluarga", 390.),
            ("Budi", 360.),
            ("Citra", 240.),
            ("Macet", 200.),
            ("Hapus akun", 160.),
            ("Kembar", 120.),
            ("Kembar", 80.),
            ("Arisan RW 8", 330.),
        ] {
            // SAFETY: selector-nya ada pada `buttons`, yang hidup selama proses ini berjalan.
            #[expect(unsafe_code)]
            let row = unsafe {
                NSButton::buttonWithTitle_target_action(
                    &NSString::from_str(name),
                    Some(&buttons),
                    Some(sel!(open:)),
                    mtm,
                )
            };
            row.setBordered(false);
            row.setFrame(NSRect::new(NSPoint::new(16., y), NSSize::new(100., 20.)));
            content.addSubview(&row);
        }

        let sound = window(mtm, "Suara", 700., NSSize::new(300., 200.), NSWindowStyleMask::Titled);
        let slider = NSSlider::new(mtm);
        slider.setFrame(NSRect::new(NSPoint::new(20., 99.), NSSize::new(260., 30.)));
        slider.setDoubleValue(0.5);
        sound.contentView().unwrap().addSubview(&slider);
        label(&sound.contentView().unwrap(), "Volume", 20., 150.);

        // Lebih kecil daripada yang dianggap jendela isi, jadi hanya menutupi titik gulirnya.
        let cover = window(mtm, "", 100., NSSize::new(60., 36.), NSWindowStyleMask::Borderless);
        cover.setFrame_display(NSRect::new(NSPoint::new(330., 425.), NSSize::new(60., 36.)), true);

        talk.makeKeyAndOrderFront(None);
        ns_app.activate();
        DESK.set(Some(Box::leak(Box::new(Desk { rows: buttons, talk, sound, list, slider, cover }))));

        thread::spawn(|| {
            thread::sleep(Duration::from_millis(500));
            let passed = std::panic::catch_unwind(checks).is_ok();
            println!("gulir_macos: {}", if passed { "ok" } else { "GAGAL" });
            process::exit(i32::from(!passed));
        });
        ns_app.run();
    }

    fn window(
        mtm: MainThreadMarker,
        title: &str,
        x: f64,
        size: NSSize,
        style: NSWindowStyleMask,
    ) -> Retained<NSWindow> {
        // SAFETY: jendela dibuat di thread utama dan tidak dilepas saat ditutup karena tidak pernah ditutup.
        #[expect(unsafe_code)]
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                NSRect::new(NSPoint::new(x, 200.), size),
                style,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        window.setTitle(&NSString::from_str(title));
        window
    }

    fn label(content: &NSView, text: &str, x: f64, y: f64) -> Retained<NSTextField> {
        let label = NSTextField::labelWithString(&NSString::from_str(text), content.mtm());
        label.setFrame(NSRect::new(NSPoint::new(x, y), NSSize::new(150., 20.)));
        content.addSubview(&label);
        label
    }

    fn messages(name: &str) -> Vec<String> {
        match name {
            "Grup Keluarga" => rows(),
            _ => (1..=6).map(|n| format!("{name} bagian {n}")).collect(),
        }
    }

    /// Sebagian berbunyi sama, seperti di percakapan sungguhan.
    fn rows() -> Vec<String> {
        const WORDS: [&str; 5] = ["Rapat jam", "Laporan toko", "Siap", "Kirim barang", "Stok gudang"];
        let row = |n: usize| match WORDS[n % 5] {
            "Siap" => "Siap".to_owned(),
            word => format!("{word} {}", n + 100),
        };
        (0..ROWS).map(row).collect()
    }

    /// Berapa titik isinya sudah tergulung ke atas.
    fn offset() -> f64 {
        on_desk(|desk| {
            let seen = desk.list.contentView().bounds();
            TALL - seen.origin.y - seen.size.height
        })
    }

    fn go_to(offset: f64) {
        on_desk(move |desk| {
            let clip = desk.list.contentView();
            clip.scrollToPoint(NSPoint::new(0., TALL - offset - clip.bounds().size.height));
            desk.list.reflectScrolledClipView(&clip);
        });
        thread::sleep(Duration::from_millis(200));
    }

    fn end() -> f64 {
        TALL - on_desk(|desk| desk.list.contentView().bounds().size.height)
    }

    /// Tanpa judul, karena membawa jendela proses ini sendiri ke depan menurut judulnya hanya boleh dari thread utama.
    fn scroll(way: Way, pages: u8) -> Action {
        Action::ScreenScroll { window: None, pane: Pane::Middle, way, pages }
    }

    fn perform(action: &Action, may_go_on: &dyn Fn() -> bool) -> Outcome {
        let desktop = NativeDesktop::for_own_window(app(), app().signer);
        desktop.perform(World::of(action.clone()).authorize().unwrap(), may_go_on)
    }

    /// Di mesin yang sibuk OS bisa terlambat memberi gambarnya. `from` mengembalikan letaknya sebelum dicoba lagi.
    fn read(way: Way, pages: u8, from: f64) -> Vec<String> {
        for _ in 0..5 {
            go_to(from);
            match perform(&scroll(way, pages), &|| true) {
                Outcome::Read(text) => return text.lines().map(str::to_owned).collect(),
                Outcome::NotDone(BridgeError::TargetUnavailable | BridgeError::NotFound) => {}
                other => panic!("{other:?}"),
            }
        }
        panic!("layarnya tidak terbaca");
    }

    /// Isi percakapannya, sesudah tulisan yang tidak ikut bergulir.
    fn talk(lines: &[String]) -> &[String] {
        let first = lines.iter().position(|line| line == "Tulis pesan").expect("kolom pesannya terbaca");
        &lines[first + 1..]
    }

    fn checks() {
        for (name, check) in [
            ("reads_a_whole_conversation_in_both_directions", reads_everything as fn()),
            ("reads_no_further_than_approved", stays_within_the_approved_screens),
            ("stops_in_the_middle_when_told_to", stops_in_the_middle),
            ("does_not_scroll_another_window", does_not_scroll_what_covers_it),
            ("opens_only_the_named_conversations", opens_only_the_named_conversations),
            ("a_name_listed_twice_is_not_opened", a_name_listed_twice_is_not_opened),
            ("a_click_that_opens_nothing_is_uncertain", a_click_that_opens_nothing_is_uncertain),
            (
                "what_was_read_is_kept_when_a_later_click_fails",
                what_was_read_is_kept_when_a_later_click_fails,
            ),
            (
                "a_heading_that_reads_differently_is_still_read",
                a_heading_that_reads_differently_is_still_read,
            ),
            ("does_not_turn_a_slider", does_not_turn_a_slider),
        ] {
            check();
            println!("test {name} ... ok");
        }
    }

    fn reads_everything() {
        for (way, from, to) in [(Way::Down, 0., end()), (Way::Up, end(), 0.)] {
            let lines = read(way, 10, from);
            assert_eq!(talk(&lines), rows(), "{way:?}: {lines:?}");
            assert!((offset() - to).abs() < 2., "{way:?} berhenti di {}", offset());
        }
    }

    fn stays_within_the_approved_screens() {
        let lines = read(Way::Down, 2, 0.);
        let seen = talk(&lines).len();
        assert!((20..30).contains(&seen), "{seen} baris dari dua layar");
        assert_eq!(talk(&lines)[..seen - 1], rows()[..seen - 1]);
        let turned = offset();
        assert!((150. ..250.).contains(&turned), "tergulir {turned} titik");
    }

    /// Penghentian berlaku di antara dua geseran, bukan hanya di antara dua layar.
    fn stops_in_the_middle() {
        go_to(0.);
        let is_stopped = AtomicBool::new(false);
        let may_go_on = || {
            if offset() > 0. {
                is_stopped.store(true, Ordering::Release);
            }
            !is_stopped.load(Ordering::Acquire)
        };
        let outcome = perform(&scroll(Way::Down, 10), &may_go_on);
        assert_eq!(outcome, Outcome::NotDone(BridgeError::Withdrawn));
        let turned = offset();
        assert!(turned > 0. && turned <= 90., "tergulir {turned} titik sesudah dihentikan");
    }

    fn does_not_scroll_what_covers_it() {
        go_to(0.);
        on_desk(|desk| desk.cover.orderFrontRegardless());
        thread::sleep(Duration::from_millis(300));
        // Jendela penutupnya tidak ikut turun ketika "Obrolan" dibawa ke depan.
        on_desk(|desk| desk.cover.setLevel(3));
        let outcome = perform(&scroll(Way::Down, 3), &|| true);
        on_desk(|desk| desk.cover.orderOut(None));
        assert_eq!(outcome, Outcome::NotDone(BridgeError::Covered));
        assert!(offset().abs() < 1.);
    }

    fn tour(names: &[&str]) -> Action {
        let names = names.iter().map(|name| (*name).to_owned()).collect();
        Action::ScreenTour { window: None, names, way: Way::Up, pages: 5 }
    }

    /// Mengembalikan hasilnya dan nama yang diklik sejak `Grup Keluarga` ditampilkan.
    fn visit(names: &[&str]) -> (Outcome, Vec<String>) {
        for _ in 0..5 {
            on_desk(|desk| {
                desk.rows.ivars().show("Grup Keluarga");
                desk.rows.ivars().clicked.borrow_mut().clear();
            });
            thread::sleep(Duration::from_millis(300));
            let outcome = perform(&tour(names), &|| true);
            let clicked = on_desk(|desk| desk.rows.ivars().clicked.borrow().clone());
            if outcome != Outcome::NotDone(BridgeError::TargetUnavailable) {
                return (outcome, clicked);
            }
        }
        panic!("layarnya tidak terbaca");
    }

    fn opens_only_the_named_conversations() {
        let (outcome, clicked) = visit(&["Budi", "Zaki", "Grup Keluarga"]);
        let Outcome::Read(text) = outcome else { panic!("{outcome:?}, klik {clicked:?}") };
        assert_eq!(clicked, ["Budi", "Grup Keluarga"], "yang lain tidak pernah disentuh");
        let parts: Vec<&str> = text.split("## ").skip(1).collect();
        let of =
            |index: usize| -> Vec<&str> { parts[index].lines().filter(|line| !line.is_empty()).collect() };
        let same = |lines: &[&str], name: &str| {
            let wanted: Vec<String> =
                [name.to_owned(), "Tulis pesan".into()].into_iter().chain(messages(name)).collect();
            let mut lines: Vec<&str> = lines.to_vec();
            let mut wanted: Vec<&str> = wanted.iter().map(String::as_str).collect();
            // Letak kolom pesannya bergantung pada apakah percakapannya cukup panjang untuk digulir.
            lines.sort_unstable();
            wanted.sort_unstable();
            assert_eq!(lines, wanted, "{text}");
        };
        same(&of(0), "Budi");
        assert_eq!(of(1), ["Zaki", "[Tidak dibuka: namanya tidak ditemukan di daftar percakapan.]"]);
        same(&of(2), "Grup Keluarga");
    }

    /// Dua percakapan bernama sama tidak bisa dibedakan, jadi tidak ada yang ditebak.
    fn a_name_listed_twice_is_not_opened() {
        let (outcome, clicked) = visit(&["Kembar", "Budi"]);
        let Outcome::Read(text) = outcome else { panic!("{outcome:?}, klik {clicked:?}") };
        assert_eq!(clicked, ["Budi"]);
        assert!(text.starts_with("## Kembar\n[Tidak dibuka: "), "{text}");
        assert!(text.contains("Budi bagian 6") && !text.contains("Kembar bagian"), "{text}");
    }

    fn a_click_that_opens_nothing_is_uncertain() {
        assert_eq!(visit(&["Macet", "Budi"]), (Outcome::Uncertain, vec!["Macet".into()]));
        assert_eq!(visit(&["Zaki"]), (Outcome::NotDone(BridgeError::NotFound), Vec::new()));
    }

    /// Sesudah klik yang tidak terbukti, tidak ada lagi yang diklik.
    fn what_was_read_is_kept_when_a_later_click_fails() {
        let (outcome, clicked) = visit(&["Budi", "Macet", "Citra"]);
        let Outcome::Read(text) = outcome else { panic!("{outcome:?}, klik {clicked:?}") };
        assert_eq!(clicked, ["Budi", "Macet"]);
        assert!(text.contains("Budi bagian 6"), "{text}");
        assert!(
            text.contains("## Macet\n[Tidak terbaca: ") && text.contains("## Citra\n[Tidak dibuka: "),
            "{text}"
        );
        assert!(!text.contains("Citra bagian"), "{text}");
    }

    fn a_heading_that_reads_differently_is_still_read() {
        let (outcome, clicked) = visit(&["Arisan RW 8", "Budi"]);
        let Outcome::Read(text) = outcome else { panic!("{outcome:?}, klik {clicked:?}") };
        assert_eq!(clicked, ["Arisan RW 8", "Budi"]);
        assert!(text.contains("## Arisan RW 8\n"), "{text}");
        assert!(text.contains("Arisan RW 8 bagian 6") && text.contains("Budi bagian 6"), "{text}");
    }

    fn does_not_turn_a_slider() {
        on_desk(|desk| {
            desk.talk.orderOut(None);
            desk.sound.makeKeyAndOrderFront(None);
        });
        thread::sleep(Duration::from_millis(300));
        let action = scroll(Way::Up, 3);
        let desktop = NativeDesktop::for_own_window(app(), app().signer);
        let seen = (0..5).find_map(|_| desktop.element(&app(), &action)).expect("jendelanya terbaca");
        assert_eq!((seen.matches, seen.can_do), (1, false));
        assert_eq!(perform(&action, &|| true), Outcome::NotDone(BridgeError::NotWritable));
        let value = on_desk(|desk| desk.slider.doubleValue());
        assert!((value - 0.5).abs() < f64::EPSILON);
    }
}
