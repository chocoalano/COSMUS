//! Usulan workflow dari model. Model menerima daftar bernomor dan menjawab dengan nomor, sehingga ia tidak bisa
//! menyebut kontrol yang tidak pernah terlihat. Hasilnya definisi biasa yang tetap harus ditinjau orang.

use std::fmt::Write;

use cosmus_approval::{
    Action, Control, ControlKind, Expect, Mark, Place, PlanError, Standing, canonical, is_prohibited,
    looks_same,
};
use cosmus_domain::{
    automation::{ActionKey, LABEL_CHARS, STEPS_PER_RUN},
    is_readable,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use thiserror::Error;

use crate::{Definition, FlowError, StepDraft};

/// Batas daftar yang dikirim ke model, supaya model lokal yang kecil masih bisa membacanya.
const ITEMS: usize = 150;
const MATERIAL_CHARS: usize = 8_000;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Item {
    Control(Control),
    Mark(Mark),
}

/// Yang terlihat di satu aplikasi saat usulannya diminta, menurut nomornya.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Offer {
    target_id: String,
    items: Vec<Item>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum SuggestError {
    #[error("jawaban model tidak berbentuk daftar langkah yang dikenal")]
    Unreadable,
    #[error("usulannya menunjuk sesuatu yang tidak ada di daftar")]
    UnknownItem,
    #[error("usulannya memakai aksi yang belum diizinkan untuk aplikasi ini")]
    NotAllowed,
    #[error(transparent)]
    Flow(#[from] FlowError),
}

impl SuggestError {
    /// Catatan revisi untuk model. Hanya kalimat dari sini, tanpa isi jawabannya.
    pub fn repair(self) -> String {
        let wrong = match self {
            Self::Unreadable => "Jawabannya bukan satu objek JSON dengan kunci yang dikenal.",
            Self::UnknownItem => "Ada nomor yang tidak ada di daftar.",
            Self::NotAllowed => "Ada aksi yang tidak diizinkan untuk aplikasi ini.",
            Self::Flow(FlowError::Plan(PlanError::StepCount)) => {
                "Jumlah langkahnya nol atau lebih dari yang diizinkan."
            }
            Self::Flow(FlowError::Plan(PlanError::WrongControl)) => {
                "Ada aksi yang tidak cocok dengan jenis barisnya, misalnya menekan sebuah kolom."
            }
            Self::Flow(FlowError::BadQuestion) => "Ada \"tanya\" yang kosong atau terlalu panjang.",
            Self::Flow(_) => "Ada isi langkah yang kosong, terlalu panjang, atau tidak diizinkan.",
        };
        format!("{wrong} Jawab lagi hanya dengan JSON yang diminta.")
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    langkah: Vec<Suggested>,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Deed {
    Buka,
    Tampilkan,
    Baca,
    Isi,
    Tekan,
    BacaLayar,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Side {
    Di,
    Kanan,
    Bawah,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Suggested {
    aksi: Deed,
    nomor: Option<u64>,
    letak: Option<Side>,
    teks: Option<String>,
    tanya: Option<String>,
    /// Nomor kontrol yang dibaca COSMUS sesudah tombolnya ditekan.
    bukti: Option<u64>,
    tanda: Option<String>,
}

impl Offer {
    /// Yang kembar, terlarang, tidak terbaca, atau tidak bisa dipakai dengan izin sekarang tidak ikut.
    pub fn new(
        target_id: &str,
        standing: Standing,
        allowed: &[ActionKey],
        controls: &[Control],
        marks: &[Mark],
    ) -> Self {
        let may = |key| allowed.contains(&key);
        let can_click = may(ActionKey::ScreenType) || may(ActionKey::ScreenPress);
        let marks = marks.iter().filter(|mark| can_click && is_offered(mark, marks)).cloned().map(Item::Mark);
        let items = controls
            .iter()
            .filter(|control| is_usable(control, standing, allowed))
            .cloned()
            .map(Item::Control)
            .chain(marks);
        let mut room = MATERIAL_CHARS;
        let items = items.take(ITEMS).take_while(|item| {
            let size = item.describe().chars().count();
            let fits = size <= room;
            room = room.saturating_sub(size);
            fits
        });
        Self { target_id: target_id.into(), items: items.collect() }
    }

    pub fn read(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }

    pub fn to_json(&self) -> String {
        canonical(&serde_json::to_value(self).expect("daftar ini hanya berisi teks"))
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub fn target_id(&self) -> &str {
        &self.target_id
    }

    /// Daftar bernomor untuk model. Isinya berasal dari aplikasi lain, jadi masuk sebagai bahan, bukan perintah.
    pub fn material(&self) -> String {
        let lines =
            self.items.iter().zip(1..).map(|(item, number)| format!("[{number}] {}", item.describe()));
        lines.collect::<Vec<_>>().join("\n")
    }

    /// Membaca jawaban model. `standing` dan `allowed` adalah izin aplikasinya sekarang.
    pub fn definition(
        &self,
        standing: Standing,
        allowed: &[ActionKey],
        answer: &str,
    ) -> Result<Definition, SuggestError> {
        let answer: Answer = one_object(answer)?;
        let steps = answer.langkah.into_iter().map(|step| {
            let step = self.step(step)?;
            let is_allowed = allowed.contains(&step.action.key()) && standing.lets(&step.action);
            if is_allowed { Ok(step) } else { Err(SuggestError::NotAllowed) }
        });
        let definition = Definition::new(steps.collect::<Result<_, _>>()?);
        definition.check()?;
        Ok(definition)
    }

    fn step(&self, step: Suggested) -> Result<StepDraft, SuggestError> {
        let Suggested { aksi, nomor, letak, teks, tanya, bukti, tanda } = step;
        let item = |number: u64| {
            let index = usize::try_from(number).ok().and_then(|number| number.checked_sub(1));
            index.and_then(|index| self.items.get(index)).cloned().ok_or(SuggestError::UnknownItem)
        };
        // Buktinya harus kontrol yang bisa dibaca, dan hanya berarti bagi tombol yang juga kontrol.
        let proof = match bukti.map(item).transpose()? {
            None => None,
            Some(Item::Control(control)) if !control.kind.is_pressable() => Some(control),
            Some(_) => return Err(SuggestError::Unreadable),
        };
        let item = nomor.map(item).transpose()?;
        let is_control_press = matches!((aksi, &item), (Deed::Tekan, Some(Item::Control(_))));
        if proof.is_some() && !is_control_press {
            return Err(SuggestError::Unreadable);
        }
        let (action, ask) = match (aksi, item, letak, (teks, tanya), tanda) {
            (Deed::Buka, None, None, (None, None), None) => (Action::Launch, None),
            (Deed::Tampilkan, None, None, (None, None), None) => (Action::Focus { window: None }, None),
            (Deed::BacaLayar, None, None, (None, None), None) => (Action::ScreenRead { window: None }, None),
            (Deed::Baca, Some(Item::Control(control)), None, (None, None), None) => {
                (Action::Read { control }, None)
            }
            (Deed::Isi, Some(Item::Control(control)), None, text, None) => {
                let (value, ask) = value_or_question(text)?;
                (Action::SetText { control, value }, ask)
            }
            (Deed::Isi, Some(Item::Mark(mark)), side, text, None) => {
                let (value, ask) = value_or_question(text)?;
                let place = match side {
                    None | Some(Side::Di) => Place::On,
                    Some(Side::Kanan) => Place::Right,
                    Some(Side::Bawah) => Place::Below,
                };
                (Action::ScreenType { mark, place, value }, ask)
            }
            (Deed::Tekan, Some(Item::Control(control)), None, (None, None), sign) => {
                let expect = match (proof, sign) {
                    (None, None) => None,
                    (Some(control), Some(text)) => Some(Expect { control, text }),
                    _ => return Err(SuggestError::Unreadable),
                };
                (Action::Invoke { control, expect }, None)
            }
            (Deed::Tekan, Some(Item::Mark(mark)), None, (None, None), expect) => {
                (Action::ScreenPress { mark, expect }, None)
            }
            _ => return Err(SuggestError::Unreadable),
        };
        Ok(StepDraft { ask, ..StepDraft::new(self.target_id.clone(), action) })
    }
}

/// Bisa dipakai dengan izin aplikasinya sekarang.
pub(crate) fn is_usable(control: &Control, standing: Standing, allowed: &[ActionKey]) -> bool {
    let may = |key| allowed.contains(&key);
    // Di browser, yang di luar sebuah situs hanya untuk dibaca.
    let may_change = |key| may(key) && (standing == Standing::Allowed || control.origin.is_some());
    match control.kind {
        ControlKind::Button | ControlKind::CheckBox => may_change(ActionKey::Invoke),
        ControlKind::TextField | ControlKind::TextArea => {
            may(ActionKey::Read) || may_change(ActionKey::SetText)
        }
        ControlKind::Text | ControlKind::PopUp => may(ActionKey::Read),
    }
}

/// Terbaca, tidak terlarang, dan hanya ada satu di jendelanya.
pub(crate) fn is_offered(mark: &Mark, marks: &[Mark]) -> bool {
    let is_twin = |other: &&Mark| other.window == mark.window && looks_same(&other.text, &mark.text);
    // Tulisan yang hanya berisi tanda baca terbaca sama dengan teks kosong.
    is_readable(&mark.text, LABEL_CHARS)
        && !looks_same(&mark.text, "")
        && !is_prohibited(&mark.text)
        && marks.iter().filter(is_twin).count() == 1
}

/// Model sering membungkus JSON-nya dengan kalimat atau pagar kode. Lebih dari satu objek berarti tidak jelas mana
/// jawabannya.
pub(crate) fn one_object<T: DeserializeOwned>(answer: &str) -> Result<T, SuggestError> {
    let from = answer.find('{').ok_or(SuggestError::Unreadable)?;
    let mut objects = serde_json::Deserializer::from_str(&answer[from..]).into_iter::<T>();
    let read = objects.next().and_then(Result::ok).ok_or(SuggestError::Unreadable)?;
    if answer[from + objects.byte_offset()..].contains('{') {
        Err(SuggestError::Unreadable)
    } else {
        Ok(read)
    }
}

impl Item {
    pub(crate) fn describe(&self) -> String {
        let (kind, name, window, origin) = match self {
            Self::Control(control) => {
                let kind = match control.kind {
                    ControlKind::TextField => "kolom",
                    ControlKind::TextArea => "kolom panjang",
                    ControlKind::Text => "teks",
                    ControlKind::Button => "tombol",
                    ControlKind::CheckBox => "kotak centang",
                    ControlKind::PopUp => "pilihan",
                };
                let name = control.label.as_ref().or(control.identifier.as_ref());
                (kind, name, &control.window, &control.origin)
            }
            Self::Mark(mark) => ("tulisan", Some(&mark.text), &mark.window, &None),
        };
        let mut line = format!("{kind} {}", quoted(name.map_or("", String::as_str)));
        if let Some(window) = window {
            let _ = write!(line, " di jendela {}", quoted(window));
        }
        if let Some(origin) = origin {
            let _ = write!(line, " di situs {}", quoted(origin));
        }
        line
    }
}

/// Tanda kutip di dalamnya dilolosi, sehingga isinya tidak bisa menyerupai baris lain.
pub(crate) fn quoted(text: &str) -> String {
    serde_json::Value::from(text).to_string()
}

fn value_or_question(
    (text, question): (Option<String>, Option<String>),
) -> Result<(String, Option<String>), SuggestError> {
    match (text, question) {
        (Some(text), None) => Ok((text, None)),
        (None, Some(question)) => Ok((String::new(), Some(question))),
        _ => Err(SuggestError::Unreadable),
    }
}

/// Bentuk jawaban untuk provider yang bisa memaksakannya. Tetap diperiksa [`Offer::definition`], karena skema tidak
/// tahu nomor mana yang ada dan aksi mana yang diizinkan.
pub fn answer_schema() -> Value {
    let text = json!({ "type": ["string", "null"] });
    let number = json!({ "type": ["integer", "null"] });
    json!({
        "type": "object",
        "properties": { "langkah": { "type": "array", "items": {
            "type": "object",
            "properties": {
                "aksi": {
                    "type": "string",
                    "enum": ["buka", "tampilkan", "baca", "isi", "tekan", "baca_layar"],
                },
                "nomor": number,
                "letak": { "anyOf": [
                    { "type": "string", "enum": ["di", "kanan", "bawah"] },
                    { "type": "null" },
                ] },
                "teks": text,
                "tanya": text,
                "bukti": number,
                "tanda": text,
            },
            "required": ["aksi", "nomor", "letak", "teks", "tanya", "bukti", "tanda"],
            "additionalProperties": false,
        } } },
        "required": ["langkah"],
        "additionalProperties": false,
    })
}

/// Perintah untuk model. Hanya `goal` yang ditulis pengguna, dan tidak ada tulisan dari aplikasi lain di sini.
pub fn instructions(goal: &str, allowed: &[ActionKey]) -> String {
    let may = |keys: &[ActionKey]| keys.iter().any(|key| allowed.contains(key));
    let mut text = format!(
        "Tujuan: {}\n\nSusun langkah untuk mencapai tujuan itu. Bahannya adalah daftar bernomor dari yang terlihat di \
         aplikasi sekarang.\n\nJawab hanya dengan satu objek JSON berbentuk ini, tanpa penjelasan:\n\
         {{\"langkah\":[{{\"aksi\":\"<aksi>\",\"nomor\":<nomor>,\"teks\":\"<isi>\"}}, …]}}\n\n\
         Aksi yang boleh dipakai:\n",
        goal.trim()
    );
    let lines = [
        (&[ActionKey::Launch][..], "\"buka\": membuka aplikasinya. Tanpa nomor."),
        (&[ActionKey::Focus], "\"tampilkan\": menampilkan jendelanya di depan. Tanpa nomor."),
        (&[ActionKey::Read], "\"baca\": membaca satu kolom atau teks."),
        (
            &[ActionKey::SetText, ActionKey::ScreenType],
            "\"isi\": mengisi satu kolom dengan \"teks\". Untuk nomor berjenis tulisan, tambahkan \"letak\" berisi \
             \"di\", \"kanan\", atau \"bawah\", yaitu letak kolomnya terhadap tulisan itu.",
        ),
        (
            &[ActionKey::Invoke, ActionKey::ScreenPress],
            "\"tekan\": menekan satu tombol. Sebutkan buktinya bila ada: \"tanda\" berisi tulisan yang baru muncul bila \
             berhasil. Untuk tombol yang bukan berjenis tulisan, tambahkan juga \"bukti\" berisi nomor kolom atau \
             teks tempat tanda itu muncul.",
        ),
        (&[ActionKey::ScreenRead], "\"baca_layar\": membaca semua tulisan di jendelanya. Tanpa nomor."),
    ];
    for (keys, line) in lines {
        if may(keys) {
            let _ = writeln!(text, "- {line}");
        }
    }
    let _ = write!(
        text,
        "\nPakai hanya nomor yang ada di bahan, dan paling banyak {STEPS_PER_RUN} langkah. Bila isinya hanya diketahui \
         pengguna, ganti \"teks\" dengan \"tanya\" berisi pertanyaannya. Kunci yang tidak dipakai boleh dihilangkan \
         atau berisi null. Bila tujuannya tidak bisa dicapai dengan daftar itu, isi \"langkah\" dengan daftar kosong."
    );
    text
}
