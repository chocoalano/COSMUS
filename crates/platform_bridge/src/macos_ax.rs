//! Kontrol di jendela aplikasi lain, lewat Accessibility.
#![expect(unsafe_code, reason = "AXUIElement hanya tersedia lewat C")]

use std::{
    cell::RefCell,
    path::Path,
    ptr::{self, NonNull},
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

use cosmus_approval::{
    Action, Around, Control, ControlKind, Expect, Frame, SeenElement, Shortcut, Stroke, is_prohibited,
    is_prohibited_menu, judge_enter, judge_press, looks_same, needs_window, origin_of, reaches_others,
};
use cosmus_domain::{
    automation::{LABEL_CHARS, MENU_NAMES, READ_CHARS},
    is_readable, trimmed,
};
use objc2_application_services::{
    AXCopyMultipleAttributeOptions, AXError, AXIsProcessTrusted, AXIsProcessTrustedWithOptions, AXUIElement,
    AXValue, AXValueType, kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{
    CFArray, CFBoolean, CFDictionary, CFNumber, CFRetained, CFString, CFType, CFURL, CFURLPathStyle, CGPoint,
    CGSize,
};

use crate::{
    BridgeError, Outcome, Permission,
    macos_apps::is_page_of_webkit,
    macos_hand::{self as hand, Hand},
    macos_screen::Reach,
    sight::Area,
};

/// Batas satu pencarian. Jendela yang lebih besar dianggap tidak bisa dibaca, bukan dibaca sebagian.
const ELEMENTS: usize = 20_000;
const SEARCH: Duration = Duration::from_secs(3);
const REPLY_SECONDS: f32 = 2.;
const CONTROLS: usize = 500;
/// Sekitar sebuah tombol: sedalam apa ia dicari, dan sebanyak apa tulisannya dibaca. Yang lebih dianggap tidak terbaca.
const DEPTH: usize = 80;
const TEXTS: usize = 400;
const TEXT_CHARS: usize = 500;
const READING: Duration = Duration::from_millis(1_500);
/// Isi sebuah kolom bisa berupa elemen sendiri di dalamnya.
const NESTED: usize = 6;

/// Waktu tunggu sampai akibat sebuah aksi terbaca.
const PROOF: Duration = Duration::from_secs(5);
const LOOK_AGAIN: Duration = Duration::from_millis(100);
/// Waktu tunggu sampai daftar pilihan terbuka, kolomnya menerima ketikan, dan orangnya berhenti memakai perangkatnya.
const OPENS: Duration = Duration::from_secs(2);
const FOCUS: Duration = Duration::from_secs(1);
const QUIET: Duration = Duration::from_secs(4);
const PAGE: &str = "AXWebArea";

type Element = CFRetained<AXUIElement>;

pub fn permission() -> Permission {
    // SAFETY: fungsi tanpa argumen dan tanpa syarat.
    if unsafe { AXIsProcessTrusted() } { Permission::Granted } else { Permission::Missing }
}

pub fn request_permission() {
    // SAFETY: konstanta CFString, hidup sepanjang proses.
    let prompt = unsafe { kAXTrustedCheckOptionPrompt };
    let options = CFDictionary::from_slices(&[prompt], &[CFBoolean::new(true)]);
    // SAFETY: kamusnya berkunci CFString dan bernilai CFBoolean seperti yang didokumentasikan.
    unsafe { AXIsProcessTrustedWithOptions(Some(options.as_opaque())) };
}

/// Satu elemen tanpa isinya. Isi field dibaca terpisah, dan hanya untuk langkah yang disetujui.
struct Node {
    element: Element,
    kind: Option<ControlKind>,
    /// Menerima ketikan, termasuk kotak kombinasi yang tidak punya [`ControlKind`] sendiri.
    is_field: bool,
    is_secret: bool,
    /// Tombol jendela milik OS, seperti tutup dan perkecil.
    is_chrome: bool,
    is_enabled: bool,
    identifier: Option<String>,
    names: Vec<String>,
    titled_by: Option<Element>,
    children: Vec<Element>,
    /// Halaman web, juga bingkai di dalamnya.
    is_page: bool,
    is_window: bool,
    /// Judul jendelanya, diisi saat dicari.
    window: String,
    /// Situs halaman yang memuatnya, diisi saat dicari.
    origin: Option<Rc<str>>,
}

const ATTRIBUTES: [&str; 9] = [
    "AXRole",
    "AXSubrole",
    "AXIdentifier",
    "AXEnabled",
    "AXTitle",
    "AXDescription",
    "AXPlaceholderValue",
    "AXTitleUIElement",
    "AXChildren",
];

impl Node {
    fn read(element: Element) -> Result<Self, BridgeError> {
        let names = ATTRIBUTES.map(CFString::from_static_str);
        let names = CFArray::from_retained_objects(&names);
        let mut values = ptr::null();
        // SAFETY: isi `names` selalu CFString, dan `values` hidup selama pemanggilan.
        check(unsafe {
            element.copy_multiple_attribute_values(
                names.as_opaque(),
                AXCopyMultipleAttributeOptions(0),
                NonNull::from(&mut values),
            )
        })?;
        let values = NonNull::new(values.cast_mut()).ok_or(BridgeError::TargetUnavailable)?;
        // SAFETY: aturan "Copy" Core Foundation memberi kepemilikan nilai ini kepada pemanggil.
        let values: CFRetained<CFArray> = unsafe { CFRetained::from_raw(values) };
        // Atribut yang tidak ada diisi galat bertipe lain, sehingga gugur saat tipenya diperiksa.
        let values: Vec<_> = objects(values);
        let value = |name| ATTRIBUTES.iter().position(|known| *known == name).and_then(|at| values.get(at));
        let text = |name| value(name).and_then(string).filter(|text| !text.trim().is_empty());
        let subrole = text("AXSubrole").unwrap_or_default();
        let role = text("AXRole").unwrap_or_default();
        Ok(Self {
            is_field: matches!(&*role, "AXTextField" | "AXTextArea" | "AXComboBox"),
            kind: match Some(&*role) {
                Some("AXTextField") => Some(ControlKind::TextField),
                Some("AXTextArea") => Some(ControlKind::TextArea),
                Some("AXStaticText") => Some(ControlKind::Text),
                Some("AXButton") => Some(ControlKind::Button),
                Some("AXCheckBox") => Some(ControlKind::CheckBox),
                Some("AXPopUpButton") => Some(ControlKind::PopUp),
                _ => None,
            },
            is_secret: subrole == "AXSecureTextField",
            is_chrome: matches!(
                &*subrole,
                "AXCloseButton" | "AXMinimizeButton" | "AXZoomButton" | "AXFullScreenButton"
            ),
            is_enabled: value("AXEnabled")
                .and_then(|value| value.downcast_ref::<CFBoolean>())
                .is_none_or(CFBoolean::as_bool),
            identifier: text("AXIdentifier"),
            names: ["AXTitle", "AXDescription", "AXPlaceholderValue"].into_iter().filter_map(text).collect(),
            titled_by: value("AXTitleUIElement").and_then(|value| value.clone().downcast().ok()),
            children: value("AXChildren").map(|value| children(value.clone())).unwrap_or_default(),
            is_page: role == PAGE,
            is_window: role == "AXWindow",
            window: String::new(),
            origin: None,
            element,
        })
    }

    /// Nama yang dilihat orang: tulisan di kontrolnya, lalu tulisan yang menamainya.
    fn label(&self) -> Option<String> {
        let titled_by = || {
            let title = self.titled_by.as_ref()?;
            text(title, "AXValue").or_else(|_| text(title, "AXTitle")).ok().flatten()
        };
        // Nama contoh di dalam field hanya dipakai bila tidak ada nama lain.
        let own = self.names.first().cloned();
        if self.kind.is_some_and(ControlKind::is_field) {
            titled_by().or(own)
        } else {
            own.or_else(titled_by)
        }
    }

    /// Nama lain dari sebuah tombol bisa menyebut yang sebenarnya dilakukannya, dan itu yang dipakai gerbang.
    fn pressed_label(&self) -> Option<String> {
        self.names.iter().find(|name| is_prohibited(name)).cloned().or_else(|| self.label())
    }

    fn is(&self, control: &Control) -> bool {
        self.kind == Some(control.kind)
            && control.identifier.as_ref().is_none_or(|id| self.identifier.as_ref() == Some(id))
            && control.origin.as_ref().is_none_or(|origin| self.origin.as_deref() == Some(origin))
            && control.label.as_ref().is_none_or(|label| self.label().as_ref() == Some(label))
    }

    fn is_changeable(&self, name: &'static str) -> bool {
        let mut settable = 0;
        // SAFETY: `settable` hidup selama pemanggilan.
        let result = unsafe {
            self.element.is_attribute_settable(&CFString::from_static_str(name), NonNull::from(&mut settable))
        };
        self.is_enabled && result == AXError::Success && settable != 0
    }

    fn can_be_set(&self) -> bool {
        self.is_changeable("AXValue")
    }

    fn can_be_typed_into(&self) -> bool {
        self.is_field && self.is_changeable("AXFocused")
    }

    fn can_be_pressed(&self) -> bool {
        let mut names = ptr::null();
        // SAFETY: `names` hidup selama pemanggilan.
        let result = unsafe { self.element.copy_action_names(NonNull::from(&mut names)) };
        let Some(names) = NonNull::new(names.cast_mut()).filter(|_| result == AXError::Success) else {
            return false;
        };
        // SAFETY: aturan "Copy" Core Foundation memberi kepemilikan nilai ini kepada pemanggil.
        let names: CFRetained<CFArray> = unsafe { CFRetained::from_raw(names) };
        self.is_enabled && objects(names).iter().filter_map(string).any(|name| name == "AXPress")
    }
}

/// Yang ada di sebuah titik menurut aplikasinya sendiri.
/// Kontrol yang di sebagian aplikasi berganti nilai saat digulir.
const TURNED_BY_SCROLLING: [&str; 6] =
    ["AXSlider", "AXIncrementor", "AXComboBox", "AXPopUpButton", "AXTextField", "AXDateTimeArea"];

pub struct Under {
    pub is_secret: bool,
    /// Nama tombolnya, bila tombol itu tidak pernah boleh ditekan.
    pub prohibited: Option<String>,
    pub around: Option<Around>,
}

/// Penanda kolom pesan dari pembuat aplikasinya, tidak tampil di layar. Yang pertama milik WhatsApp.
const COMPOSERS: [&str; 1] = ["ChatBar_ComposerTextView"];

/// Kolom yang menurut aplikasinya sendiri menerima ketikan.
pub struct Field {
    element: Element,
    pub is_secret: bool,
    /// Dinamai pembuat aplikasinya sebagai kolom pesan.
    pub is_composer: bool,
    /// Nama dan tulisan contoh, yang di sebagian aplikasi juga menjadi isinya selama kolomnya kosong.
    names: Vec<String>,
}

impl Field {
    fn of(node: Node) -> Self {
        Self {
            is_secret: node.is_secret,
            is_composer: node.identifier.is_some_and(|id| COMPOSERS.contains(&&*id)),
            names: node.names,
            element: node.element,
        }
    }

    /// Kosong bila aplikasinya tidak menyebutkan isinya.
    pub fn text(&self) -> Option<String> {
        text(&self.element, "AXValue").ok().flatten()
    }

    /// Yang ditulis orang di kolom itu, tanpa tulisan contohnya. Aplikasi yang tidak menyebutkan isi kolom kosong
    /// dianggap kosong, sebab isinya dicocokkan lagi seluruhnya sesudah diketik.
    pub fn written(&self) -> String {
        let text = self.text().unwrap_or_default();
        let text = text.trim();
        if self.names.iter().any(|name| name.trim() == text) { String::new() } else { text.to_owned() }
    }

    /// Mengosongkannya. Berhasil atau tidak dibaca pemanggil dari isinya.
    pub fn clear(&self) {
        // SAFETY: AXValue pada kolom teks menerima CFString.
        let _ = unsafe {
            self.element
                .set_attribute_value(&CFString::from_static_str("AXValue"), &CFString::from_static_str(""))
        };
    }

    /// Meminta aplikasinya mengarahkan ketikan ke sini. Berhasil atau tidak ditanyakan ke
    /// [`Screen::is_typing_into`].
    pub fn focus(&self) {
        // SAFETY: AXFocused menerima CFBoolean.
        let _ = unsafe {
            self.element.set_attribute_value(&CFString::from_static_str("AXFocused"), CFBoolean::new(true))
        };
    }

    pub fn is_same(&self, other: &Self) -> bool {
        self.element == other.element
    }
}

/// Aplikasi yang akan dibaca atau diubah. PID-nya sudah diperiksa pemanggil.
pub struct Screen {
    app: Element,
    pid: i32,
    reach: Reach,
    is_browser: bool,
    /// Proses lain yang pernah ditemui di jendelanya, dan apakah proses itu penggambar halaman milik WebKit.
    painters: RefCell<Vec<(i32, bool)>>,
}

impl Screen {
    pub fn of(pid: i32, reach: Reach, is_browser: bool) -> Result<Self, BridgeError> {
        // SAFETY: PID apa pun diterima. PID yang tidak ada menghasilkan galat pada pemanggilan berikutnya.
        let app = unsafe { AXUIElement::new_application(pid) };
        // SAFETY: elemennya sah dan batas waktunya positif.
        check(unsafe { app.set_messaging_timeout(REPLY_SECONDS) })?;
        if is_browser {
            // Chrome baru menyusun elemen halamannya sesudah ada yang menanyakan peran aplikasinya.
            let _ = text(&app, "AXRole");
        }
        Ok(Self { app, pid, reach, is_browser, painters: RefCell::default() })
    }

    /// Elemen milik proses ini. Di browser, halaman Safari digambar proses WebKit yang tanda tangannya diperiksa.
    fn is_theirs(&self, element: &AXUIElement) -> bool {
        let Some(owner) = owner(element) else { return false };
        if owner == self.pid || !self.is_browser {
            return owner == self.pid;
        }
        let known = self.painters.borrow().iter().find(|(pid, _)| *pid == owner).map(|(_, is_page)| *is_page);
        known.unwrap_or_else(|| {
            let is_page = is_page_of_webkit(owner);
            self.painters.borrow_mut().push((owner, is_page));
            is_page
        })
    }

    fn windows(&self, title: Option<&str>) -> Result<Vec<(String, Element)>, BridgeError> {
        let windows = attribute(&self.app, "AXWindows")?.map(children).unwrap_or_default();
        let mut named = Vec::new();
        for window in windows {
            let name = text(&window, "AXTitle")?.map(|name| trimmed(&name).to_owned()).unwrap_or_default();
            if title.is_none_or(|title| title == name) {
                named.push((name, window));
            }
        }
        Ok(named)
    }

    /// Mendatangi semua elemen jendelanya, dari atas ke bawah. Bilah menu tidak ikut, begitu juga bagian yang
    /// dititipkan proses lain, seperti panel Buka dan Simpan. Penanda tangan proses itu tidak pernah diperiksa.
    /// Mengembalikan berapa elemen yang dilewati.
    fn visit(&self, window: Option<&str>, mut see: impl FnMut(&str, Node)) -> Result<usize, BridgeError> {
        let since = Instant::now();
        let (mut seen, mut skipped) = (0, 0);
        for (title, window) in self.windows(window)? {
            let mut queue: Vec<(Element, Option<Rc<str>>)> = vec![(window, None)];
            while let Some((element, outer)) = queue.pop() {
                seen += 1;
                if seen > ELEMENTS || since.elapsed() > SEARCH {
                    return Err(BridgeError::TargetUnavailable);
                }
                if !self.is_theirs(&element) {
                    skipped += 1;
                    continue;
                }
                let mut node = match Node::read(element) {
                    Ok(node) => node,
                    // Sudah hilang, atau titipan yang ditolak OS. Yang tidak terbaca juga tidak bisa ditunjuk.
                    Err(BridgeError::NotFound | BridgeError::PermissionMissing) => {
                        skipped += 1;
                        continue;
                    }
                    Err(error) => return Err(error),
                };
                // Bingkai dengan alamat yang tidak jelas tidak mewarisi situs halaman yang memuatnya.
                node.origin = if node.is_page { site_of(&node.element).map(Into::into) } else { outer };
                let origin = node.origin.clone();
                let inner = std::mem::take(&mut node.children).into_iter().rev();
                queue.extend(inner.map(|child| (child, origin.clone())));
                see(&title, node);
            }
        }
        Ok(skipped)
    }

    /// Semua elemen jendelanya terbaca, ada isinya, dan tidak satu pun kolom rahasia.
    pub fn is_free_of_secrets(&self) -> bool {
        let (mut has_content, mut has_secret) = (false, false);
        let skipped = self.visit(None, |_, node| {
            has_content |= !node.is_window && !node.is_chrome;
            has_secret |= node.is_secret;
        });
        skipped == Ok(0) && has_content && !has_secret
    }

    fn find(&self, control: &Control) -> Result<Vec<Node>, BridgeError> {
        let mut found = Vec::new();
        self.visit(control.window.as_deref(), |window, node| {
            if node.is(control) {
                found.push(Node { window: window.to_owned(), ..node });
            }
        })?;
        Ok(found)
    }

    fn hit(&self, (x, y): (f64, f64)) -> Option<Element> {
        let mut element = ptr::null();
        #[expect(clippy::cast_possible_truncation, reason = "letak di layar")]
        // SAFETY: `element` hidup selama pemanggilan dan hanya diisi bila hasilnya Success.
        let result =
            unsafe { self.app.copy_element_at_position(x as f32, y as f32, NonNull::from(&mut element)) };
        check(result).ok()?;
        // SAFETY: aturan "Copy" Core Foundation memberi kepemilikan nilai ini kepada pemanggil.
        Some(unsafe { CFRetained::from_raw(NonNull::new(element.cast_mut())?) })
    }

    /// Kosong bila di titik itu tidak ada kolom yang bisa diisi, juga bila aplikasinya tidak menyebutkannya. Tombol di
    /// dalam kolom, seperti tombol pengosong, bukan kolomnya.
    pub fn field_at(&self, at: (f64, f64)) -> Option<Field> {
        let mut element = self.hit(at)?;
        for _ in 0..NESTED {
            let node = Node::read(element).ok()?;
            if node.is_field {
                let is_theirs = self.is_theirs(&node.element);
                return (is_theirs && node.can_be_set()).then(|| Field::of(node));
            }
            if node.kind.is_some_and(ControlKind::is_pressable) {
                return None;
            }
            element = parent(&node.element)?;
        }
        None
    }

    /// Kolom di jendela itu yang dinamai pembuat aplikasinya sebagai kolom pesan.
    pub fn composers(&self, window: Option<&str>) -> Result<Vec<Field>, BridgeError> {
        let mut found = Vec::new();
        self.visit(window, |_, node| {
            if node.is_field && node.can_be_set() {
                let field = Field::of(node);
                if field.is_composer {
                    found.push(field);
                }
            }
        })?;
        Ok(found)
    }

    /// Yang ada di titik itu tidak berganti nilai ketika digulir, sejauh aplikasinya menyebutkannya.
    pub fn may_scroll_at(&self, at: (f64, f64)) -> bool {
        let mut element = self.hit(at);
        for _ in 0..NESTED {
            let Some(current) = element else { break };
            let role = text(&current, "AXRole").ok().flatten().unwrap_or_default();
            if TURNED_BY_SCROLLING.contains(&&*role) {
                return false;
            }
            element = parent(&current);
        }
        true
    }

    /// Ketikan berikutnya masuk ke kolom ini, menurut aplikasinya sendiri.
    pub fn is_typing_into(&self, field: &Field) -> bool {
        let focused = attribute(&self.app, "AXFocusedUIElement").ok().flatten();
        let mut element = focused.and_then(|focused| focused.downcast::<AXUIElement>().ok());
        for _ in 0..NESTED {
            let Some(current) = element else { return false };
            if current == field.element {
                return true;
            }
            element = parent(&current);
        }
        false
    }

    /// Kosong bila aplikasinya tidak menyebutkan apa yang ada di sana. `name` adalah yang terbaca di layar.
    pub fn under(&self, at: (f64, f64), name: &str) -> Option<Under> {
        let node = Node::read(self.hit(at)?).ok()?;
        let label = node.pressed_label().filter(|label| is_prohibited(label));
        let is_button = node.kind.is_some_and(ControlKind::is_pressable);
        let mut around = self.around(&node, name);
        // Tanpa tombol di sana, aplikasinya mungkin menggambar dialognya sendiri di dalam jendela biasa.
        if let Some(around) = around.as_mut().filter(|around| !is_button && around.frame == Frame::Window) {
            around.frame = Frame::Unsure;
        }
        Some(Under { is_secret: node.is_secret, prohibited: label.filter(|_| is_button), around })
    }

    /// Dialog atau jendela tempat sebuah tombol berada, dengan tulisannya bila itu yang menentukan artinya.
    fn around(&self, node: &Node, name: &str) -> Option<Around> {
        let is_on_page = node.origin.is_some();
        let (place, frame) = self.place_of(&node.element, is_on_page)?;
        // Jendela dengan tulisan terlalu banyak tidak dibaca sebagian, supaya yang terlewat tidak dianggap tidak ada.
        let is_needed = frame == Frame::Dialog || needs_window(name);
        let texts = if is_needed { self.texts(place) } else { Some(Vec::new()) };
        // Halaman yang tidak terbaca seluruhnya bisa memuat formulir uang yang terlewat.
        if texts.is_none() && is_on_page {
            return None;
        }
        Some(Around { frame, texts: texts.unwrap_or_default() })
    }

    /// Dialog, jendela, atau halaman web terdekat yang memuatnya.
    fn place_of(&self, element: &Element, is_on_page: bool) -> Option<(Element, Frame)> {
        let mut place = parent(element)?;
        for _ in 0..DEPTH {
            if is_on_page && text(&place, "AXRole").ok().flatten().as_deref() == Some(PAGE) {
                return Some((place, Frame::Window));
            }
            if let Some(frame) = frame_of(&place) {
                return Some((place, frame));
            }
            place = parent(&place)?;
        }
        None
    }

    /// Tombol yang ditekan Enter di jendelanya. Halaman web tidak punya, dan aplikasinya boleh tidak menyebutkannya.
    fn entered(&self, node: &Node) -> Option<String> {
        if node.origin.is_some() {
            return None;
        }
        let (place, _) = self.place_of(&node.element, false)?;
        let button = attribute(&place, "AXDefaultButton").ok().flatten()?.downcast::<AXUIElement>().ok()?;
        Node::read(button).ok()?.pressed_label()
    }

    /// Dampak menekan Enter di kolom ini, dengan nama tombol utamanya dan sekitarnya.
    fn entering(&self, node: &Node) -> (Option<String>, Option<Around>) {
        let enters = self.entered(node);
        // Tanpa nama tombol, seluruh jendelanya yang menentukan.
        let around = self.around(node, enters.as_deref().unwrap_or("OK"));
        (enters, around)
    }

    fn main_window(&self) -> Option<Element> {
        attribute(&self.app, "AXMainWindow").ok().flatten()?.downcast::<AXUIElement>().ok()
    }

    /// `title` memang jendela yang sedang utama, karena menu bekerja di sana. Tanpa judul, jendela mana pun boleh.
    fn is_main(&self, title: Option<&str>) -> bool {
        let main = || self.main_window().and_then(|main| text(&main, "AXTitle").ok().flatten());
        title.is_none_or(|title| main().as_deref().map(trimmed) == Some(title))
    }

    /// Bilah menu aplikasinya, tanpa menu Apple yang milik sistem.
    fn bar(&self) -> Result<Vec<Node>, BridgeError> {
        let bar = attribute(&self.app, "AXMenuBar")?.and_then(|bar| bar.downcast::<AXUIElement>().ok());
        let titles = bar.and_then(|bar| attribute(&bar, "AXChildren").ok().flatten()).map(children);
        let titles = self.nodes(titles.unwrap_or_default());
        Ok(titles.into_iter().filter(|title| title.label().as_deref() != Some("Apple")).collect())
    }

    fn nodes(&self, elements: Vec<Element>) -> Vec<Node> {
        let theirs = elements.into_iter().filter(|element| self.is_theirs(element));
        theirs.filter_map(|element| Node::read(element).ok()).collect()
    }

    /// Butir di menu yang dibuka sebuah judul atau butir. Kosong bila ia tidak membuka apa pun.
    fn items(&self, opener: &mut Node) -> Vec<Node> {
        let menus = std::mem::take(&mut opener.children);
        self.nodes(menus).into_iter().flat_map(|menu| self.nodes(menu.children)).collect()
    }

    /// Butir yang ditunjuk jalurnya. Lebih dari satu berarti salah satu tingkatnya kembar.
    fn item(&self, path: &[String]) -> Result<Vec<Node>, BridgeError> {
        let mut level = self.bar()?;
        for (at, name) in path.iter().enumerate() {
            let is_exact = |node: &Node| node.names.first() == Some(name);
            let is_alike = |node: &Node| node.names.first().is_some_and(|title| looks_same(title, name));
            // "Cetak" dan "Cetak…" bisa ada berdampingan, dan yang ditulis persis yang dimaksud.
            let has_exact = level.iter().any(is_exact);
            level.retain(|node| if has_exact { is_exact(node) } else { is_alike(node) });
            let [opener] = &mut level[..] else { return Ok(level) };
            if at + 1 == path.len() {
                let opens_more = !opener.children.is_empty();
                return Ok(if opens_more { Vec::new() } else { level });
            }
            if !opener.is_enabled {
                return Ok(Vec::new());
            }
            level = self.items(opener);
        }
        Ok(Vec::new())
    }

    /// Butir menu yang memakai pintasan itu. Menu yang menjalankan program lain tidak dicari.
    fn item_of(&self, shortcut: Shortcut) -> Result<Vec<Node>, BridgeError> {
        const SHIFT: i64 = 1;
        let (letter, held) = match shortcut {
            Shortcut::New => ("N", 0),
            Shortcut::Open => ("O", 0),
            Shortcut::Save => ("S", 0),
            Shortcut::Find => ("F", 0),
            Shortcut::SelectAll => ("A", 0),
            Shortcut::Undo => ("Z", 0),
            Shortcut::Redo => ("Z", SHIFT),
        };
        let since = Instant::now();
        let mut found = Vec::new();
        let mut queue: Vec<_> = self.bar()?.into_iter().map(|node| (Vec::new(), node)).collect();
        while let Some((mut path, mut node)) = queue.pop() {
            if since.elapsed() > SEARCH {
                return Err(BridgeError::TargetUnavailable);
            }
            path.extend(node.names.first().cloned());
            if path.len() > *MENU_NAMES.end() || is_prohibited_menu(&path) {
                continue;
            }
            let is_it = text(&node.element, "AXMenuItemCmdChar").ok().flatten().as_deref() == Some(letter)
                && number(&node.element, "AXMenuItemCmdModifiers") == Some(held);
            let inner = self.items(&mut node);
            if is_it && inner.is_empty() && node.is_enabled {
                found.push(node);
            }
            queue.extend(inner.into_iter().map(|item| (path.clone(), item)));
        }
        Ok(found)
    }

    /// Butir menu yang dimaksud langkahnya, bila langkahnya memang memakai menu.
    fn menu_item(&self, action: &Action) -> Option<Result<Vec<Node>, BridgeError>> {
        let (window, found) = match action {
            Action::Menu { window, path, .. } => (window, self.item(path)),
            Action::Shortcut { window, shortcut, .. } => (window, self.item_of(*shortcut)),
            _ => return None,
        };
        Some(if self.is_main(window.as_deref()) { found } else { Ok(Vec::new()) })
    }

    /// Yang ada di sekitar akibat sebuah butir menu, yaitu jendela yang sedang utama. Aplikasi tanpa jendela utama, misalnya
    /// yang dokumennya belum dibuka, tidak punya tulisan yang bisa menjelaskan nama yang umum.
    fn around_menu(&self, name: &str) -> Around {
        let Some(main) = self.main_window() else {
            return Around { frame: Frame::Unsure, texts: Vec::new() };
        };
        let frame = frame_of(&main).unwrap_or(Frame::Unsure);
        let is_needed = frame != Frame::Window || needs_window(name);
        let texts = if is_needed { self.texts(main).unwrap_or_default() } else { Vec::new() };
        Around { frame, texts }
    }

    /// Sebuah jendelanya menampilkan berkas di `path`.
    pub fn shows(&self, path: &str) -> bool {
        let windows = self.windows(None).unwrap_or_default();
        windows.iter().any(|(_, window)| {
            let address = text(window, "AXDocument").ok().flatten();
            let file = address
                .and_then(|address| CFURL::from_string(None, &CFString::from_str(&address), None))
                .and_then(|file| file.file_system_path(CFURLPathStyle::CFURLPOSIXPathStyle));
            // Aplikasinya boleh menyebut `/tmp` untuk `/private/tmp`.
            let shown = file.and_then(|file| Path::new(&file.to_string()).canonicalize().ok());
            shown.is_some_and(|shown| shown == Path::new(path))
        })
    }

    /// Alamat yang ditampilkan tiap jendela browser. Bingkai di dalam sebuah halaman tidak ikut, karena alamatnya bukan
    /// alamat halaman itu.
    pub fn pages(&self) -> Vec<String> {
        let windows = self.windows(None).unwrap_or_default();
        let shown = |window: Element| {
            let named = text(&window, "AXDocument").ok().flatten();
            named.map_or_else(|| self.outer_pages(window), |address| vec![address])
        };
        windows.into_iter().flat_map(|(_, window)| shown(window)).collect()
    }

    /// Untuk browser yang tidak menyebut alamat di jendelanya.
    fn outer_pages(&self, window: Element) -> Vec<String> {
        let since = Instant::now();
        let (mut seen, mut found, mut queue) = (0, Vec::new(), vec![window]);
        while let Some(element) = queue.pop() {
            seen += 1;
            if seen > ELEMENTS || since.elapsed() > SEARCH {
                break;
            }
            let Some(node) = Some(element).filter(|element| self.is_theirs(element)).map(Node::read) else {
                continue;
            };
            match node {
                Ok(node) if node.is_page => found.extend(address_of(&node.element)),
                Ok(node) => queue.extend(node.children),
                Err(_) => {}
            }
        }
        found
    }

    /// Tulisan dan nama kolom di sebuah dialog atau jendela. Nama tombol lain dan isi kolom tidak ikut.
    fn texts(&self, place: Element) -> Option<Vec<String>> {
        let since = Instant::now();
        let title = text(&place, "AXTitle").ok()?;
        let mut texts = Vec::new();
        let mut queue = children(attribute(&place, "AXChildren").ok()??);
        while let Some(element) = queue.pop() {
            if texts.len() > TEXTS || since.elapsed() > READING {
                return None;
            }
            if !self.is_theirs(&element) {
                continue;
            }
            let node = match Node::read(element) {
                Ok(node) => node,
                Err(BridgeError::NotFound | BridgeError::PermissionMissing) => continue,
                Err(_) => return None,
            };
            queue.extend(node.children);
            if node.is_secret {
                // Kolomnya sering tidak bernama, padahal keberadaannya menentukan arti tombol di dekatnya.
                texts.push("password".to_owned());
            }
            if node.is_chrome || node.kind.is_some_and(ControlKind::is_pressable) {
                continue;
            }
            let written = (node.kind == Some(ControlKind::Text)).then(|| text(&node.element, "AXValue"));
            let written = written.and_then(Result::ok).flatten();
            let short = |text: String| text.chars().take(TEXT_CHARS).collect::<String>();
            texts.extend(node.names.into_iter().chain(written).map(short));
        }
        // Judul saja, seperti "Konfirmasi", belum menyebutkan apa yang ditanyakan. Bilah judulnya juga berupa teks.
        texts.retain(|text| !text.trim().is_empty() && Some(text) != title.as_ref());
        if !texts.is_empty() {
            texts.extend(title);
        }
        Some(texts)
    }

    pub fn see(&self, action: &Action) -> Result<SeenElement, BridgeError> {
        if let Some(found) = self.menu_item(action) {
            let found = found?;
            let label = found.first().and_then(Node::pressed_label);
            return Ok(SeenElement {
                matches: found.len(),
                can_do: found.first().is_some_and(Node::can_be_pressed),
                around: Some(self.around_menu(label.as_deref().unwrap_or_default())),
                window: self.main_window().and_then(|main| text(&main, "AXTitle").ok().flatten()),
                label,
                ..SeenElement::default()
            });
        }
        let Some(control) = action.control() else {
            let window = if let Action::Focus { window } = action { window.as_deref() } else { None };
            let count = self.windows(window)?.len();
            let matches = if window.is_some() { count } else { count.min(1) };
            return Ok(SeenElement {
                matches,
                is_secret: false,
                can_do: true,
                window: window.map(ToOwned::to_owned),
                ..SeenElement::default()
            });
        };
        let found = self.find(control)?;
        let first = found.first();
        let is_press = action.is_press();
        let label = first.and_then(|node| if is_press { node.pressed_label() } else { node.label() });
        let around = first.filter(|_| is_press);
        let around = around.and_then(|node| self.around(node, label.as_deref().unwrap_or_default()));
        let is_enter = matches!(action, Action::Key { stroke: Stroke::Enter, .. });
        let (enters, entered) =
            first.filter(|_| is_enter).map(|node| self.entering(node)).unwrap_or_default();
        Ok(SeenElement {
            matches: found.len(),
            is_secret: found.iter().any(|node| node.is_secret),
            can_do: first.is_some_and(|node| match action {
                Action::SetText { .. } => node.can_be_set(),
                Action::Invoke { .. } | Action::Select { .. } => node.can_be_pressed(),
                Action::Key { .. } => node.can_be_typed_into(),
                _ => true,
            }),
            label,
            window: first.map(|node| node.window.clone()),
            around: around.or(entered),
            spot: None,
            enters,
            origin: first.and_then(|node| node.origin.as_deref().map(ToOwned::to_owned)),
        })
    }

    /// Letak satu kontrol di layar, dihitung dari atas.
    pub fn area_of(&self, control: &Control) -> Result<Area, BridgeError> {
        let mut found = self.find(control)?;
        let node = found.pop().ok_or(BridgeError::NotFound)?;
        if !found.is_empty() {
            return Err(BridgeError::Ambiguous);
        }
        area_of(&node.element).ok_or(BridgeError::NotFound)
    }

    /// Kontrol yang bisa ditunjuk dengan pasti. Judul jendela hanya ikut bila tanpa itu ada yang kembar.
    pub fn controls(&self) -> Result<Vec<Control>, BridgeError> {
        let mut all = Vec::new();
        self.visit(None, |window, node| {
            let Some(kind) = node.kind.filter(|_| !node.is_secret && !node.is_chrome) else { return };
            let is_clear = |name: &String| is_readable(name, LABEL_CHARS);
            // Sebagian aplikasi menamai teks dengan isinya sendiri.
            let is_content = |label: &String| {
                matches!(kind, ControlKind::Text | ControlKind::PopUp)
                    && text(&node.element, "AXValue") == Ok(Some(label.clone()))
            };
            // Nama yang ditawarkan harus sama dengan yang nanti dicari.
            let label = if kind.is_pressable() { node.pressed_label() } else { node.label() };
            let label = label.filter(|label| is_clear(label) && !is_content(label));
            let identifier = node.identifier.filter(is_clear);
            let is_offered = !(kind.is_pressable() && label.as_deref().is_some_and(is_prohibited));
            if is_offered && (label.is_some() || identifier.is_some()) {
                all.push(Control {
                    kind,
                    identifier,
                    label,
                    window: Some(window.to_owned()).filter(is_clear),
                    // Di aplikasi biasa, halaman di dalamnya bagian dari aplikasinya sendiri.
                    origin: node.origin.as_deref().filter(|_| self.is_browser).map(ToOwned::to_owned),
                });
            }
        })?;
        let bare = |control: &Control| Control { window: None, ..control.clone() };
        let offered = all.iter().filter_map(|control| {
            let short = bare(control);
            if all.iter().filter(|other| covers(&short, other)).count() == 1 {
                return Some(short);
            }
            let is_unique = all.iter().filter(|other| covers(control, other)).count() == 1;
            (is_unique && control.window.is_some()).then(|| control.clone())
        });
        Ok(offered.take(CONTROLS).collect())
    }

    /// Menjalankan satu aksi. `Err` selalu berarti belum ada yang berubah.
    pub fn act(
        &self,
        action: &Action,
        before: &dyn Fn() -> Result<(), BridgeError>,
    ) -> Result<Outcome, BridgeError> {
        if let Some(found) = self.menu_item(action) {
            return self.press_item(action, found?, before);
        }
        let Some(control) = action.control() else {
            return match action {
                Action::Focus { window } => self.focus(window.as_deref(), PROOF, before),
                _ => Err(BridgeError::Unsupported),
            };
        };
        let mut found = self.find(control)?;
        let node = found.pop().ok_or(BridgeError::NotFound)?;
        if !found.is_empty() {
            return Err(BridgeError::Ambiguous);
        }
        if node.is_secret {
            return Err(BridgeError::SecretField);
        }
        match action {
            Action::SetText { value, .. } => {
                if !node.can_be_set() {
                    return Err(BridgeError::NotWritable);
                }
                before()?;
                self.write(&self.unchanged(node, control)?, value)
            }
            Action::Invoke { expect, .. } => {
                if !self.may_press(&node) {
                    return Err(BridgeError::NotWritable);
                }
                self.prove(expect.as_ref(), || {
                    before()?;
                    // Selama membaca keadaan awalnya, tombolnya bisa berganti nama atau mati, dan dialognya bisa berganti
                    // isi.
                    let node = self.unchanged(node, control)?;
                    if !self.may_press(&node) {
                        return Err(BridgeError::Moved);
                    }
                    press(&node.element)
                })
            }
            Action::Select { choice, .. } => {
                if !node.can_be_pressed() {
                    return Err(BridgeError::NotWritable);
                }
                self.choose(node, control, choice, before)
            }
            Action::Key { stroke, expect, .. } => {
                if !node.can_be_typed_into() {
                    return Err(BridgeError::NotWritable);
                }
                self.stroke(node, control, *stroke, expect.as_ref(), before)
            }
            _ => {
                before()?;
                let text = text(&node.element, "AXValue")?.ok_or(BridgeError::NotFound)?;
                // Satu karakter lebih, supaya penyimpan tahu teksnya terpotong.
                Ok(Outcome::Read(text.chars().take(READ_CHARS + 1).collect()))
            }
        }
    }

    /// Menjalankan `effect`, lalu mencari tanda yang baru muncul sesudahnya. Tulisan yang sudah ada sebelumnya tidak
    /// membuktikan apa pun.
    fn prove(
        &self,
        expect: Option<&Expect>,
        effect: impl FnOnce() -> Result<(), BridgeError>,
    ) -> Result<Outcome, BridgeError> {
        let is_there = || {
            expect.is_some_and(|expect| {
                let found = self.find(&expect.control).unwrap_or_default();
                matches!(&found[..], [only] if !only.is_secret
                    && text(&only.element, "AXValue") == Ok(Some(expect.text.clone())))
            })
        };
        let was_there = is_there();
        effect()?;
        let is_provable = expect.is_some() && !was_there;
        Ok(if is_provable && comes_true(is_there) { Outcome::Verified } else { Outcome::Uncertain })
    }

    fn press_item(
        &self,
        action: &Action,
        found: Vec<Node>,
        before: &dyn Fn() -> Result<(), BridgeError>,
    ) -> Result<Outcome, BridgeError> {
        only(found)?;
        self.prove(action.expect(), || {
            before()?;
            // Menu berganti nama dan mati mengikuti keadaan aplikasinya, jadi dicari lagi dari awal.
            let node = only(self.menu_item(action).ok_or(BridgeError::Unsupported)??)?;
            let label = node.pressed_label();
            let label = label.as_deref();
            let is_same = match action {
                Action::Shortcut { .. } => !label.is_some_and(reaches_others),
                _ => action.label().zip(label).is_some_and(|(asked, seen)| looks_same(asked, seen)),
            };
            let around = self.around_menu(label.unwrap_or_default());
            if !is_same || !node.can_be_pressed() || judge_press(label, Some(&around)).is_err() {
                return Err(BridgeError::Moved);
            }
            press(&node.element)
        })
    }

    /// Daftar pilihannya. Hanya ada selama terbuka.
    fn list_of(&self, node: &Node) -> Option<Node> {
        let inner = attribute(&node.element, "AXChildren").ok().flatten().map(children);
        let inner = self.nodes(inner.unwrap_or_default());
        inner.into_iter().find(|menu| text(&menu.element, "AXRole") == Ok(Some("AXMenu".to_owned())))
    }

    /// Pilihannya baru disebutkan aplikasinya sesudah daftarnya terbuka. Daftar yang tidak memuatnya ditutup lagi.
    fn choose(
        &self,
        node: Node,
        control: &Control,
        choice: &str,
        before: &dyn Fn() -> Result<(), BridgeError>,
    ) -> Result<Outcome, BridgeError> {
        let is_chosen = |element: &Element| {
            text(element, "AXValue").ok().flatten().is_some_and(|value| looks_same(&value, choice))
        };
        before()?;
        let node = self.unchanged(node, control)?;
        if is_chosen(&node.element) {
            return Ok(Outcome::Verified);
        }
        press(&node.element)?;
        let options = || {
            let options = self.list_of(&node).map(|menu| self.nodes(menu.children)).unwrap_or_default();
            let is_it = |node: &Node| node.names.first().is_some_and(|title| looks_same(title, choice));
            options.into_iter().filter(is_it).collect::<Vec<_>>()
        };
        comes_true_within(OPENS, || !options().is_empty());
        let picked = only(options()).and_then(|option| {
            before()?;
            let is_prohibited = option.pressed_label().as_deref().is_none_or(is_prohibited);
            if !option.can_be_pressed() || is_prohibited { Err(BridgeError::NotWritable) } else { Ok(option) }
        });
        match picked {
            Ok(option) => press(&option.element)?,
            Err(error) => {
                if let Some(menu) = self.list_of(&node) {
                    // SAFETY: nama aksinya CFString.
                    let _ = unsafe { menu.element.perform_action(&CFString::from_static_str("AXCancel")) };
                    // Daftar yang masih menutup menelan tekanan berikutnya.
                    comes_true_within(OPENS, || self.list_of(&node).is_none());
                }
                return Err(error);
            }
        }
        Ok(if comes_true(|| is_chosen(&node.element)) { Outcome::Verified } else { Outcome::Uncertain })
    }

    /// Tombolnya hanya dikirim bila ketikan memang sedang masuk ke kolom ini.
    fn stroke(
        &self,
        node: Node,
        control: &Control,
        stroke: Stroke,
        expect: Option<&Expect>,
        before: &dyn Fn() -> Result<(), BridgeError>,
    ) -> Result<Outcome, BridgeError> {
        if !hand::wait_for_quiet(QUIET, before)? {
            return Err(BridgeError::PersonActive);
        }
        let element = node.element.clone();
        let field = Field::of(node);
        let outcome = self.prove(expect, || {
            before()?;
            field.focus();
            if !comes_true_within(FOCUS, || self.is_typing_into(&field)) {
                return Err(BridgeError::Unproven);
            }
            let node = self.unchanged(Node::read(element)?, control)?;
            if hand::is_secret_input() {
                return Err(BridgeError::SecretField);
            }
            if stroke == Stroke::Enter {
                let (enters, around) = self.entering(&node);
                judge_enter(enters.as_deref(), around.as_ref()).map_err(|_| BridgeError::Moved)?;
            }
            before()?;
            if hand::is_touched() {
                return Err(BridgeError::PersonActive);
            }
            // Penilaiannya memakan waktu, dan aplikasinya bisa memindahkan fokusnya sendiri.
            if !self.is_typing_into(&field) {
                return Err(BridgeError::Unproven);
            }
            let hand = Hand { pid: self.pid, reach: self.reach };
            if hand.stroke(stroke) { Ok(()) } else { Err(BridgeError::TargetUnavailable) }
        })?;
        let moves = matches!(stroke, Stroke::Tab | Stroke::BackTab);
        let has_left = || moves && comes_true(|| !self.is_typing_into(&field));
        Ok(if outcome == Outcome::Verified || has_left() { Outcome::Verified } else { Outcome::Uncertain })
    }

    /// Kontrol yang sama, di situs yang sama, dibaca lagi tepat sebelum diubah.
    fn unchanged(&self, node: Node, control: &Control) -> Result<Node, BridgeError> {
        let mut node = Node::read(node.element)?;
        if control.origin.is_some() {
            node.origin = page_of(&node.element).and_then(|page| site_of(&page)).map(Into::into);
        }
        let is_same = node.is(control)
            && !node.is_secret
            && self.is_theirs(&node.element)
            && self.is_still_open(&node.element, control.window.as_deref());
        if is_same { Ok(node) } else { Err(BridgeError::Moved) }
    }

    /// Aplikasi sering menyimpan jendela yang sudah ditutup, dan tombol di dalamnya tetap bekerja bila ditekan.
    fn is_still_open(&self, element: &Element, title: Option<&str>) -> bool {
        let Ok(windows) = self.windows(title) else { return false };
        let mut place = parent(element);
        for _ in 0..DEPTH {
            let Some(outer) = place else { return false };
            if windows.iter().any(|(_, window)| *window == outer) {
                return true;
            }
            place = parent(&outer);
        }
        false
    }

    fn may_press(&self, node: &Node) -> bool {
        let label = node.pressed_label();
        let around = self.around(node, label.as_deref().unwrap_or_default());
        node.can_be_pressed() && judge_press(label.as_deref(), around.as_ref()).is_ok()
    }

    fn write(&self, node: &Node, value: &str) -> Result<Outcome, BridgeError> {
        // SAFETY: AXValue pada kontrol teks menerima CFString.
        let result = unsafe {
            node.element
                .set_attribute_value(&CFString::from_static_str("AXValue"), &CFString::from_str(value))
        };
        is_refused(result)?;
        let is_written = || text(&node.element, "AXValue") == Ok(Some(value.to_owned()));
        Ok(if comes_true(is_written) { Outcome::Verified } else { Outcome::Uncertain })
    }

    pub fn focus(
        &self,
        title: Option<&str>,
        patience: Duration,
        before: &dyn Fn() -> Result<(), BridgeError>,
    ) -> Result<Outcome, BridgeError> {
        let mut windows = self.windows(title)?;
        let is_ambiguous = title.is_some() && windows.len() > 1;
        let window = windows.pop().ok_or(BridgeError::NotFound)?.1;
        if is_ambiguous {
            return Err(BridgeError::Ambiguous);
        }
        before()?;
        if title.is_some() {
            // SAFETY: nama aksinya CFString.
            is_refused(unsafe { window.perform_action(&CFString::from_static_str("AXRaise")) })?;
        }
        // SAFETY: AXFrontmost menerima CFBoolean.
        let result = unsafe {
            self.app.set_attribute_value(&CFString::from_static_str("AXFrontmost"), CFBoolean::new(true))
        };
        if title.is_none() {
            is_refused(result)?;
        }
        let is_in_front = || {
            let front = attribute(&self.app, "AXFrontmost").ok().flatten();
            front.is_some_and(|front| front.downcast_ref::<CFBoolean>().is_some_and(CFBoolean::as_bool))
                && self.is_main(title)
        };
        Ok(if comes_true_within(patience, is_in_front) { Outcome::Verified } else { Outcome::Uncertain })
    }
}

/// `other` juga cocok dengan penunjuk ini.
fn covers(control: &Control, other: &Control) -> bool {
    let is_same = |wanted: &Option<String>, seen: &Option<String>| wanted.is_none() || wanted == seen;
    control.kind == other.kind
        && is_same(&control.identifier, &other.identifier)
        && is_same(&control.label, &other.label)
        && is_same(&control.window, &other.window)
        && is_same(&control.origin, &other.origin)
}

fn only(mut found: Vec<Node>) -> Result<Node, BridgeError> {
    let node = found.pop().ok_or(BridgeError::NotFound)?;
    if found.is_empty() { Ok(node) } else { Err(BridgeError::Ambiguous) }
}

fn press(element: &Element) -> Result<(), BridgeError> {
    // SAFETY: nama aksinya CFString.
    match unsafe { element.perform_action(&CFString::from_static_str("AXPress")) } {
        // Tombolnya baru saja terbaca, jadi yang hilang bisa hilang karena tekanannya. Galat tentang atribut tidak
        // mengatakan apa pun tentang tekanannya, dan pernah datang sesudah tombolnya bekerja.
        AXError::InvalidUIElement | AXError::AttributeUnsupported => Ok(()),
        result => is_refused(result),
    }
}

/// Halaman web terdekat yang memuatnya.
fn page_of(element: &Element) -> Option<Element> {
    let mut place = parent(element)?;
    for _ in 0..DEPTH {
        if text(&place, "AXRole").ok().flatten().as_deref() == Some(PAGE) {
            return Some(place);
        }
        place = parent(&place)?;
    }
    None
}

/// Situs sebuah halaman, dari alamat yang disebut halamannya sendiri. Judul dan tulisannya tidak dipakai.
fn site_of(page: &AXUIElement) -> Option<String> {
    origin_of(&address_of(page)?)
}

fn address_of(page: &AXUIElement) -> Option<String> {
    let address = attribute(page, "AXURL").ok().flatten()?;
    let address = address.downcast_ref::<CFURL>().map(|url| url.string().to_string());
    address.or_else(|| text(page, "AXURL").ok().flatten())
}

/// Kosong bila elemen ini bukan jendela atau dialog, melainkan bagian di dalamnya.
fn frame_of(element: &AXUIElement) -> Option<Frame> {
    let word = |name| text(element, name).ok().flatten().unwrap_or_default();
    let (role, subrole) = (word("AXRole"), word("AXSubrole"));
    let is_dialog = matches!(&*role, "AXSheet" | "AXPopover")
        || matches!(
            &*subrole,
            "AXDialog"
                | "AXSystemDialog"
                | "AXApplicationDialog"
                | "AXApplicationAlertDialog"
                | "AXApplicationAlert"
        )
        || attribute(element, "AXModal")
            .ok()
            .flatten()
            .is_some_and(|modal| modal.downcast_ref::<CFBoolean>().is_some_and(CFBoolean::as_bool));
    if is_dialog { Some(Frame::Dialog) } else { (role == "AXWindow").then_some(Frame::Window) }
}

fn area_of(element: &AXUIElement) -> Option<Area> {
    let value = |name| attribute(element, name).ok().flatten()?.downcast::<AXValue>().ok();
    let (at, size) = (value("AXPosition")?, value("AXSize")?);
    let (mut corner, mut span) = (CGPoint::ZERO, CGSize::ZERO);
    // SAFETY: tiap jenis ditulis ke struktur yang sesuai, dan keduanya hidup selama pemanggilannya.
    let is_known = unsafe {
        at.value(AXValueType::CGPoint, NonNull::from(&mut corner).cast())
            && size.value(AXValueType::CGSize, NonNull::from(&mut span).cast())
    };
    let is_visible = span.width > 0. && span.height > 0.;
    (is_known && is_visible).then_some(Area {
        x: corner.x,
        y: corner.y,
        width: span.width,
        height: span.height,
    })
}

fn parent(element: &AXUIElement) -> Option<Element> {
    attribute(element, "AXParent").ok().flatten()?.downcast().ok()
}

pub fn comes_true(is_true: impl Fn() -> bool) -> bool {
    comes_true_within(PROOF, is_true)
}

pub fn comes_true_within(patience: Duration, is_true: impl Fn() -> bool) -> bool {
    let since = Instant::now();
    loop {
        if is_true() {
            return true;
        }
        if since.elapsed() >= patience {
            return false;
        }
        thread::sleep(LOOK_AGAIN);
    }
}

/// Hanya galat yang pasti berarti "tidak dijalankan" yang dikembalikan. Aplikasi yang tidak menjawab mungkin sudah
/// menjalankannya, jadi hasilnya ditentukan pemeriksaan sesudahnya.
fn is_refused(result: AXError) -> Result<(), BridgeError> {
    match result {
        AXError::APIDisabled => Err(BridgeError::PermissionMissing),
        AXError::InvalidUIElement => Err(BridgeError::NotFound),
        AXError::ActionUnsupported
        | AXError::AttributeUnsupported
        | AXError::IllegalArgument
        | AXError::NotImplemented => Err(BridgeError::NotWritable),
        _ => Ok(()),
    }
}

fn owner(element: &AXUIElement) -> Option<i32> {
    let mut pid = 0;
    // SAFETY: `pid` hidup selama pemanggilan.
    let result = unsafe { element.pid(NonNull::from(&mut pid)) };
    (result == AXError::Success).then_some(pid)
}

fn attribute(element: &AXUIElement, name: &'static str) -> Result<Option<CFRetained<CFType>>, BridgeError> {
    let mut value: *const CFType = ptr::null();
    // SAFETY: `value` hidup selama pemanggilan dan hanya diisi bila hasilnya Success.
    let result =
        unsafe { element.copy_attribute_value(&CFString::from_static_str(name), NonNull::from(&mut value)) };
    if matches!(result, AXError::NoValue | AXError::AttributeUnsupported) {
        return Ok(None);
    }
    check(result)?;
    // SAFETY: aturan "Copy" Core Foundation memberi kepemilikan nilai ini kepada pemanggil.
    Ok(NonNull::new(value.cast_mut()).map(|value| unsafe { CFRetained::from_raw(value) }))
}

fn text(element: &AXUIElement, name: &'static str) -> Result<Option<String>, BridgeError> {
    Ok(attribute(element, name)?.as_ref().and_then(string))
}

fn number(element: &AXUIElement, name: &'static str) -> Option<i64> {
    attribute(element, name).ok().flatten()?.downcast_ref::<CFNumber>()?.as_i64()
}

fn string(value: &CFRetained<CFType>) -> Option<String> {
    value.downcast_ref::<CFString>().map(ToString::to_string)
}

fn children(value: CFRetained<CFType>) -> Vec<Element> {
    let Ok(array) = value.downcast::<CFArray>() else { return Vec::new() };
    objects(array).into_iter().filter_map(|item| item.downcast::<AXUIElement>().ok()).collect()
}

fn objects(array: CFRetained<CFArray>) -> Vec<CFRetained<CFType>> {
    // SAFETY: isi CFArray dari Accessibility selalu tipe Core Foundation. Tiap isinya diperiksa saat downcast.
    let array = unsafe { CFRetained::cast_unchecked::<CFArray<CFType>>(array) };
    array.iter().collect()
}

fn check(result: AXError) -> Result<(), BridgeError> {
    match result {
        AXError::Success => Ok(()),
        AXError::APIDisabled => Err(BridgeError::PermissionMissing),
        AXError::InvalidUIElement => Err(BridgeError::NotFound),
        _ => Err(BridgeError::TargetUnavailable),
    }
}
