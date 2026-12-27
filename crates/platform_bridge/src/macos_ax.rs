//! Kontrol di jendela aplikasi lain, lewat Accessibility.
#![expect(unsafe_code, reason = "AXUIElement hanya tersedia lewat C")]

use std::{
    ptr::{self, NonNull},
    thread,
    time::{Duration, Instant},
};

use cosmus_approval::{
    Action, Around, Control, ControlKind, Frame, SeenElement, is_prohibited, judge_press, needs_window,
};
use cosmus_domain::{
    automation::{LABEL_CHARS, READ_CHARS},
    is_readable, trimmed,
};
use objc2_application_services::{
    AXCopyMultipleAttributeOptions, AXError, AXIsProcessTrusted, AXIsProcessTrustedWithOptions, AXUIElement,
    kAXTrustedCheckOptionPrompt,
};
use objc2_core_foundation::{CFArray, CFBoolean, CFDictionary, CFRetained, CFString, CFType};

use crate::{BridgeError, Outcome, Permission};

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
    /// Judul jendelanya, diisi saat dicari.
    window: String,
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
            window: String::new(),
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
            && control.label.as_ref().is_none_or(|label| self.label().as_ref() == Some(label))
    }

    fn can_be_set(&self) -> bool {
        let mut settable = 0;
        // SAFETY: `settable` hidup selama pemanggilan.
        let result = unsafe {
            self.element
                .is_attribute_settable(&CFString::from_static_str("AXValue"), NonNull::from(&mut settable))
        };
        self.is_enabled && result == AXError::Success && settable != 0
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
}

impl Screen {
    pub fn of(pid: i32) -> Result<Self, BridgeError> {
        // SAFETY: PID apa pun diterima. PID yang tidak ada menghasilkan galat pada pemanggilan berikutnya.
        let app = unsafe { AXUIElement::new_application(pid) };
        // SAFETY: elemennya sah dan batas waktunya positif.
        check(unsafe { app.set_messaging_timeout(REPLY_SECONDS) })?;
        Ok(Self { app, pid })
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
    fn visit(&self, window: Option<&str>, mut see: impl FnMut(&str, Node)) -> Result<(), BridgeError> {
        let since = Instant::now();
        let mut seen = 0;
        for (title, window) in self.windows(window)? {
            let mut queue = vec![window];
            while let Some(element) = queue.pop() {
                seen += 1;
                if seen > ELEMENTS || since.elapsed() > SEARCH {
                    return Err(BridgeError::TargetUnavailable);
                }
                if owner(&element) != Some(self.pid) {
                    continue;
                }
                let mut node = match Node::read(element) {
                    Ok(node) => node,
                    // Sudah hilang, atau titipan yang ditolak OS. Yang tidak terbaca juga tidak bisa ditunjuk.
                    Err(BridgeError::NotFound | BridgeError::PermissionMissing) => continue,
                    Err(error) => return Err(error),
                };
                queue.extend(std::mem::take(&mut node.children).into_iter().rev());
                see(&title, node);
            }
        }
        Ok(())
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
                let is_theirs = owner(&node.element) == Some(self.pid);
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
        let mut place = parent(&node.element)?;
        let mut frame = None;
        for _ in 0..DEPTH {
            frame = frame_of(&place);
            if frame.is_some() {
                break;
            }
            place = parent(&place)?;
        }
        let frame = frame?;
        // Jendela dengan tulisan terlalu banyak tidak dibaca sebagian, supaya yang terlewat tidak dianggap tidak ada.
        let is_needed = frame == Frame::Dialog || needs_window(name);
        let texts = if is_needed { self.texts(place).unwrap_or_default() } else { Vec::new() };
        Some(Around { frame, texts })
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
            if owner(&element) != Some(self.pid) {
                continue;
            }
            let node = match Node::read(element) {
                Ok(node) => node,
                Err(BridgeError::NotFound | BridgeError::PermissionMissing) => continue,
                Err(_) => return None,
            };
            queue.extend(node.children);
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
        let Some(control) = action.control() else {
            let window = if let Action::Focus { window } = action { window.as_deref() } else { None };
            let count = self.windows(window)?.len();
            let matches = if window.is_some() { count } else { count.min(1) };
            return Ok(SeenElement {
                matches,
                is_secret: false,
                can_do: true,
                label: None,
                window: window.map(ToOwned::to_owned),
                around: None,
                spot: None,
            });
        };
        let found = self.find(control)?;
        let first = found.first();
        let is_press = action.is_press();
        let label = first.and_then(|node| if is_press { node.pressed_label() } else { node.label() });
        let around = first.filter(|_| is_press);
        let around = around.and_then(|node| self.around(node, label.as_deref().unwrap_or_default()));
        Ok(SeenElement {
            matches: found.len(),
            is_secret: found.iter().any(|node| node.is_secret),
            can_do: first.is_some_and(|node| match action {
                Action::SetText { .. } => node.can_be_set(),
                Action::Invoke { .. } => node.can_be_pressed(),
                _ => true,
            }),
            label,
            window: first.map(|node| node.window.clone()),
            around,
            spot: None,
        })
    }

    /// Kontrol yang bisa ditunjuk dengan pasti. Judul jendela hanya ikut bila tanpa itu ada yang kembar.
    pub fn controls(&self) -> Result<Vec<Control>, BridgeError> {
        let mut all = Vec::new();
        self.visit(None, |window, node| {
            let Some(kind) = node.kind.filter(|_| !node.is_secret && !node.is_chrome) else { return };
            let is_clear = |name: &String| is_readable(name, LABEL_CHARS);
            // Sebagian aplikasi menamai teks dengan isinya sendiri.
            let is_content = |label: &String| {
                kind == ControlKind::Text && text(&node.element, "AXValue") == Ok(Some(label.clone()))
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
                self.write(&unchanged(node, control)?, value)
            }
            Action::Invoke { expect, .. } => {
                if !self.may_press(&node) {
                    return Err(BridgeError::NotWritable);
                }
                // Tulisan yang sudah ada sebelum ditekan tidak membuktikan apa pun.
                let is_there = || {
                    expect.as_ref().is_some_and(|expect| {
                        let found = self.find(&expect.control).unwrap_or_default();
                        matches!(&found[..], [only] if !only.is_secret
                            && text(&only.element, "AXValue") == Ok(Some(expect.text.clone())))
                    })
                };
                let was_there = is_there();
                before()?;
                // Selama membaca keadaan awalnya, tombolnya bisa berganti nama atau mati, dan dialognya bisa berganti isi.
                let node = unchanged(node, control)?;
                if !self.may_press(&node) {
                    return Err(BridgeError::Moved);
                }
                // SAFETY: nama aksinya CFString.
                let result = unsafe { node.element.perform_action(&CFString::from_static_str("AXPress")) };
                is_refused(result)?;
                let is_provable = expect.is_some() && !was_there;
                Ok(if is_provable && comes_true(is_there) { Outcome::Verified } else { Outcome::Uncertain })
            }
            _ => {
                before()?;
                let text = text(&node.element, "AXValue")?.ok_or(BridgeError::NotFound)?;
                // Satu karakter lebih, supaya penyimpan tahu teksnya terpotong.
                Ok(Outcome::Read(text.chars().take(READ_CHARS + 1).collect()))
            }
        }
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
            let main = || {
                let main =
                    attribute(&self.app, "AXMainWindow").ok().flatten()?.downcast::<AXUIElement>().ok()?;
                text(&main, "AXTitle").ok().flatten()
            };
            front.is_some_and(|front| front.downcast_ref::<CFBoolean>().is_some_and(CFBoolean::as_bool))
                && title.is_none_or(|title| main().as_deref().map(trimmed) == Some(title))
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
}

/// Kontrol yang sama, dibaca lagi tepat sebelum diubah.
fn unchanged(node: Node, control: &Control) -> Result<Node, BridgeError> {
    let node = Node::read(node.element)?;
    if node.is(control) && !node.is_secret { Ok(node) } else { Err(BridgeError::Moved) }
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
