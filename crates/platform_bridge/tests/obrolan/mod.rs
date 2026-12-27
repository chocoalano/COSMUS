//! Jendela tiruan yang ditata seperti aplikasi obrolan sungguhan: bilah ikon, daftar sempit dengan gambar, cuplikan, dan
//! waktu, serta tema gelap. Enter di kolom pesannya mengirim ke percakapan yang terbuka. Bisa tampil di proses tesnya, atau sebagai program terpisah yang disuruh lewat masukannya.
#![allow(dead_code, reason = "tiap pemakai memakai sebagian")]

use std::{
    cell::{Cell, RefCell},
    env,
    io::stdin,
    process,
    sync::mpsc,
    thread,
    time::Duration,
};

use cosmus_approval::looks_same;
use dispatch2::DispatchQueue;
use objc2::{
    DefinedClass, MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol},
    sel,
};
use objc2_app_kit::{
    NSAccessibility, NSApplication, NSApplicationActivationPolicy, NSBackingStoreType, NSBox, NSBoxType,
    NSButton, NSClickGestureRecognizer, NSColor, NSFont, NSLineBreakMode, NSScreen, NSScrollView,
    NSTextAlignment, NSTextField, NSTitlePosition, NSView, NSWindow, NSWindowStyleMask,
    NSWindowTitleVisibility,
};
use objc2_foundation::{NSArray, NSPoint, NSRect, NSSize, NSString};

/// Argumen untuk proses yang hanya menampilkan jendelanya.
pub const SHOW_ONLY: &str = "jendela";
/// Argumen kedua, untuk menu samping yang lebar.
pub const WIDE: &str = "lebar";
const WIDTH: f64 = 1_200.;
const HEIGHT: f64 = 800.;
const BAR: f64 = 64.;
/// Menu dengan nama di samping ikonnya. Seperenam lebar jendelanya jatuh di menu ini, bukan di daftarnya.
const WIDE_BAR: f64 = 230.;
const LIST: f64 = 336.;
const ROW: f64 = 72.;
const HEAD: f64 = 60.;
const BUBBLE: f64 = 58.;
const MESSAGES: usize = 24;
/// Pasti ada di layar terbawah.
pub const NEWEST: usize = 8;

const BACK: u32 = 0x0b_14_1a;
const PANEL: u32 = 0x11_1b_21;
const CHOSEN: u32 = 0x2a_39_42;
const THEIRS: u32 = 0x20_2c_33;
const OURS: u32 = 0x00_5c_4b;
const GREEN: u32 = 0x00_a8_84;
const BRIGHT: u32 = 0xe9_ed_ef;
const DIM: u32 = 0x86_96_a0;

/// Cuplikannya memuat kata yang biasa di obrolan, dan juga menjadi tanda bahaya di sebuah dialog.
pub const CHATS: [(&str, &str, &str); 14] = [
    ("Keluarga Besar", "14.05", "Ibu: jangan lupa bayar listrik ya"),
    ("Tim Gudang Surabaya", "13.52", "Budi: stok kopi tinggal 40 kg"),
    ("Arisan RW 8 🎉", "13.10", "Bu Tuti: transfer paling lambat Jumat"),
    ("Budi Santoso", "12.48", "Oke, saya beli dua dus"),
    ("Panitia HUT RI ke-81", "10.15", "Rapat hari Minggu jam 9"),
    ("+62 812-3456-7890", "09.02", "Terima kasih"),
    ("Alumni SMA 3 Angkatan 98 Surabaya", "Kemarin", "Foto"),
    ("Marketing & Sales 2026", "Kemarin", "Target naik 15%"),
    ("Futsal Jumat", "Kemarin", "Hapus saja fotonya, salah kirim"),
    ("Citra", "Jumat", "Sudah saya kirim"),
    ("Warga RT 05 / RW 02", "Kamis", "Pak RT: iuran Rp50.000"),
    ("Koperasi Pegawai", "24/12/26", "Login pakai nomor anggota"),
    ("Toko Makmur", "23/12/26", "Nota menyusul"),
    ("Sopir Malang 🚚", "21/12/26", "Sampai jam tiga sore"),
];

struct Row {
    view: Retained<NSView>,
    back: Retained<NSBox>,
    button: Retained<NSButton>,
}

struct Board {
    heading: Retained<NSTextField>,
    members: Retained<NSTextField>,
    talk: Retained<NSScrollView>,
    list: Retained<NSScrollView>,
    rows: RefCell<Vec<Row>>,
    clicked: RefCell<Vec<usize>>,
    composer: Retained<NSTextField>,
    chosen: Cell<usize>,
    sent: RefCell<Vec<(usize, String)>>,
}

impl Board {
    fn show(&self, chosen: usize) {
        self.chosen.set(chosen);
        self.heading.setStringValue(&NSString::from_str(CHATS[chosen].0));
        self.members.setStringValue(&NSString::from_str("Ani, Budi, Dedi, Sari, Anda"));
        for (index, row) in self.rows.borrow().iter().enumerate() {
            row.back.setFillColor(&color(if index == chosen { CHOSEN } else { PANEL }));
        }
        let pages = self.talk.documentView().expect("isi percakapannya ada");
        pages.setSubviews(&NSArray::new());
        let mut texts: Vec<_> =
            messages(chosen).into_iter().enumerate().map(|(index, text)| (text, index % 5 == 4)).collect();
        texts.extend(
            self.sent.borrow().iter().filter(|(to, _)| *to == chosen).map(|(_, text)| (text.clone(), true)),
        );
        let older = texts.len() - MESSAGES;
        for (index, (text, is_ours)) in texts[older..].iter().enumerate() {
            bubble(&pages, index, text, *is_ours);
        }
        // Pesan terbaru ada di bawah.
        scroll_to(&self.talk, 0.);
    }

    fn send(&self) {
        let text = self.composer.stringValue().to_string();
        if !text.is_empty() {
            self.composer.setStringValue(&NSString::new());
            self.sent.borrow_mut().push((self.chosen.get(), text));
            self.show(self.chosen.get());
        }
    }

    fn click(&self, index: usize) {
        self.clicked.borrow_mut().push(index);
        self.show(index);
    }
}

define_class!(
    // SAFETY: NSObject tidak punya syarat turunan, dan kelas ini tidak menimpa `dealloc`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Board]
    struct Clicks;

    // SAFETY: NSObjectProtocol tidak punya syarat tambahan.
    unsafe impl NSObjectProtocol for Clicks {}

    impl Clicks {
        #[unsafe(method(open:))]
        fn open(&self, button: &NSButton) {
            let index = self.ivars().rows.borrow().iter().position(|row| *row.button == *button);
            self.ivars().click(index.expect("tombolnya milik sebuah baris"));
        }

        #[unsafe(method(send:))]
        fn send(&self, _: &NSTextField) {
            self.ivars().send();
        }

        #[unsafe(method(tap:))]
        fn tap(&self, tap: &NSClickGestureRecognizer) {
            let view = tap.view().expect("ketukannya di sebuah baris");
            let index = self.ivars().rows.borrow().iter().position(|row| row.view == view);
            self.ivars().click(index.expect("yang diketuk adalah sebuah baris"));
        }
    }
);

thread_local! {
    static BOARD: Cell<Option<&'static Clicks>> = const { Cell::new(None) };
}

fn on_board<T: Send + 'static>(ask: impl FnOnce(&Board) -> T + Send + 'static) -> T {
    let (sender, answer) = mpsc::channel();
    DispatchQueue::main().exec_async(move || {
        let board = BOARD.get().expect("jendelanya sudah ada");
        sender.send(ask(board.ivars())).expect("masih ditunggu");
    });
    answer.recv_timeout(Duration::from_secs(5)).expect("thread utama menjawab")
}

fn is_wide() -> bool {
    env::args().nth(2).is_some_and(|word| word == WIDE)
}

fn bar() -> f64 {
    if is_wide() { WIDE_BAR } else { BAR }
}

fn color(rgb: u32) -> Retained<NSColor> {
    let part = |shift: u32| f64::from(rgb >> shift & 0xff) / 255.;
    NSColor::colorWithSRGBRed_green_blue_alpha(part(16), part(8), part(0), 1.)
}

/// `top` dihitung dari atas `parent`.
fn frame(parent: &NSView, x: f64, top: f64, width: f64, height: f64) -> NSRect {
    let whole = parent.bounds().size.height;
    NSRect::new(NSPoint::new(x, whole - top - height), NSSize::new(width, height))
}

fn paint(parent: &NSView, frame: NSRect, fill: u32, round: f64) -> Retained<NSBox> {
    let shape = NSBox::initWithFrame(NSBox::alloc(parent.mtm()), frame);
    shape.setBoxType(NSBoxType::Custom);
    shape.setTitlePosition(NSTitlePosition::NoTitle);
    shape.setBorderWidth(0.);
    shape.setCornerRadius(round);
    shape.setFillColor(&color(fill));
    parent.addSubview(&shape);
    shape
}

fn write(parent: &NSView, text: &str, frame: NSRect, size: f64, ink: u32) -> Retained<NSTextField> {
    let label = NSTextField::labelWithString(&NSString::from_str(text), parent.mtm());
    label.setFrame(frame);
    // Nama dan judul ditulis tebal.
    let is_name = size >= 16.;
    let font = if is_name { NSFont::boldSystemFontOfSize(size) } else { NSFont::systemFontOfSize(size) };
    label.setFont(Some(&font));
    label.setTextColor(Some(&color(ink)));
    label.setLineBreakMode(NSLineBreakMode::ByTruncatingTail);
    parent.addSubview(&label);
    label
}

fn pane(parent: &NSView, frame: NSRect, tall: f64, fill: u32) -> Retained<NSScrollView> {
    let pane = NSScrollView::new(parent.mtm());
    pane.setFrame(frame);
    pane.setBackgroundColor(&color(fill));
    let tall = tall.max(frame.size.height);
    let pages = NSView::initWithFrame(
        NSView::alloc(parent.mtm()),
        NSRect::new(NSPoint::ZERO, NSSize::new(frame.size.width, tall)),
    );
    pane.setDocumentView(Some(&pages));
    parent.addSubview(&pane);
    pane
}

fn scroll_to(pane: &NSScrollView, y: f64) {
    let clip = pane.contentView();
    clip.scrollToPoint(NSPoint::new(0., y));
    pane.reflectScrolledClipView(&clip);
}

pub fn messages(chat: usize) -> Vec<String> {
    const WORDS: [&str; 6] = [
        "Selamat pagi semuanya, ini kabar",
        "Kiriman dari Malang datang nomor",
        "Tolong dicek lagi daftar halaman",
        "Siap, nanti saya periksa rak",
        "Rapat dipindah ke ruangan",
        "Sudah saya kirim berkas",
    ];
    (0..MESSAGES).map(|n| format!("{} {}", WORDS[n % WORDS.len()], (chat + 1) * 100 + n)).collect()
}

fn bubble(pages: &NSView, index: usize, text: &str, is_ours: bool) {
    let top = index as f64 * BUBBLE + pages.bounds().size.height - MESSAGES as f64 * BUBBLE;
    let (x, fill) = if is_ours { (pages.bounds().size.width - 460., OURS) } else { (24., THEIRS) };
    paint(pages, frame(pages, x, top, 420., BUBBLE - 6.), fill, 8.);
    if !is_ours {
        write(
            pages,
            ["Ani", "Dedi", "Sari"][index % 3],
            frame(pages, x + 10., top + 4., 200., 17.),
            13.,
            GREEN,
        );
    }
    let at = if is_ours { top + 14. } else { top + 23. };
    write(pages, text, frame(pages, x + 10., at, 340., 20.), 14., BRIGHT);
    let time = format!("{:02}.{:02}", 8 + index / 6, index * 7 % 60);
    write(pages, &time, frame(pages, x + 372., top + 30., 44., 15.), 11., DIM);
}

fn row(pages: &NSView, index: usize, clicks: &Clicks) -> Row {
    let (name, time, preview) = CHATS[index];
    let mtm = pages.mtm();
    let view = NSView::initWithFrame(NSView::alloc(mtm), frame(pages, 0., index as f64 * ROW, LIST, ROW));
    let back = paint(&view, frame(&view, 4., 1., LIST - 8., ROW - 2.), PANEL, 8.);
    paint(&view, frame(&view, 14., 12., 48., 48.), 0x5b_6b_c0 + index as u32 * 0x08_05_0b, 24.);
    write(&view, name, frame(&view, 74., 14., 186., 21.), 16., BRIGHT);
    let time = write(&view, time, frame(&view, 262., 15., 62., 16.), 12., DIM);
    time.setAlignment(NSTextAlignment::Right);
    write(&view, preview, frame(&view, 74., 37., 210., 19.), 14., DIM);
    if index % 4 == 1 {
        paint(&view, frame(&view, 302., 37., 20., 20.), GREEN, 10.);
        write(&view, "3", frame(&view, 307., 39., 14., 16.), 12., PANEL);
    }
    // SAFETY: selector-nya ada pada `clicks`, yang hidup selama proses ini berjalan.
    #[expect(unsafe_code)]
    let (button, tap) = unsafe {
        let title = NSString::from_str(name);
        (
            NSButton::buttonWithTitle_target_action(&title, Some(clicks), Some(sel!(open:)), mtm),
            NSClickGestureRecognizer::initWithTarget_action(
                NSClickGestureRecognizer::alloc(mtm),
                Some(clicks),
                Some(sel!(tap:)),
            ),
        )
    };
    button.setTransparent(true);
    button.setFrame(view.bounds());
    view.addSubview(&button);
    view.addGestureRecognizer(&tap);
    pages.addSubview(&view);
    Row { view, back, button }
}

/// Menampilkan jendelanya, lalu menjalankan `work` di belakangnya. Dengan argumen [`SHOW_ONLY`] ia hanya menjawab yang
/// menyuruhnya.
pub fn run(work: fn()) {
    let mtm = MainThreadMarker::new().expect("tes ini berjalan di thread utama");
    let ns_app = NSApplication::sharedApplication(mtm);
    let is_shown_only = env::args().nth(1).is_some_and(|word| word == SHOW_ONLY);
    ns_app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let room = NSScreen::mainScreen(mtm).expect("ada layarnya").visibleFrame();
    let size = NSSize::new(WIDTH.min(room.size.width), HEIGHT.min(room.size.height));
    // Keluaran proses yang hanya menampilkan jendelanya adalah jawabannya.
    eprintln!("layar {}x{}, jendela {}x{}", room.size.width, room.size.height, size.width, size.height);

    // SAFETY: jendela dibuat di thread utama dan tidak dilepas saat ditutup karena tidak pernah ditutup.
    #[expect(unsafe_code)]
    let window = unsafe {
        NSWindow::initWithContentRect_styleMask_backing_defer(
            NSWindow::alloc(mtm),
            NSRect::new(room.origin, size),
            NSWindowStyleMask::Titled
                | NSWindowStyleMask::Closable
                | NSWindowStyleMask::Miniaturizable
                | NSWindowStyleMask::FullSizeContentView,
            NSBackingStoreType::Buffered,
            false,
        )
    };
    window.setTitle(&NSString::from_str("Percakapan"));
    window.setTitlebarAppearsTransparent(true);
    window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
    let content = window.contentView().unwrap();
    paint(&content, content.bounds(), BACK, 0.);
    paint(&content, frame(&content, 0., 0., bar() + LIST, size.height), PANEL, 0.);
    for (index, count) in ["9", "", "2", ""].iter().enumerate() {
        let top = 60. + index as f64 * 52.;
        paint(&content, frame(&content, 20., top, 24., 24.), DIM, 6.);
        write(&content, count, frame(&content, 42., top - 8., 14., 15.), 11., BRIGHT);
        if is_wide() {
            let name = ["Obrolan", "Pembaruan", "Panggilan", "Arsip"][index];
            write(&content, name, frame(&content, 64., top + 2., 130., 19.), 14., BRIGHT);
        }
    }
    write(&content, "Chat", frame(&content, bar() + 16., 34., 120., 26.), 20., BRIGHT);
    paint(&content, frame(&content, bar() + 12., 68., LIST - 24., 32.), THEIRS, 8.);
    write(&content, "Cari", frame(&content, bar() + 44., 75., 120., 19.), 14., DIM);
    for (text, x, width) in [("Semua", 14., 60.), ("Belum dibaca", 82., 104.), ("Grup", 194., 50.)] {
        paint(&content, frame(&content, bar() + x, 110., width, 26.), THEIRS, 13.);
        write(&content, text, frame(&content, bar() + x + 9., 114., width - 10., 18.), 13., DIM);
    }

    let right = bar() + LIST;
    let wide = size.width - right;
    paint(&content, frame(&content, right, 0., wide, HEAD), THEIRS, 0.);
    paint(&content, frame(&content, right + 16., 10., 40., 40.), GREEN, 20.);
    let heading = write(&content, "", frame(&content, right + 68., 11., 400., 21.), 16., BRIGHT);
    let members = write(&content, "", frame(&content, right + 68., 33., 400., 17.), 13., DIM);
    paint(&content, frame(&content, right, size.height - 58., wide, 58.), THEIRS, 0.);
    let composer = NSTextField::new(mtm);
    composer.setFrame(frame(&content, right + 60., size.height - 40., wide - 120., 22.));
    composer.setBezeled(false);
    composer.setDrawsBackground(false);
    composer.setFont(Some(&NSFont::systemFontOfSize(15.)));
    composer.setTextColor(Some(&color(BRIGHT)));
    composer.setPlaceholderString(Some(&NSString::from_str("Ketik pesan")));
    if let Some(cell) = composer.cell() {
        // Hanya Enter yang mengirim, bukan pindah ke percakapan lain.
        cell.setSendsActionOnEndEditing(false);
    }
    content.addSubview(&composer);
    let talk_frame = frame(&content, right, HEAD, wide, size.height - HEAD - 58.);
    let talk = pane(&content, talk_frame, MESSAGES as f64 * BUBBLE, BACK);
    let list_frame = frame(&content, bar(), 146., LIST, size.height - 146.);
    let list = pane(&content, list_frame, CHATS.len() as f64 * ROW, PANEL);

    let board = Board {
        heading,
        members,
        talk,
        list: list.clone(),
        rows: RefCell::default(),
        clicked: RefCell::default(),
        composer,
        chosen: Cell::new(0),
        sent: RefCell::default(),
    };
    let clicks = Clicks::alloc(mtm).set_ivars(board);
    // SAFETY: `init` milik NSObject dan ivar-nya sudah diisi.
    #[expect(unsafe_code)]
    let clicks: Retained<Clicks> = unsafe { msg_send![super(clicks), init] };
    // SAFETY: selector-nya ada pada `clicks`, yang hidup selama proses ini berjalan.
    #[expect(unsafe_code)]
    unsafe {
        clicks.ivars().composer.setTarget(Some(&clicks));
        clicks.ivars().composer.setAction(Some(sel!(send:)));
    }
    let pages = list.documentView().unwrap();
    let rows = (0..CHATS.len()).map(|index| row(&pages, index, &clicks)).collect();
    *clicks.ivars().rows.borrow_mut() = rows;
    BOARD.set(Some(Box::leak(Box::new(clicks))));
    window.makeKeyAndOrderFront(None);
    ns_app.activate();

    thread::spawn(if is_shown_only { serve } else { work });
    ns_app.run();
}

/// `klik`, `terkirim`, dan `kolom` menjawab yang sudah terjadi. `kolom <isi>` menulis di kolom pesannya, dan `tombol`
/// atau `polos` memulai dari awal.
pub fn answer(question: &str) -> String {
    if let Some(text) = question.strip_prefix("kolom ") {
        let text = text.to_owned();
        on_board(move |board| board.composer.setStringValue(&NSString::from_str(&text)));
        return "siap".to_owned();
    }
    if question == "kolom" {
        return on_board(|board| board.composer.stringValue().to_string());
    }
    if question == "terkirim" {
        let sent = on_board(|board| board.sent.borrow().clone());
        return sent.iter().map(|(chat, text)| format!("{chat}: {text}")).collect::<Vec<_>>().join(" | ");
    }
    if question == "klik" {
        let clicked = on_board(|board| board.clicked.borrow().clone());
        return clicked.iter().map(ToString::to_string).collect::<Vec<_>>().join(" ");
    }
    let are_buttons = question == "tombol";
    on_board(move |board| {
        for row in board.rows.borrow().iter() {
            row.button.setHidden(!are_buttons);
        }
        // WhatsApp menamai kolomnya, tetapi itu tidak boleh menjadi syarat.
        let name = if are_buttons { "" } else { "ChatBar_ComposerTextView" };
        board.composer.setAccessibilityIdentifier(Some(&NSString::from_str(name)));
        board.composer.setStringValue(&NSString::new());
        board.sent.borrow_mut().clear();
        board.show(CHATS.len() - 1);
        board.clicked.borrow_mut().clear();
        let tall = CHATS.len() as f64 * ROW;
        scroll_to(&board.list, tall - board.list.contentView().bounds().size.height);
    });
    "siap".to_owned()
}

/// Berhenti begitu yang menyuruh sudah tidak ada.
fn serve() {
    for question in stdin().lines().map_while(Result::ok) {
        println!("{}", answer(&question));
    }
    process::exit(0);
}

/// Percakapan bernama itu, juga bila namanya terpotong atau emojinya terbaca lain.
pub fn chat_of(name: &str) -> Option<usize> {
    let start = name.trim_end_matches(['.', '…']).trim_end();
    CHATS.iter().position(|(full, ..)| {
        let plain: String = full.chars().filter(|c| c.is_ascii()).collect();
        looks_same(full, name)
            || start.starts_with(plain.trim_end())
            || start.len() > 8 && full.starts_with(start)
    })
}
