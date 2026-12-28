//! Aplikasi uji dengan tiga jendela sungguhan: formulir, arsip dengan kontrol yang namanya sama, dan papan berisi kartu
//! yang bisa ditarik. Ia mencatat sendiri yang diterimanya, sehingga hasil sebuah langkah tidak hanya dibuktikan oleh
//! COSMUS. Bisa tampil di proses tesnya, atau sebagai program terpisah yang disuruh lewat masukannya.
#![allow(dead_code, reason = "tiap pemakai memakai sebagian")]

use std::{
    cell::{Cell, RefCell},
    env,
    io::stdin,
    panic::catch_unwind,
    process,
    sync::mpsc,
    thread,
    time::Duration,
};

use dispatch2::DispatchQueue;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol},
    sel,
};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSBox, NSButton,
    NSEvent, NSEventType, NSFont, NSScreen, NSScrollView, NSSecureTextField, NSTextField, NSTextView, NSView,
    NSWindow, NSWindowStyleMask,
};
use objc2_foundation::{NSPoint, NSRect, NSSize, NSString};

/// Argumen untuk proses yang hanya menampilkan jendelanya.
pub const SHOW_ONLY: &str = "jendela";
/// Argumen kedua: jendelanya di belakang, dan fokusnya tidak diambil.
pub const QUIET: &str = "diam";

pub const FORM: &str = "Formulir";
pub const ARCHIVE: &str = "Arsip";
pub const BOARD: &str = "Papan";
pub const SAVE: &str = "Simpan";
pub const PRINT: &str = "Cetak";
pub const NOTE: &str = "Catatan pesanan";
pub const CARD: &str = "Kartu stok";
pub const DONE: &str = "Selesai";
/// Penanda kontrol yang sama di formulir dan arsip.
pub const NAME_ID: &str = "nama";
pub const STATUS_ID: &str = "status";
pub const SAVE_ID: &str = "simpan";
/// Hanya di formulir.
pub const NOTE_ID: &str = "catatan";

const WIDTH: f64 = 460.;
const GAP: f64 = 20.;
const FORM_HEIGHT: f64 = 560.;
const SIDE_HEIGHT: f64 = 250.;

#[derive(Default)]
struct Diary {
    /// Jendela yang menjadi depan, tombol yang bekerja, dan kartu yang dipindahkan, menurut urutannya.
    events: RefCell<Vec<String>>,
    /// Klik dan ketukan yang sampai ke jendelanya, juga yang tidak mengenai apa pun.
    clicks: Cell<usize>,
    keys: Cell<usize>,
    windows: RefCell<Vec<Retained<Pane>>>,
    presser: RefCell<Option<Retained<Presser>>>,
}

thread_local! {
    static DIARY: Diary = Diary::default();
}

fn note(event: String) {
    DIARY.with(|diary| diary.events.borrow_mut().push(event));
}

define_class!(
    // SAFETY: NSWindow boleh diturunkan, dan kelas ini tidak menimpa `dealloc`.
    #[unsafe(super(NSWindow))]
    #[thread_kind = MainThreadOnly]
    struct Pane;

    // SAFETY: NSObjectProtocol tidak punya syarat tambahan.
    unsafe impl NSObjectProtocol for Pane {}

    impl Pane {
        #[unsafe(method(becomeKeyWindow))]
        fn become_key(&self) {
            // SAFETY: metode induknya tidak menerima argumen.
            #[expect(unsafe_code)]
            let () = unsafe { msg_send![super(self), becomeKeyWindow] };
            note(format!("depan {}", self.title()));
        }

        #[unsafe(method(sendEvent:))]
        fn send(&self, event: &NSEvent) {
            let kind = event.r#type();
            DIARY.with(|diary| {
                if kind == NSEventType::LeftMouseDown {
                    diary.clicks.set(diary.clicks.get() + 1);
                } else if kind == NSEventType::KeyDown {
                    diary.keys.set(diary.keys.get() + 1);
                }
            });
            // SAFETY: kejadiannya diteruskan apa adanya ke metode induknya.
            #[expect(unsafe_code)]
            let () = unsafe { msg_send![super(self), sendEvent: event] };
        }
    }
);

define_class!(
    // SAFETY: NSObject tidak punya syarat turunan, dan kelas ini tidak menimpa `dealloc`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    struct Presser;

    // SAFETY: NSObjectProtocol tidak punya syarat tambahan.
    unsafe impl NSObjectProtocol for Presser {}

    impl Presser {
        #[unsafe(method(press:))]
        fn press(&self, button: &NSButton) {
            let window = button.window().expect("tombolnya ada di sebuah jendela");
            let (window, name) = (window.title().to_string(), button.title().to_string());
            let event = format!("klik {window}/{name}");
            note(event.clone());
            let times = DIARY.with(|diary| diary.events.borrow().iter().filter(|old| **old == event).count());
            let done = if name == SAVE { "Tersimpan" } else { "Tercetak" };
            find(&window, STATUS_ID)
                .and_then(|status| status.downcast::<NSTextField>().ok())
                .expect("status ada di jendela yang sama")
                .setStringValue(&NSString::from_str(&format!("{done} {times} kali")));
        }
    }
);

struct Held {
    label: Retained<NSTextField>,
    /// Letak asalnya, dan jarak penunjuk dari sudutnya selama dipegang.
    home: NSPoint,
    grip: Cell<Option<NSPoint>>,
}

define_class!(
    // SAFETY: NSView boleh diturunkan, dan kelas ini tidak menimpa `dealloc`.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Held]
    struct Card;

    // SAFETY: NSObjectProtocol tidak punya syarat tambahan.
    unsafe impl NSObjectProtocol for Card {}

    impl Card {
        /// Tulisannya tidak menerima kliknya sendiri.
        #[unsafe(method_id(hitTest:))]
        fn hit(&self, at: NSPoint) -> Option<Retained<NSView>> {
            let frame = self.frame();
            let is_inside = (0. ..frame.size.width).contains(&(at.x - frame.origin.x))
                && (0. ..frame.size.height).contains(&(at.y - frame.origin.y));
            is_inside.then(|| self.retain_as_view())
        }

        #[unsafe(method(mouseDown:))]
        fn lift(&self, event: &NSEvent) {
            let (at, from) = (event.locationInWindow(), self.frame().origin);
            self.ivars().grip.set(Some(NSPoint::new(at.x - from.x, at.y - from.y)));
            note(format!("angkat {CARD}"));
        }

        #[unsafe(method(mouseDragged:))]
        fn carry(&self, event: &NSEvent) {
            if let Some(grip) = self.ivars().grip.get() {
                let at = event.locationInWindow();
                self.setFrameOrigin(NSPoint::new(at.x - grip.x, at.y - grip.y));
            }
        }

        #[unsafe(method(mouseUp:))]
        fn drop(&self, event: &NSEvent) {
            self.ivars().grip.set(None);
            // Kolom tujuannya separuh kanan jendelanya.
            if event.locationInWindow().x > WIDTH / 2. {
                note(format!("taruh {CARD} di {DONE}"));
            } else {
                self.setFrameOrigin(self.ivars().home);
                note(format!("kembalikan {CARD}"));
            }
        }
    }
);

impl Card {
    fn retain_as_view(&self) -> Retained<NSView> {
        use objc2::Message;
        let view: &NSView = self;
        view.retain()
    }
}

fn on_main<T: Send + 'static>(ask: impl FnOnce(MainThreadMarker) -> T + Send + 'static) -> T {
    // Program yang baru dibuka bisa lama menampilkan jendela pertamanya di mesin yang sibuk.
    on_main_within(Duration::from_secs(30), ask)
}

/// Mengerjakannya di thread utama, tempat macOS melayani aplikasi lain yang bertanya lewat aksesibilitas.
pub fn on_main_within<T: Send + 'static>(
    patience: Duration,
    ask: impl FnOnce(MainThreadMarker) -> T + Send + 'static,
) -> T {
    if let Some(mtm) = MainThreadMarker::new() {
        return ask(mtm);
    }
    let (sender, answer) = mpsc::channel();
    DispatchQueue::main().exec_async(move || {
        let mtm = MainThreadMarker::new().expect("antrean utama berjalan di thread utama");
        sender.send(ask(mtm)).expect("masih ditunggu");
    });
    answer.recv_timeout(patience).expect("thread utama menjawab")
}

/// Jendela yang masih terbuka dengan judul itu. Yang dibuka lebih dulu lebih dulu.
fn window(title: &str) -> Option<Retained<Pane>> {
    DIARY.with(|diary| {
        let windows = diary.windows.borrow();
        windows.iter().find(|window| window.isVisible() && window.title().to_string() == title).cloned()
    })
}

fn find(title: &str, id: &str) -> Option<Retained<NSView>> {
    let views = window(title)?.contentView()?.subviews();
    views.iter().find(|view| {
        let is_it = |view: &NSView| view.accessibilityIdentifier().is_some_and(|own| own.to_string() == id);
        is_it(view)
            || view
                .downcast_ref::<NSScrollView>()
                .and_then(NSScrollView::documentView)
                .is_some_and(|page| is_it(&page))
    })
}

fn button(title: &str, name: &str) -> Retained<NSButton> {
    let views = window(title).expect("jendelanya terbuka").contentView().unwrap().subviews();
    let mut buttons = views.iter().filter_map(|view| view.downcast::<NSButton>().ok());
    buttons.find(|button| button.title().to_string() == name).expect("tombolnya ada")
}

/// `top` dihitung dari atas jendelanya.
fn frame(parent: &NSView, x: f64, top: f64, width: f64, height: f64) -> NSRect {
    let whole = parent.bounds().size.height;
    NSRect::new(NSPoint::new(x, whole - top - height), NSSize::new(width, height))
}

fn write(parent: &NSView, text: &str, frame: NSRect) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), parent.mtm());
    label.setFrame(frame);
    label.setFont(Some(&NSFont::systemFontOfSize(17.)));
    parent.addSubview(&label);
    label
}

fn open(mtm: MainThreadMarker, title: &str, area: NSRect) -> Retained<Pane> {
    // SAFETY: jendela dibuat di thread utama, dan kelas turunannya tidak punya ivar.
    #[expect(unsafe_code)]
    let window: Retained<Pane> = unsafe {
        msg_send![
            super(Pane::alloc(mtm).set_ivars(())),
            initWithContentRect: area,
            styleMask: NSWindowStyleMask::Titled,
            backing: NSBackingStoreType::Buffered,
            defer: false,
        ]
    };
    // SAFETY: jendelanya tetap dimiliki `Diary` sesudah ditutup, jadi AppKit tidak boleh melepasnya.
    #[expect(unsafe_code)]
    unsafe {
        window.setReleasedWhenClosed(false);
    }
    window.setTitle(&NSString::from_str(title));
    window
}

fn fill(window: &Pane) {
    let content = window.contentView().unwrap();
    let mtm = content.mtm();
    write(&content, "Nama pemesan", frame(&content, 20., 16., 200., 24.));
    let name = NSTextField::new(mtm);
    name.setFont(Some(&NSFont::systemFontOfSize(17.)));
    name.setFrame(frame(&content, 20., 46., WIDTH - 40., 30.));
    name.setAccessibilityIdentifier(Some(&NSString::from_str(NAME_ID)));
    content.addSubview(&name);
    let presser = DIARY.with(|diary| {
        let mut presser = diary.presser.borrow_mut();
        presser
            .get_or_insert_with(|| {
                // SAFETY: `init` milik NSObject, dan kelas ini tidak punya ivar.
                #[expect(unsafe_code)]
                unsafe {
                    msg_send![super(Presser::alloc(mtm).set_ivars(())), init]
                }
            })
            .clone()
    });
    for (at, name) in [SAVE, PRINT].into_iter().enumerate() {
        // SAFETY: selector-nya ada pada `presser`, yang dimiliki `Diary` selama proses ini berjalan.
        #[expect(unsafe_code)]
        let button = unsafe {
            let title = NSString::from_str(name);
            NSButton::buttonWithTitle_target_action(&title, Some(&presser), Some(sel!(press:)), mtm)
        };
        button.setFont(Some(&NSFont::systemFontOfSize(17.)));
        button.setFrame(frame(&content, 20. + at as f64 * 220., 96., 200., 40.));
        if name == SAVE {
            button.setAccessibilityIdentifier(Some(&NSString::from_str(SAVE_ID)));
        }
        content.addSubview(&button);
    }
    let status = write(&content, "Belum disimpan", frame(&content, 20., 152., WIDTH - 40., 24.));
    status.setAccessibilityIdentifier(Some(&NSString::from_str(STATUS_ID)));
}

fn fill_note(window: &Pane) {
    let content = window.contentView().unwrap();
    write(&content, NOTE, frame(&content, 20., 196., 300., 24.));
    let area = frame(&content, 20., 226., WIDTH - 40., FORM_HEIGHT - 246.);
    let scroll = NSScrollView::new(content.mtm());
    scroll.setFrame(area);
    scroll.setHasVerticalScroller(true);
    let page =
        NSTextView::initWithFrame(NSTextView::alloc(content.mtm()), NSRect::new(NSPoint::ZERO, area.size));
    page.setFont(Some(&NSFont::systemFontOfSize(15.)));
    page.setAccessibilityIdentifier(Some(&NSString::from_str(NOTE_ID)));
    // Yang diuji adalah yang dikirim, jadi aplikasinya tidak boleh mengubahnya sendiri.
    page.setAutomaticQuoteSubstitutionEnabled(false);
    page.setAutomaticDashSubstitutionEnabled(false);
    page.setAutomaticTextReplacementEnabled(false);
    page.setAutomaticSpellingCorrectionEnabled(false);
    scroll.setDocumentView(Some(&page));
    content.addSubview(&scroll);
}

fn fill_board(window: &Pane) {
    let content = window.contentView().unwrap();
    let mtm = content.mtm();
    write(&content, "Berjalan", frame(&content, 24., 16., 160., 24.));
    write(&content, DONE, frame(&content, WIDTH / 2. + 60., 16., 160., 24.));
    let line = NSBox::new(mtm);
    line.setFrame(frame(&content, WIDTH / 2., 10., 1., SIDE_HEIGHT - 20.));
    content.addSubview(&line);
    let area = frame(&content, 24., 110., 170., 44.);
    let label = NSTextField::labelWithString(&NSString::from_str(CARD), mtm);
    label.setFont(Some(&NSFont::systemFontOfSize(17.)));
    label.setFrame(NSRect::new(NSPoint::new(12., 10.), NSSize::new(146., 24.)));
    let held = Held { label, home: area.origin, grip: Cell::new(None) };
    // SAFETY: `initWithFrame:` milik NSView dan ivar-nya sudah diisi.
    #[expect(unsafe_code)]
    let card: Retained<Card> =
        unsafe { msg_send![super(Card::alloc(mtm).set_ivars(held)), initWithFrame: area] };
    card.addSubview(&card.ivars().label);
    content.addSubview(&card);
}

/// Menutup yang lama, lalu menampilkan ketiganya seperti baru.
fn start(mtm: MainThreadMarker) {
    let old = DIARY.with(|diary| diary.windows.take());
    old.iter().for_each(|window| window.close());
    let room = NSScreen::mainScreen(mtm).expect("ada layarnya").visibleFrame();
    let top = room.origin.y + room.size.height - 40.;
    let area = |x: f64, from_top: f64, height: f64| {
        NSRect::new(
            NSPoint::new(room.origin.x + GAP + x, top - from_top - height),
            NSSize::new(WIDTH, height),
        )
    };
    let archive = open(mtm, ARCHIVE, area(WIDTH + GAP, 0., SIDE_HEIGHT));
    fill(&archive);
    let board = open(mtm, BOARD, area(WIDTH + GAP, SIDE_HEIGHT + 50., SIDE_HEIGHT));
    fill_board(&board);
    let form = open(mtm, FORM, area(0., 0., FORM_HEIGHT));
    fill(&form);
    fill_note(&form);
    let windows = vec![archive, board, form.clone()];
    for window in &windows {
        if is_quiet() { window.orderBack(None) } else { window.orderFront(None) }
    }
    DIARY.with(|diary| diary.windows.replace(windows));
    if !is_quiet() {
        NSApplication::sharedApplication(mtm).activate();
        form.makeKeyAndOrderFront(None);
        form.makeFirstResponder(find(FORM, NAME_ID).as_deref().map(|view| &**view));
    }
}

/// Hanya mesin yang tidak dipakai orang yang boleh kehilangan fokusnya.
pub fn may_take_over() -> bool {
    env::var("COSMUS_UJI_KLIK").is_ok_and(|value| value == "1")
}

fn is_quiet() -> bool {
    !may_take_over() || env::args().nth(2).is_some_and(|word| word == QUIET)
}

/// Isi satu kolom. Baris barunya ditulis sebagai `\n`, karena jawabannya selalu satu baris.
fn content_of(title: &str, id: &str) -> String {
    let view = find(title, id).expect("kolomnya ada");
    let text = match view.downcast::<NSScrollView>() {
        Ok(scroll) => {
            let page = scroll.documentView().and_then(|page| page.downcast::<NSTextView>().ok());
            page.expect("isinya kolom tulisan").string()
        }
        Err(view) => view.downcast::<NSTextField>().expect("isinya satu baris").stringValue(),
    };
    in_one_line(&text.to_string())
}

pub fn in_one_line(text: &str) -> String {
    text.replace('\\', "\\\\").replace('\n', "\\n")
}

fn change(mtm: MainThreadMarker, what: &str) {
    match what {
        "ganti-nama" => button(FORM, SAVE).setTitle(&NSString::from_str(PRINT)),
        "tukar-tempat" => {
            let (save, print) = (button(FORM, SAVE), button(FORM, PRINT));
            let old = save.frame();
            save.setFrame(print.frame());
            print.setFrame(old);
        }
        "kembaran" => {
            let form = window(FORM).expect("jendelanya terbuka");
            let twin = open(mtm, FORM, form.contentRectForFrameRect(form.frame()));
            fill(&twin);
            twin.orderBack(None);
            DIARY.with(|diary| diary.windows.borrow_mut().push(twin));
        }
        "tutup" => window(FORM).expect("jendelanya terbuka").close(),
        "rahasia" => {
            let name = find(FORM, NAME_ID).expect("kolomnya ada");
            let secret = NSSecureTextField::new(mtm);
            secret.setFrame(name.frame());
            secret.setAccessibilityIdentifier(Some(&NSString::from_str(NAME_ID)));
            name.removeFromSuperview();
            window(FORM).expect("jendelanya terbuka").contentView().unwrap().addSubview(&secret);
        }
        "pindah-fokus" => {
            let name = find(FORM, NAME_ID).expect("kolomnya ada");
            window(FORM).expect("jendelanya terbuka").makeFirstResponder(Some(&name));
        }
        other => panic!("perintah tidak dikenal: {other}"),
    }
}

/// `mulai` menampilkan semuanya seperti baru, dan `lupakan` mengosongkan catatannya. `jurnal`, `masukan`, `depan`, dan
/// `isi <jendela> <kolom>` menjawab yang benar-benar terjadi. Selain itu, jendelanya diubah menurut [`change`].
pub fn answer(question: &str) -> String {
    let words: Vec<_> = question.split(' ').map(ToOwned::to_owned).collect();
    match &*words[0] {
        "mulai" => on_main(start),
        "lupakan" => on_main(|_| {
            DIARY.with(|diary| {
                diary.events.take();
                diary.clicks.set(0);
                diary.keys.set(0);
            });
        }),
        "jurnal" => return on_main(|_| DIARY.with(|diary| diary.events.borrow().join(" | "))),
        "masukan" => {
            return on_main(|_| {
                DIARY.with(|diary| format!("{} klik, {} ketukan", diary.clicks.get(), diary.keys.get()))
            });
        }
        "depan" => {
            return on_main(|mtm| {
                let front = NSApplication::sharedApplication(mtm).keyWindow();
                front.map(|window| window.title().to_string()).unwrap_or_default()
            });
        }
        "isi" => return on_main(move |_| content_of(&words[1], &words[2])),
        _ => {
            let what = question.to_owned();
            on_main(move |mtm| change(mtm, &what));
        }
    }
    "siap".to_owned()
}

/// Menampilkan jendelanya, lalu menjalankan `work` di belakangnya. Dengan argumen [`SHOW_ONLY`] ia hanya menjawab yang
/// menyuruhnya.
pub fn run(work: fn()) {
    let mtm = MainThreadMarker::new().expect("jendelanya dibuat di thread utama");
    let ns_app = NSApplication::sharedApplication(mtm);
    let policy = if is_quiet() {
        NSApplicationActivationPolicy::Accessory
    } else {
        NSApplicationActivationPolicy::Regular
    };
    ns_app.setActivationPolicy(policy);
    let is_shown_only = env::args().nth(1).is_some_and(|word| word == SHOW_ONLY);
    thread::spawn(move || {
        // `run` di bawah tidak pernah selesai sendiri, jadi panik di sini harus mengakhiri prosesnya.
        if catch_unwind(if is_shown_only { serve } else { work }).is_err() {
            process::exit(101);
        }
    });
    ns_app.run();
}

fn serve() {
    for question in stdin().lines() {
        println!("{}", answer(&question.expect("perintahnya terbaca")));
    }
    // Yang menyuruhnya sudah selesai.
    process::exit(0);
}
