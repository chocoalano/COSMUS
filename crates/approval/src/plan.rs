//! Rencana satu run: aplikasi, kontrol, dan nilai literalnya. Persetujuan mengikat digest-nya.

use std::fmt;

use cosmus_domain::{
    automation::{
        ActionKey, LABEL_CHARS, LONGEST_APPEAR_SECONDS, Platform, READ_CHARS, Risk, SCROLL_PAGES,
        STEPS_PER_RUN, TOUR_NAMES, TOUR_PAGES, TYPED_CHARS, VALUE_CHARS,
    },
    is_readable,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

use crate::{
    Digest, Standing, canonical, is_prohibited,
    risk::{looks_same, plain, stays_local, words},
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
}

impl Control {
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

/// Daftar tertutup. Tidak ada perintah bebas, argumen, alamat, atau file.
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
            Self::ScreenScroll { .. } => ActionKey::ScreenScroll,
            Self::ScreenTour { .. } => ActionKey::ScreenTour,
            Self::ScreenReply { .. } => ActionKey::ScreenReply,
        }
    }

    pub const fn control(&self) -> Option<&Control> {
        match self {
            Self::Read { control } | Self::SetText { control, .. } | Self::Invoke { control, .. } => {
                Some(control)
            }
            _ => None,
        }
    }

    pub const fn mark(&self) -> Option<&Mark> {
        match self {
            Self::ScreenType { mark, .. } | Self::ScreenPress { mark, .. } => Some(mark),
            _ => None,
        }
    }

    /// Nama yang dilihat orang dari yang ditunjuk aksi ini.
    pub fn label(&self) -> Option<&str> {
        let of_mark = || self.mark().map(|mark| mark.text.as_str());
        self.control().and_then(|control| control.label.as_deref()).or_else(of_mark)
    }

    /// Dilakukan dengan melihat layar, bukan lewat aksesibilitas.
    pub const fn is_on_screen(&self) -> bool {
        matches!(
            self,
            Self::ScreenRead { .. }
                | Self::ScreenType { .. }
                | Self::ScreenPress { .. }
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
                | Self::ScreenScroll { .. }
                | Self::ScreenTour { .. }
                | Self::ScreenReply { .. }
        )
    }

    /// Menekan sesuatu, sehingga dampaknya ditentukan aplikasinya.
    pub const fn is_press(&self) -> bool {
        matches!(self, Self::Invoke { .. } | Self::ScreenPress { .. })
    }

    /// Menekan sesuatu tanpa menyebut apa yang membuktikan hasilnya. Langkah seperti ini tidak pernah berakhir selesai.
    pub const fn lacks_proof(&self) -> bool {
        matches!(self, Self::Invoke { expect: None, .. } | Self::ScreenPress { expect: None, .. })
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
            Self::Launch | Self::Focus { .. } | Self::SetText { .. } | Self::ScreenScroll { .. } => {
                Risk::UiWrite
            }
            Self::Invoke { control, .. } if control.label.as_deref().is_some_and(stays_local) => {
                Risk::UiWrite
            }
            // Arti sebuah tombol di gambar tidak bisa diketahui, jadi klik lewat layar selalu dianggap mengirim.
            Self::Invoke { .. }
            | Self::ScreenType { .. }
            | Self::ScreenPress { .. }
            | Self::ScreenTour { .. }
            | Self::ScreenReply { .. } => Risk::ExternalSend,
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
            Self::ScreenType { .. } | Self::ScreenPress { .. } => true,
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
        match self {
            Self::SetText { control, value } if !is_value(value, control.kind) => Err(PlanError::BadValue),
            Self::Invoke { control, .. } if control.label.as_deref().is_some_and(is_prohibited) => {
                Err(PlanError::Prohibited)
            }
            Self::Invoke { expect: Some(expect), .. } => expect.check(),
            Self::ScreenType { value, .. } if !is_typable(value) => Err(PlanError::BadValue),
            Self::ScreenPress { expect: Some(text), .. } if !is_readable(text, LABEL_CHARS) => {
                Err(PlanError::BadValue)
            }
            _ => Ok(()),
        }
    }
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
            match standing(&target.app, false) {
                Standing::Allowed => action.check(),
                Standing::ReadOnly if action.risk().is_read_only() => action.check(),
                Standing::ReadOnly | Standing::Blocked => Err(PlanError::Blocked),
            }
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
