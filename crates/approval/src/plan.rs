//! Rencana satu run: aplikasi, kontrol, dan nilai literalnya. Persetujuan mengikat digest-nya.

use std::fmt;

use cosmus_domain::{
    address::is_public_host,
    automation::{
        ADDRESS_CHARS, ActionKey, FILE_BYTES, LABEL_CHARS, LONGEST_APPEAR_SECONDS, MENU_NAMES, Platform,
        READ_CHARS, Risk, SCROLL_PAGES, STEPS_PER_RUN, TOUR_NAMES, TOUR_PAGES, TYPED_CHARS, VALUE_CHARS,
    },
    is_readable,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::{
    Digest, canonical, is_prohibited,
    risk::{holds_a_secret, is_no_place, is_prohibited_menu, looks_same, plain, stays_local, words},
    standing,
};

/// Penanda tangan binari yang diverifikasi OS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Signer {
    /// Bagian dari macOS.
    Apple,
    /// Team ID pengembang.
    Team(String),
}

impl Signer {
    pub fn parse(text: &str) -> Option<Self> {
        if text == "apple" {
            return Some(Self::Apple);
        }
        let team = text.strip_prefix("team:")?;
        let is_team = team.len() == 10 && team.bytes().all(|c| c.is_ascii_digit() || c.is_ascii_uppercase());
        is_team.then(|| Self::Team(team.into()))
    }
}

impl fmt::Display for Signer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Apple => f.write_str("apple"),
            Self::Team(team) => write!(f, "team:{team}"),
        }
    }
}

impl TryFrom<String> for Signer {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::parse(&text).ok_or("penanda tangan tidak dikenal")
    }
}

impl From<Signer> for String {
    fn from(signer: Signer) -> Self {
        signer.to_string()
    }
}

/// Identitas aplikasi. Nama dan judul jendela tidak dipakai, karena bisa ditiru.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    #[serde(with = "platform")]
    pub platform: Platform,
    /// Bundle ID di macOS.
    pub id: String,
    pub signer: Signer,
}

impl App {
    /// ID ini ikut membentuk syarat penanda tangan, jadi karakternya dibatasi.
    pub fn is_valid_id(id: &str) -> bool {
        (3..=155).contains(&id.len())
            && id.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
    }
}

mod platform {
    use cosmus_domain::automation::Platform;
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    pub fn serialize<S: Serializer>(platform: &Platform, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(platform.as_str())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Platform, D::Error> {
        let word = String::deserialize(deserializer)?;
        Platform::parse(&word).ok_or_else(|| D::Error::custom("platform tidak dikenal"))
    }
}

/// Aplikasi yang diizinkan, seperti saat rencananya dibuat.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    pub id: String,
    /// Nama yang dilihat orang di sheet persetujuan.
    pub name: String,
    pub app: App,
    pub grant_version: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ControlKind {
    /// Satu baris.
    TextField,
    TextArea,
    /// Teks yang hanya bisa dibaca.
    Text,
    Button,
    CheckBox,
    /// Tombol yang membuka daftar pilihan dan menampilkan yang terpilih.
    PopUp,
}

impl ControlKind {
    pub const fn is_field(self) -> bool {
        matches!(self, Self::TextField | Self::TextArea)
    }

    pub const fn is_multiline(self) -> bool {
        matches!(self, Self::TextArea)
    }

    pub const fn is_pressable(self) -> bool {
        matches!(self, Self::Button | Self::CheckBox)
    }
}

/// Penunjuk satu kontrol. Semua bagian yang terisi harus cocok persis, dan harus tepat satu yang cocok.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Control {
    pub kind: ControlKind,
    /// Penanda dari pembuat aplikasi, tidak tampil di layar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub identifier: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Judul jendelanya.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
    /// Situs yang memuatnya, dalam bentuk [`origin_of`]. Kosong untuk kontrol di luar halaman web.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
}

/// Bentuk tunggal dari situs sebuah alamat: `https`, nama hostnya, dan nomor portnya bila bukan 443. Alamat yang tidak
/// jelas menunjuk ke mana tidak punya situs.
pub fn origin_of(address: &str) -> Option<String> {
    let (scheme, rest) = address.split_once("://")?;
    let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let place = rest[..end].to_ascii_lowercase();
    let (host, port) = match place.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (&*place, None),
    };
    let is_label = |part: &str| {
        !part.is_empty()
            && !part.starts_with('-')
            && !part.ends_with('-')
            && part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
    };
    let is_host = host.len() <= 253 && host.contains('.') && host.split('.').all(is_label);
    if !scheme.eq_ignore_ascii_case("https") || !is_host {
        return None;
    }
    let is_number = |port: &str| !port.is_empty() && port.bytes().all(|c| c.is_ascii_digit());
    match port {
        None => Some(format!("https://{host}")),
        Some(port) if is_number(port) => match port.parse::<u16>().ok()? {
            0 => None,
            443 => Some(format!("https://{host}")),
            port => Some(format!("https://{host}:{port}")),
        },
        Some(_) => None,
    }
}

/// Bentuk tunggal alamat sebuah halaman, atau kosong bila alamat itu tidak boleh dibuka. Karakter dan segmen yang dibaca
/// berbeda oleh browser ditolak, supaya yang disetujui orangnya persis yang dibuka.
pub fn page_of(address: &str) -> Option<String> {
    let is_plain = |c: u8| c.is_ascii_graphic() && !br#""<>\^`{|}"#.contains(&c);
    if address.len() > ADDRESS_CHARS || !address.bytes().all(is_plain) {
        return None;
    }
    let (site, rest) = (origin_of(address)?, rest_of(address));
    let host = site.strip_prefix("https://")?;
    let path = &rest[..rest.find(['?', '#']).unwrap_or(rest.len())];
    let is_step = |step: &str| !matches!(&*step.to_ascii_lowercase().replace("%2e", "."), "." | "..");
    let is_code = |code: &str| code.get(..2).is_some_and(|code| code.bytes().all(|c| c.is_ascii_hexdigit()));
    let is_clear = is_public_host(host.split(':').next()?)
        && path.split('/').all(is_step)
        && rest.split('%').skip(1).all(is_code)
        && rest.matches('#').count() <= 1;
    let gap = if path.starts_with('/') { "" } else { "/" };
    let page = format!("{site}{gap}{rest}");
    (is_clear && page.len() <= ADDRESS_CHARS).then_some(page)
}

/// Yang sesudah nama hostnya.
fn rest_of(address: &str) -> &str {
    let rest = address.split_once("://").map_or("", |(_, rest)| rest);
    &rest[rest.find(['/', '?', '#']).unwrap_or(rest.len())..]
}

/// `shown`, alamat yang disebut browsernya, adalah halaman di `page`. Bagian sesudah `#` tidak dilihat, karena letaknya di
/// dalam halaman yang sama.
pub fn is_same_page(page: &str, shown: &str) -> bool {
    let place = |address: &str| {
        let rest = rest_of(address);
        let rest = &rest[..rest.find('#').unwrap_or(rest.len())];
        origin_of(address).map(|site| (site, rest.trim_end_matches('/').to_owned()))
    };
    place(page).is_some_and(|page| place(shown) == Some(page))
}

/// Kedua alamat berada di situs yang sama. Banyak situs mengalihkan alamatnya ke nama yang sama dengan `www.`.
pub fn is_same_site(page: &str, shown: &str) -> bool {
    let site = |address: &str| origin_of(address).map(|site| site.replacen("https://www.", "https://", 1));
    site(page).is_some_and(|page| site(shown) == Some(page))
}

impl Control {
    fn has_exact_origin(&self) -> bool {
        self.origin.as_ref().is_none_or(|origin| origin_of(origin).as_ref() == Some(origin))
    }

    fn holds_a_secret(&self) -> bool {
        [&self.label, &self.identifier].into_iter().flatten().any(|name| holds_a_secret(name))
    }

    fn is_clear(&self) -> bool {
        let is_named = self.identifier.is_some() || self.label.is_some();
        is_named
            && [&self.identifier, &self.label, &self.window]
                .into_iter()
                .flatten()
                .all(|text| is_readable(text, LABEL_CHARS))
    }
}

/// Yang harus terbaca setelah sebuah tombol ditekan supaya efeknya disebut terverifikasi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expect {
    pub control: Control,
    pub text: String,
}

/// Satu tulisan yang tampil di layar, untuk aplikasi yang tidak menyebutkan kontrolnya. Harus tepat satu yang cocok.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub text: String,
    /// Judul jendelanya. Tanpa ini, aplikasinya harus punya tepat satu jendela.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<String>,
}

impl Mark {
    fn is_clear(&self) -> bool {
        // Tulisan yang hanya berisi tanda baca cocok dengan apa saja.
        !words(&self.text).is_empty() && is_readable(&self.text, LABEL_CHARS) && is_clear_window(&self.window)
    }
}

fn is_clear_window(window: &Option<String>) -> bool {
    window.as_deref().is_none_or(|title| is_readable(title, LABEL_CHARS))
}

/// Letak kolom terhadap tulisan yang menandainya.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Place {
    /// Tulisannya ada di dalam kolom, seperti "Tulis pesan".
    On,
    Right,
    Below,
}

/// Bagian jendela yang digulir, menurut lebarnya. Daftar dan isinya sering bergulir sendiri-sendiri.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pane {
    Left,
    Middle,
    Right,
}

/// Letak yang belum terlihat terhadap layar pertamanya.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Way {
    /// Yang lebih lama di sebuah percakapan.
    Up,
    Down,
}

/// Tombol papan ketik yang boleh ditekan. Yang lain, juga kombinasinya, tidak ada.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stroke {
    Tab,
    /// Shift dan Tab, ke kolom sebelumnya.
    BackTab,
    Enter,
    Escape,
}

/// Pintasan yang artinya sama di hampir semua aplikasi. Menempel dan menyalin tidak ikut, karena papan klip bisa berisi
/// apa saja.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shortcut {
    New,
    Open,
    Save,
    Find,
    SelectAll,
    Undo,
    Redo,
}

impl Shortcut {
    pub const ALL: [Self; 7] =
        [Self::New, Self::Open, Self::Save, Self::Find, Self::SelectAll, Self::Undo, Self::Redo];
}

/// Dokumen yang hanya menampilkan isinya. Yang bisa memuat makro, skrip, atau program lain tidak ikut.
const DOCUMENTS: &[&str] = &[
    "pdf", "txt", "md", "csv", "tsv", "rtf", "docx", "xlsx", "pptx", "odt", "ods", "odp", "png", "jpg",
    "jpeg", "heic", "gif", "webp", "tiff",
];
const PATH_CHARS: usize = 1_024;

/// Satu berkas seperti saat dipilih orangnya.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Document {
    pub path: String,
    pub bytes: u64,
    /// 64 digit heksadesimal kecil dari seluruh isinya.
    pub sha256: String,
}

impl Document {
    pub fn name(&self) -> &str {
        self.path.rsplit('/').next().unwrap_or_default()
    }

    pub fn is_allowed(&self) -> bool {
        let kind = self.name().rsplit_once('.').filter(|(name, _)| !name.is_empty());
        let is_document = kind.is_some_and(|(_, kind)| DOCUMENTS.contains(&&*kind.to_ascii_lowercase()));
        let mut parts = self.path.split('/');
        let is_absolute = parts.next() == Some("") && parts.all(|part| !matches!(part, "" | "." | ".."));
        is_document
            && is_absolute
            && is_readable(&self.path, PATH_CHARS)
            && (1..=FILE_BYTES).contains(&self.bytes)
            && Digest::parse(&self.sha256).is_some()
    }
}

/// Daftar tertutup. Tidak ada perintah bebas atau argumen. Berkas dan situs hanya yang dipilih orangnya.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "key", deny_unknown_fields)]
pub enum Action {
    #[serde(rename = "app.launch")]
    Launch,
    #[serde(rename = "window.focus")]
    Focus {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<String>,
    },
    #[serde(rename = "ui.read")]
    Read { control: Control },
    #[serde(rename = "ui.set_text")]
    SetText { control: Control, value: String },
    #[serde(rename = "ui.invoke")]
    Invoke {
        control: Control,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expect: Option<Expect>,
    },
    /// Semua tulisan di satu jendela.
    #[serde(rename = "screen.read")]
    ScreenRead {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<String>,
    },
    /// Klik di `place`, lalu ketik. Isi yang sudah ada tidak dihapus.
    #[serde(rename = "screen.type")]
    ScreenType { mark: Mark, place: Place, value: String },
    #[serde(rename = "screen.press")]
    ScreenPress {
        mark: Mark,
        /// Tulisan yang baru muncul bila berhasil.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expect: Option<String>,
    },
    /// Menekan di `from`, membawanya ke `to`, lalu melepasnya di sana.
    #[serde(rename = "screen.drag")]
    ScreenDrag {
        from: Mark,
        to: Mark,
        /// Tulisan yang baru muncul bila berhasil.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expect: Option<String>,
    },
    /// Membaca paling banyak `pages` layar dari satu jendela, dengan menggulir di antaranya.
    #[serde(rename = "screen.scroll")]
    ScreenScroll {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        pane: Pane,
        way: Way,
        pages: u8,
    },
    /// Mengklik tiap nama di daftar sebelah kiri, lalu membaca isinya di sebelah kanan. Hanya nama yang tertulis di sini
    /// yang pernah diklik.
    #[serde(rename = "screen.tour")]
    ScreenTour {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        names: Vec<String>,
        way: Way,
        /// Layar yang dibaca dari tiap percakapan.
        pages: u8,
    },
    /// Membuka percakapan `name`, menulis tepat `value` di kolom pesannya, lalu menekan Enter sekali. Tidak dikirim bila
    /// judul percakapan atau isi kolomnya tidak persis seperti ini.
    #[serde(rename = "screen.reply")]
    ScreenReply {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        name: String,
        value: String,
    },
    /// Membuka daftar pilihannya, lalu memilih tepat satu butir bernama `choice`.
    #[serde(rename = "ui.select")]
    Select { control: Control, choice: String },
    /// Butir di bilah menu, dengan nama tiap tingkatnya. `window` adalah jendela yang harus sedang utama.
    #[serde(rename = "ui.menu")]
    Menu {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        path: Vec<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expect: Option<Expect>,
    },
    /// Mengarahkan papan ketik ke `control`, lalu menekan satu tombol di sana.
    #[serde(rename = "ui.key")]
    Key {
        control: Control,
        stroke: Stroke,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expect: Option<Expect>,
    },
    #[serde(rename = "ui.shortcut")]
    Shortcut {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        window: Option<String>,
        shortcut: Shortcut,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        expect: Option<Expect>,
    },
    /// Tidak dibuka bila isinya bukan lagi yang dipilih orangnya.
    #[serde(rename = "app.open_file")]
    OpenFile { file: Document },
    /// Alamat yang ditulis orangnya, dalam bentuk [`page_of`].
    #[serde(rename = "app.open_url")]
    OpenUrl { address: String },
}

impl Action {
    pub const fn key(&self) -> ActionKey {
        match self {
            Self::Launch => ActionKey::Launch,
            Self::Focus { .. } => ActionKey::Focus,
            Self::Read { .. } => ActionKey::Read,
            Self::SetText { .. } => ActionKey::SetText,
            Self::Invoke { .. } => ActionKey::Invoke,
            Self::ScreenRead { .. } => ActionKey::ScreenRead,
            Self::ScreenType { .. } => ActionKey::ScreenType,
            Self::ScreenPress { .. } => ActionKey::ScreenPress,
            Self::ScreenDrag { .. } => ActionKey::ScreenDrag,
            Self::ScreenScroll { .. } => ActionKey::ScreenScroll,
            Self::ScreenTour { .. } => ActionKey::ScreenTour,
            Self::ScreenReply { .. } => ActionKey::ScreenReply,
            Self::Select { .. } => ActionKey::Select,
            Self::Menu { .. } => ActionKey::Menu,
            Self::Key { .. } => ActionKey::Key,
            Self::Shortcut { .. } => ActionKey::Shortcut,
            Self::OpenFile { .. } => ActionKey::OpenFile,
            Self::OpenUrl { .. } => ActionKey::OpenUrl,
        }
    }

    pub const fn control(&self) -> Option<&Control> {
        match self {
            Self::Read { control }
            | Self::SetText { control, .. }
            | Self::Invoke { control, .. }
            | Self::Select { control, .. }
            | Self::Key { control, .. } => Some(control),
            _ => None,
        }
    }

    /// Membuka aplikasinya bila belum berjalan, dan tidak menunjuk tempat apa pun di layar.
    pub const fn opens(&self) -> bool {
        matches!(self, Self::Launch | Self::OpenFile { .. } | Self::OpenUrl { .. })
    }

    /// Bekerja di dalam satu situs yang disebut namanya.
    pub fn is_on_site(&self) -> bool {
        self.control().is_some_and(|control| control.origin.is_some())
    }

    /// Boleh dipilih model di sesi Kendali AI. Yang tidak ikut selalu butuh jawaban orangnya untuk tiap langkah.
    pub fn may_be_steered(&self) -> bool {
        ActionKey::CONTROL.contains(&self.key()) && (!self.is_on_site() || self.risk().is_read_only())
    }

    /// Yang harus terbaca sesudahnya, menurut kontrolnya.
    pub const fn expect(&self) -> Option<&Expect> {
        match self {
            Self::Invoke { expect, .. }
            | Self::Menu { expect, .. }
            | Self::Key { expect, .. }
            | Self::Shortcut { expect, .. } => expect.as_ref(),
            _ => None,
        }
    }

    pub const fn mark(&self) -> Option<&Mark> {
        match self {
            Self::ScreenType { mark, .. }
            | Self::ScreenPress { mark, .. }
            | Self::ScreenDrag { from: mark, .. } => Some(mark),
            _ => None,
        }
    }

    /// Nama yang dilihat orang dari yang ditunjuk aksi ini.
    pub fn label(&self) -> Option<&str> {
        let of_mark = || self.mark().map(|mark| mark.text.as_str());
        let of_menu = || match self {
            Self::Menu { path, .. } => path.last().map(String::as_str),
            _ => None,
        };
        self.control().and_then(|control| control.label.as_deref()).or_else(of_mark).or_else(of_menu)
    }

    /// Dilakukan dengan melihat layar, bukan lewat aksesibilitas.
    pub const fn is_on_screen(&self) -> bool {
        matches!(
            self,
            Self::ScreenRead { .. }
                | Self::ScreenType { .. }
                | Self::ScreenPress { .. }
                | Self::ScreenDrag { .. }
                | Self::ScreenScroll { .. }
                | Self::ScreenTour { .. }
                | Self::ScreenReply { .. }
        )
    }

    /// Hasilnya teks dari aplikasinya.
    pub const fn is_reading(&self) -> bool {
        matches!(
            self,
            Self::Read { .. } | Self::ScreenRead { .. } | Self::ScreenScroll { .. } | Self::ScreenTour { .. }
        )
    }

    /// Teks terpanjang yang disimpan dari aksi ini.
    pub fn read_chars(&self) -> usize {
        if let Self::ScreenTour { names, .. } = self { READ_CHARS * names.len().max(1) } else { READ_CHARS }
    }

    /// Bekerja di satu titik jendelanya, jadi jendela itu harus tetap sama sejak ditanyakan.
    pub const fn has_spot(&self) -> bool {
        matches!(
            self,
            Self::ScreenType { .. }
                | Self::ScreenPress { .. }
                | Self::ScreenDrag { .. }
                | Self::ScreenScroll { .. }
                | Self::ScreenTour { .. }
                | Self::ScreenReply { .. }
        )
    }

    /// Menekan sesuatu, sehingga dampaknya ditentukan aplikasinya.
    pub const fn is_press(&self) -> bool {
        matches!(
            self,
            Self::Invoke { .. }
                | Self::ScreenPress { .. }
                | Self::ScreenDrag { .. }
                | Self::Menu { .. }
                | Self::Shortcut { .. }
        )
    }

    /// Menekan sesuatu tanpa menyebut apa yang membuktikan hasilnya. Langkah seperti ini tidak pernah berakhir selesai.
    pub const fn lacks_proof(&self) -> bool {
        matches!(
            self,
            Self::Invoke { expect: None, .. }
                | Self::ScreenPress { expect: None, .. }
                | Self::ScreenDrag { expect: None, .. }
                | Self::Menu { expect: None, .. }
                | Self::Shortcut { expect: None, .. }
                | Self::Key { stroke: Stroke::Enter | Stroke::Escape, expect: None, .. }
        )
    }

    /// Teks yang akan ditulis ke aplikasinya.
    pub const fn value(&self) -> Option<&String> {
        match self {
            Self::SetText { value, .. }
            | Self::ScreenType { value, .. }
            | Self::ScreenReply { value, .. } => Some(value),
            _ => None,
        }
    }

    /// Balasan tidak ikut, karena isinya harus tetap seperti yang diperiksa dan ditunjukkan.
    pub const fn value_mut(&mut self) -> Option<&mut String> {
        match self {
            Self::SetText { value, .. } | Self::ScreenType { value, .. } => Some(value),
            _ => None,
        }
    }

    /// Selalu dihitung dari aksinya. Tidak ada pemanggil yang bisa menurunkannya.
    pub fn risk(&self) -> Risk {
        match self {
            Self::Read { .. } | Self::ScreenRead { .. } => Risk::ReadOnly,
            // Halaman web bisa mengirim yang ditulis begitu ditulis, tanpa tombol apa pun.
            _ if self.is_on_site() => Risk::ExternalSend,
            Self::Launch
            | Self::Focus { .. }
            | Self::SetText { .. }
            | Self::ScreenScroll { .. }
            | Self::Select { .. }
            | Self::Shortcut { .. }
            | Self::Key { stroke: Stroke::Tab | Stroke::BackTab | Stroke::Escape, .. } => Risk::UiWrite,
            Self::Menu { path, .. } if path.last().is_some_and(|name| stays_local(name)) => Risk::UiWrite,
            Self::Invoke { control, .. } if control.label.as_deref().is_some_and(stays_local) => {
                Risk::UiWrite
            }
            // Arti sebuah tombol di gambar tidak bisa diketahui, jadi klik lewat layar selalu dianggap mengirim.
            Self::Invoke { .. }
            | Self::ScreenType { .. }
            | Self::ScreenPress { .. }
            | Self::ScreenDrag { .. }
            | Self::ScreenTour { .. }
            | Self::ScreenReply { .. }
            | Self::Menu { .. }
            | Self::Key { .. }
            // Aplikasi yang menerimanya bisa mengunggahnya.
            | Self::OpenFile { .. }
            // Membuka sebuah alamat bisa langsung menjalankan sesuatu di situsnya.
            | Self::OpenUrl { .. } => Risk::ExternalSend,
        }
    }

    pub fn digest(&self) -> Digest {
        Digest::of(&to_value(self))
    }

    pub fn check(&self) -> Result<(), PlanError> {
        let is_right_kind = match self {
            Self::Launch => true,
            Self::ScreenScroll { pages, .. } if !SCROLL_PAGES.contains(pages) => {
                return Err(PlanError::BadPages);
            }
            Self::ScreenTour { names, pages, .. } if !TOUR_PAGES.contains(pages) || !are_distinct(names) => {
                return Err(if TOUR_PAGES.contains(pages) {
                    PlanError::BadNames
                } else {
                    PlanError::BadPages
                });
            }
            Self::ScreenReply { name, value, .. } if !is_whole_name(name) || !is_typable(value) => {
                return Err(if is_typable(value) { PlanError::BadName } else { PlanError::BadValue });
            }
            Self::ScreenTour { window, .. }
            | Self::ScreenReply { window, .. }
            | Self::Focus { window }
            | Self::ScreenRead { window }
            | Self::ScreenScroll { window, .. } => {
                return if is_clear_window(window) { Ok(()) } else { Err(PlanError::VagueControl) };
            }
            Self::ScreenType { mark, .. } | Self::ScreenPress { mark, .. } if !mark.is_clear() => {
                return Err(PlanError::VagueControl);
            }
            Self::ScreenType { mark, .. } | Self::ScreenPress { mark, .. } if is_prohibited(&mark.text) => {
                return Err(PlanError::Prohibited);
            }
            Self::ScreenDrag { from, to, .. }
                if !from.is_clear()
                    || !to.is_clear()
                    || from.window != to.window
                    || looks_same(&from.text, &to.text) =>
            {
                return Err(PlanError::VagueControl);
            }
            Self::ScreenDrag { from, to, .. } if is_prohibited(&from.text) || is_no_place(&to.text) => {
                return Err(PlanError::Prohibited);
            }
            Self::Menu { window, path, .. } if !is_menu_path(path) || !is_clear_window(window) => {
                return Err(PlanError::VagueControl);
            }
            Self::Shortcut { window, .. } if !is_clear_window(window) => return Err(PlanError::VagueControl),
            Self::Menu { path, .. } if is_prohibited_menu(path) => return Err(PlanError::Prohibited),
            Self::OpenFile { file } if !file.is_allowed() => return Err(PlanError::BadFile),
            Self::OpenUrl { address } if page_of(address).as_ref() != Some(address) => {
                return Err(PlanError::BadAddress);
            }
            Self::ScreenType { .. }
            | Self::ScreenPress { .. }
            | Self::ScreenDrag { .. }
            | Self::Menu { .. }
            | Self::Shortcut { .. }
            | Self::OpenFile { .. }
            | Self::OpenUrl { .. } => true,
            Self::Select { control, .. } => control.kind == ControlKind::PopUp,
            // Di kolom beberapa baris, Tab menulis tab.
            Self::Key { control, stroke: Stroke::Tab | Stroke::BackTab, .. } => {
                control.kind == ControlKind::TextField
            }
            Self::Key { control, .. } => control.kind.is_field(),
            Self::Read { control } => !control.kind.is_pressable(),
            Self::SetText { control, .. } => control.kind.is_field(),
            Self::Invoke { control, .. } => control.kind.is_pressable(),
        };
        if !is_right_kind {
            return Err(PlanError::WrongControl);
        }
        if self.control().is_some_and(|control| !control.is_clear()) {
            return Err(PlanError::VagueControl);
        }
        if let Some(control) = self.control().filter(|_| self.is_on_site()) {
            if !control.has_exact_origin() {
                return Err(PlanError::BadOrigin);
            }
            if self.value().is_some() && control.holds_a_secret() {
                return Err(PlanError::Secret);
            }
            // Bukti dari halaman lain tidak membuktikan apa pun tentang halaman ini.
            if self.expect().is_some_and(|expect| expect.control.origin != control.origin) {
                return Err(PlanError::VagueControl);
            }
        }
        match self {
            Self::Select { choice, .. } if words(choice).is_empty() || !is_readable(choice, LABEL_CHARS) => {
                Err(PlanError::BadValue)
            }
            Self::Select { choice, .. } if is_prohibited(choice) => Err(PlanError::Prohibited),
            Self::Key { stroke: Stroke::Tab | Stroke::BackTab, expect: Some(_), .. } => {
                Err(PlanError::BadValue)
            }
            Self::SetText { control, value } if !is_value(value, control.kind) => Err(PlanError::BadValue),
            Self::Invoke { control, .. } if control.label.as_deref().is_some_and(is_prohibited) => {
                Err(PlanError::Prohibited)
            }
            Self::Invoke { expect: Some(expect), .. }
            | Self::Menu { expect: Some(expect), .. }
            | Self::Key { expect: Some(expect), .. }
            | Self::Shortcut { expect: Some(expect), .. } => expect.check(),
            Self::ScreenType { value, .. } if !is_typable(value) => Err(PlanError::BadValue),
            Self::ScreenPress { expect: Some(text), .. } | Self::ScreenDrag { expect: Some(text), .. }
                if !is_readable(text, LABEL_CHARS) =>
            {
                Err(PlanError::BadValue)
            }
            _ => Ok(()),
        }
    }
}

fn is_menu_path(path: &[String]) -> bool {
    MENU_NAMES.contains(&path.len())
        && path.iter().all(|name| !words(name).is_empty() && is_readable(name, LABEL_CHARS))
}

/// Nama yang sama bentuknya menunjuk baris yang sama, dan nama tanpa huruf atau angka cocok dengan apa saja.
fn are_distinct(names: &[String]) -> bool {
    let is_clear = |name: &String| !words(name).is_empty() && is_readable(name, LABEL_CHARS);
    (1..=TOUR_NAMES).contains(&names.len())
        && names.iter().all(is_clear)
        && names.iter().enumerate().all(|(at, name)| !names[..at].iter().any(|other| looks_same(name, other)))
}

/// Nama yang terpotong bisa milik beberapa orang, dan yang tanpa huruf atau angka cocok dengan apa saja.
fn is_whole_name(name: &str) -> bool {
    let is_cut = name.trim_end().ends_with('…') || name.trim_end().ends_with("..");
    !is_cut && is_readable(name, LABEL_CHARS) && plain(name).contains(char::is_alphanumeric)
}

impl Expect {
    fn check(&self) -> Result<(), PlanError> {
        if self.control.kind.is_pressable() {
            Err(PlanError::WrongControl)
        } else if !self.control.is_clear() {
            Err(PlanError::VagueControl)
        } else if !is_readable(&self.text, LABEL_CHARS) {
            Err(PlanError::BadValue)
        } else {
            Ok(())
        }
    }
}

/// Karakter yang mengubah baris atau menghapus tulisan bisa berarti lain di aplikasi target. Karakter tak terlihat
/// boleh, karena sheet persetujuan mengejanya.
fn is_value(value: &str, kind: ControlKind) -> bool {
    let is_layout = |c| kind.is_multiline() && matches!(c, '\n' | '\t');
    value.chars().count() <= VALUE_CHARS && value.chars().all(|c| !c.is_control() || is_layout(c))
}

/// Baris baru dan tab ditolak, karena Enter bisa mengirim dan Tab memindahkan kolomnya.
fn is_typable(value: &str) -> bool {
    !value.trim().is_empty() && value.chars().count() <= TYPED_CHARS && !value.contains(char::is_control)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub target: Target,
    pub action: Action,
    /// Berapa detik kontrolnya ditunggu. Kosong berarti [`APPEAR_SECONDS`](cosmus_domain::automation::APPEAR_SECONDS).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wait_s: Option<u16>,
    /// Kosong bila nilainya ditulis orang.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken: Option<Taken>,
}

/// Asal nilai yang dibaca COSMUS dari sebuah aplikasi, supaya orang yang menyetujuinya tahu bukan ia yang menulisnya.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Taken {
    pub name: String,
    /// Nomor langkah yang membacanya di workflow.
    pub number: usize,
}

/// Letak sebuah rencana di workflow yang lebih panjang: sisa run yang berhenti, atau tahap yang nilainya baru diketahui
/// sesudah tahap sebelumnya selesai.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// Nomor langkah pertamanya di workflow, dimulai dari 1.
    pub from: usize,
    /// Nomor yang dilewati karena syaratnya tidak terpenuhi, dari yang terkecil.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub skipped: Vec<usize>,
    /// Jumlah langkah workflow-nya.
    pub total: usize,
    /// Semua jawaban pengaju, karena sebagian baru dipakai di tahap berikutnya.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub answers: Vec<String>,
}

impl Part {
    fn numbers(&self) -> impl Iterator<Item = usize> {
        (self.from..=self.total).filter(|number| !self.skipped.contains(number))
    }

    fn check(&self, steps: usize) -> Result<(), PlanError> {
        // Langkah pertamanya sendiri selalu ada.
        let is_in_range = |number: &usize| *number > self.from && *number <= self.total;
        let is_sorted = self.skipped.is_sorted_by(|one, next| one < next);
        let is_sound = self.from >= 1
            && self.total <= STEPS_PER_RUN
            && self.skipped.iter().all(is_in_range)
            && is_sorted
            && self.numbers().count() >= steps;
        let is_short = |answer: &String| answer.chars().count() <= VALUE_CHARS;
        if !is_sound {
            Err(PlanError::StepCount)
        } else if self.answers.len() > STEPS_PER_RUN || !self.answers.iter().all(is_short) {
            Err(PlanError::BadValue)
        } else {
            Ok(())
        }
    }
}

/// Snapshot satu run. Semua nilainya literal, dan tidak ada yang diisi belakangan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub version_id: String,
    pub definition_digest: String,
    pub steps: Vec<Step>,
    /// Kosong bila rencananya memuat seluruh workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub part: Option<Part>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum PlanError {
    #[error("rencana ini tidak dikenali")]
    Unreadable,
    #[error("workflow berisi 1 sampai 20 langkah")]
    StepCount,
    #[error("kontrol atau jendelanya belum jelas")]
    VagueControl,
    #[error("aksi ini tidak bisa dilakukan pada jenis kontrol itu")]
    WrongControl,
    #[error("nilainya terlalu panjang atau berisi karakter yang tidak boleh dikirim")]
    BadValue,
    #[error("tombol ini di luar cakupan COSMUS")]
    Prohibited,
    #[error("identitas aplikasinya tidak sah")]
    BadApp,
    #[error("aplikasi ini tidak dapat diotomasi")]
    Blocked,
    #[error("waktu menunggunya harus 1 sampai 120 detik")]
    BadWait,
    #[error("jumlah layar yang dibaca di luar batasnya")]
    BadPages,
    #[error("sebutkan 1 sampai 10 nama percakapan yang berbeda")]
    BadNames,
    #[error("nama penerimanya terpotong atau tidak terbaca")]
    BadName,
    #[error("berkasnya bukan dokumen yang boleh dibuka, atau terlalu besar")]
    BadFile,
    #[error("alamat situsnya harus https dan lengkap")]
    BadOrigin,
    #[error("alamat yang dibuka harus https, lengkap, dan di internet publik")]
    BadAddress,
    #[error("kolom rahasia di halaman web diisi orangnya sendiri")]
    Secret,
}

impl Plan {
    /// Menolak field yang tidak dikenal, supaya isi yang tidak ikut dihitung digest-nya tidak bisa menumpang.
    pub fn read(text: &str) -> Result<Self, PlanError> {
        let stored: Value = serde_json::from_str(text).map_err(|_| PlanError::Unreadable)?;
        let plan = Self::deserialize(&stored).map_err(|_| PlanError::Unreadable)?;
        if canonical(&to_value(&plan)) == canonical(&stored) { Ok(plan) } else { Err(PlanError::Unreadable) }
    }

    pub fn to_json(&self) -> String {
        canonical(&to_value(self))
    }

    pub fn check(&self) -> Result<(), PlanError> {
        if !(1..=STEPS_PER_RUN).contains(&self.steps.len()) {
            return Err(PlanError::StepCount);
        }
        if let Some(part) = &self.part {
            part.check(self.steps.len())?;
        }
        self.steps.iter().enumerate().try_for_each(|(index, Step { target, action, wait_s, taken })| {
            if !App::is_valid_id(&target.app.id) {
                return Err(PlanError::BadApp);
            }
            // Nilainya hanya bisa berasal dari langkah sebelumnya.
            let is_from_before = |taken: &Taken| {
                (1..self.number(index + 1)).contains(&taken.number) && is_readable(&taken.name, LABEL_CHARS)
            };
            let may_take = action.value().is_some() && action.key() != ActionKey::ScreenReply;
            if taken.as_ref().is_some_and(|taken| !may_take || !is_from_before(taken)) {
                return Err(PlanError::BadValue);
            }
            if wait_s.is_some_and(|seconds| !(1..=LONGEST_APPEAR_SECONDS).contains(&seconds)) {
                return Err(PlanError::BadWait);
            }
            if standing(&target.app, false).lets(action) { action.check() } else { Err(PlanError::Blocked) }
        })
    }

    /// Yang terberat dari semua langkahnya.
    pub fn risk(&self) -> Risk {
        self.steps.iter().fold(Risk::ReadOnly, |risk, step| risk.or(step.action.risk()))
    }

    /// Nomor langkah dimulai dari 1.
    pub fn step(&self, ordinal: usize) -> Option<&Step> {
        self.steps.get(ordinal.checked_sub(1)?)
    }

    /// Nomor langkah itu di workflow-nya. Sama dengan `ordinal` bila rencananya memuat seluruh workflow.
    pub fn number(&self, ordinal: usize) -> usize {
        match &self.part {
            Some(part) => part.numbers().nth(ordinal.saturating_sub(1)).unwrap_or(ordinal),
            None => ordinal,
        }
    }

    /// Jumlah langkah workflow-nya.
    pub fn total(&self) -> usize {
        self.part.as_ref().map_or(self.steps.len(), |part| part.total)
    }

    /// Masih ada langkah sesudah rencana ini, yang belum bisa disusun.
    pub fn has_later(&self) -> bool {
        self.part.as_ref().is_some_and(|part| part.numbers().count() > self.steps.len())
    }

    /// Rencana tanpa `done` langkah pertamanya. Kosong bila tidak ada yang tersisa.
    pub fn rest(&self, done: usize) -> Option<Self> {
        let steps = self.steps.get(done..).filter(|steps| !steps.is_empty())?.to_vec();
        let from = self.number(done + 1);
        let skipped = self.part.iter().flat_map(|part| part.skipped.iter().copied());
        let part = Part {
            from,
            skipped: skipped.filter(|number| *number > from).collect(),
            total: self.total(),
            answers: self.part.as_ref().map(|part| part.answers.clone()).unwrap_or_default(),
        };
        Some(Self { steps, part: Some(part), ..self.clone() })
    }

    pub fn digest(&self) -> Digest {
        Digest::of(&to_value(self))
    }

    /// Mengikat satu langkah pada rencananya, nomornya, aplikasinya, izinnya, kontrolnya, dan nilainya.
    pub fn scope_digest(&self, ordinal: usize) -> Option<Digest> {
        let Step { target, action, .. } = self.step(ordinal)?;
        let mut scope = json!({
            "plan": self.digest().to_string(),
            "ordinal": ordinal,
            "action": action.key().as_str(),
            "risk": action.risk().as_str(),
            "app": to_value(&target.app),
            "grant_version": target.grant_version,
        });
        match action {
            Action::Launch => {}
            Action::Focus { window } => scope["window"] = json!(window),
            Action::Read { control } => scope["control"] = to_value(control),
            Action::SetText { control, value } => {
                scope["control"] = to_value(control);
                scope["value"] = json!(Digest::of_text(value).to_string());
            }
            Action::Invoke { control, expect } => {
                scope["control"] = to_value(control);
                scope["expect"] =
                    json!(expect.as_ref().map(|expect| Digest::of(&to_value(expect)).to_string()));
            }
            Action::ScreenRead { window } => scope["window"] = json!(window),
            Action::ScreenScroll { window, pane, way, pages } => {
                scope["window"] = json!(window);
                scope["pane"] = to_value(pane);
                scope["way"] = to_value(way);
                scope["pages"] = json!(pages);
            }
            Action::ScreenTour { window, names, way, pages } => {
                scope["window"] = json!(window);
                scope["names"] = json!(names);
                scope["way"] = to_value(way);
                scope["pages"] = json!(pages);
            }
            Action::ScreenReply { window, name, value } => {
                scope["window"] = json!(window);
                scope["name"] = json!(name);
                scope["value"] = json!(Digest::of_text(value).to_string());
            }
            Action::ScreenType { mark, place, value } => {
                scope["mark"] = to_value(mark);
                scope["place"] = to_value(place);
                scope["value"] = json!(Digest::of_text(value).to_string());
            }
            Action::Select { control, choice } => {
                scope["control"] = to_value(control);
                scope["choice"] = json!(choice);
            }
            Action::Menu { window, path, expect } => {
                scope["window"] = json!(window);
                scope["path"] = json!(path);
                scope["expect"] = to_value(expect);
            }
            Action::Key { control, stroke, expect } => {
                scope["control"] = to_value(control);
                scope["stroke"] = to_value(stroke);
                scope["expect"] = to_value(expect);
            }
            Action::Shortcut { window, shortcut, expect } => {
                scope["window"] = json!(window);
                scope["shortcut"] = to_value(shortcut);
                scope["expect"] = to_value(expect);
            }
            Action::OpenFile { file } => scope["file"] = to_value(file),
            Action::OpenUrl { address } => scope["address"] = json!(address),
            Action::ScreenDrag { from, to, expect } => {
                scope["from"] = to_value(from);
                scope["to"] = to_value(to);
                scope["expect"] = json!(expect.as_deref().map(|text| Digest::of_text(text).to_string()));
            }
            Action::ScreenPress { mark, expect } => {
                scope["mark"] = to_value(mark);
                scope["expect"] = json!(expect.as_deref().map(|text| Digest::of_text(text).to_string()));
            }
        }
        Some(Digest::of(&scope))
    }
}

fn to_value(item: &impl Serialize) -> Value {
    serde_json::to_value(item).expect("tipe rencana hanya berisi teks, angka, dan daftar")
}
