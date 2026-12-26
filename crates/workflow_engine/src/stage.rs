//! Nilai yang diambil dari hasil baca, dan syarat sebuah langkah. Teks dari layar adalah data: yang keluar dari sini
//! hanya satu nilai bertipe, dan nilai itu menjadi literal di rencana yang masih harus disetujui.

use cosmus_domain::{automation::LABEL_CHARS, is_readable};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Panjang nama sebuah nilai.
pub const NAME_CHARS: usize = 40;
const CODE_CHARS: usize = 64;
/// Angka dibandingkan sebagai bilangan bulat dengan enam angka di belakang koma.
const FRACTION_DIGITS: usize = 6;
const WHOLE_DIGITS: usize = 18;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ValueKind {
    /// Satu baris, apa adanya.
    Text,
    /// Angka dengan pemisah ribuan atau desimal. Mata uangnya tidak ikut.
    Number,
    Date,
    /// Huruf, angka, dan `-/._` tanpa spasi, dengan paling sedikit satu angka. Misalnya nomor faktur.
    Code,
}

impl ValueKind {
    pub const ALL: [Self; 4] = [Self::Code, Self::Number, Self::Date, Self::Text];
}

/// Satu nilai yang diambil dari teks yang dibaca sebuah langkah.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Take {
    pub name: String,
    pub kind: ValueKind,
    /// Tulisan tepat sebelum nilainya, di baris yang sama atau di baris atasnya. Tanpa ini, teksnya harus memuat tepat
    /// satu nilai yang jenisnya cocok.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Check {
    Is,
    IsNot,
    Contains,
    Begins,
    /// Hanya untuk angka.
    AtLeast,
    AtMost,
}

impl Check {
    pub const ALL: [Self; 6] =
        [Self::Is, Self::IsNot, Self::Contains, Self::Begins, Self::AtLeast, Self::AtMost];

    pub const fn is_numeric(self) -> bool {
        matches!(self, Self::AtLeast | Self::AtMost)
    }
}

/// Syarat sebuah langkah, dinilai dari nilai yang diambil langkah sebelumnya.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct When {
    pub name: String,
    pub is: Check,
    pub text: String,
    /// Berhenti bila syaratnya tidak terpenuhi. Bila `false`, hanya langkah ini yang dilewati.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub or_stop: bool,
}

/// Langkah `first` sampai `last` dikerjakan `times` kali berturut-turut. Jumlahnya tetap, tidak bergantung pada layar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Again {
    /// Dimulai dari 1.
    pub first: usize,
    pub last: usize,
    pub times: usize,
}

/// Mengapa tahap berikutnya tidak bisa disusun dari yang terbaca.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum Stuck {
    #[error("nilainya tidak ditemukan di teks yang dibaca")]
    Missing,
    #[error("lebih dari satu nilai yang cocok")]
    Ambiguous,
    #[error("yang terbaca bukan jenis nilai yang diminta")]
    WrongKind,
    #[error("nilainya tidak memenuhi syarat")]
    Refused,
    #[error("teks yang dibaca sudah dihapus")]
    Gone,
    #[error("teksnya terlalu panjang untuk memastikan nilainya hanya satu")]
    Cut,
}

impl Stuck {
    pub const ALL: [Self; 6] =
        [Self::Missing, Self::Ambiguous, Self::WrongKind, Self::Refused, Self::Gone, Self::Cut];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Missing => "value_missing",
            Self::Ambiguous => "value_ambiguous",
            Self::WrongKind => "value_wrong_kind",
            Self::Refused => "value_refused",
            Self::Gone => "text_gone",
            Self::Cut => "text_cut",
        }
    }
}

/// Teks yang dibaca satu langkah di tahap sebelumnya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SeenText {
    /// Nomor langkahnya di workflow.
    pub number: usize,
    /// Kosong bila teksnya sudah dihapus.
    pub text: Option<String>,
    pub is_cut: bool,
}

impl Take {
    pub(crate) fn is_clear(&self) -> bool {
        let is_label = |text: &String| {
            is_readable(text, LABEL_CHARS) && text.trim() == text && text.contains(char::is_alphanumeric)
        };
        is_name(&self.name) && self.after.as_ref().is_none_or(is_label)
    }

    /// Mengambil nilainya. Yang tidak pasti ditolak, tidak ditebak.
    pub fn find(&self, seen: &SeenText) -> Result<String, Stuck> {
        let text = seen.text.as_deref().ok_or(Stuck::Gone)?;
        if seen.is_cut {
            return Err(Stuck::Cut);
        }
        let lines: Vec<&str> = text.lines().map(str::trim).filter(|line| !line.is_empty()).collect();
        let mut found: Vec<String> = Vec::new();
        let mut keep = |value: String| {
            if !found.contains(&value) {
                found.push(value);
            }
        };
        match &self.after {
            Some(label) => {
                for (index, line) in lines.iter().enumerate() {
                    let Some(rest) = after(line, label) else { continue };
                    let rest =
                        if rest.is_empty() { lines.get(index + 1).copied().unwrap_or("") } else { rest };
                    if rest.is_empty() {
                        continue;
                    }
                    keep(first(rest, self.kind).ok_or(Stuck::WrongKind)?);
                }
            }
            None if self.kind == ValueKind::Text => {
                for line in &lines {
                    keep(first(line, self.kind).ok_or(Stuck::WrongKind)?);
                }
            }
            None => lines.iter().flat_map(|line| all(line, self.kind)).for_each(keep),
        }
        match found.len() {
            0 if self.after.is_none() && !lines.is_empty() => Err(Stuck::WrongKind),
            0 => Err(Stuck::Missing),
            1 => Ok(found.remove(0)),
            _ => Err(Stuck::Ambiguous),
        }
    }
}

impl When {
    pub(crate) fn is_clear(&self, kind: ValueKind) -> bool {
        let is_comparable =
            !self.is.is_numeric() || kind == ValueKind::Number && amount(&self.text).is_some();
        is_name(&self.name)
            && is_readable(&self.text, LABEL_CHARS)
            && self.text.trim() == self.text
            && is_comparable
    }

    pub fn holds(&self, kind: ValueKind, value: &str) -> bool {
        let numbers = || Some((amount(value)?, amount(&self.text)?));
        let is_same = || match (kind, numbers()) {
            (ValueKind::Number, Some((one, other))) => one == other,
            _ => value == self.text,
        };
        match self.is {
            Check::Is => is_same(),
            Check::IsNot => !is_same(),
            Check::Contains => value.contains(&self.text),
            Check::Begins => value.starts_with(&self.text),
            Check::AtLeast => numbers().is_some_and(|(one, other)| one >= other),
            Check::AtMost => numbers().is_some_and(|(one, other)| one <= other),
        }
    }
}

pub(crate) fn is_name(name: &str) -> bool {
    is_readable(name, NAME_CHARS) && name.trim() == name
}

/// Sisa baris sesudah `label`, bila labelnya ada di sana sebagai kata utuh.
fn after<'a>(line: &'a str, label: &str) -> Option<&'a str> {
    let starts = line.char_indices().map(|(at, _)| at);
    let end = starts.filter_map(|at| {
        let is_whole = !line[..at].ends_with(char::is_alphanumeric);
        let end = at + same_start(&line[at..], label)?;
        (is_whole && !line[end..].starts_with(char::is_alphanumeric)).then_some(end)
    });
    end.min().map(|end| line[end..].trim_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '=' | '#')))
}

/// Panjang awal `line` yang sama dengan `label` tanpa membedakan huruf besar.
fn same_start(line: &str, label: &str) -> Option<usize> {
    let mut letters = line.char_indices();
    for wanted in label.chars() {
        let (_, letter) = letters.next()?;
        if !letter.to_lowercase().eq(wanted.to_lowercase()) {
            return None;
        }
    }
    Some(letters.next().map_or(line.len(), |(at, _)| at))
}

/// Nilai di awal `text`.
fn first(text: &str, kind: ValueKind) -> Option<String> {
    if kind == ValueKind::Text {
        return is_readable(text, LABEL_CHARS).then(|| text.to_owned());
    }
    let words: Vec<&str> = text.split_whitespace().collect();
    let starts = if kind == ValueKind::Number && is_currency(words[0]) { 1 } else { 0 };
    value_at(words.get(starts..)?, kind).map(|(value, _)| value)
}

/// Semua nilai di `line`, dari kiri.
fn all(line: &str, kind: ValueKind) -> Vec<String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    let (mut at, mut found) = (0, Vec::new());
    while at < words.len() {
        if let Some((value, length)) = value_at(&words[at..], kind) {
            found.push(value);
            at += length;
        } else {
            at += 1;
        }
    }
    found
}

/// Nilai di awal `words`, dan jumlah kata yang dipakainya.
fn value_at(words: &[&str], kind: ValueKind) -> Option<(String, usize)> {
    let bare = |word: &str| -> String {
        word.trim_matches(|c: char| matches!(c, ',' | ';' | ':' | '(' | ')' | '[' | ']' | '"' | '\'' | '#'))
            .trim_end_matches('.')
            .to_owned()
    };
    let word = bare(words.first()?);
    match kind {
        ValueKind::Text => None,
        ValueKind::Code => {
            let is_code = (3..=CODE_CHARS).contains(&word.len())
                && word.bytes().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'/' | b'.' | b'_'))
                && word.starts_with(|c: char| c.is_ascii_alphanumeric())
                && word.contains(|c: char| c.is_ascii_digit());
            is_code.then_some((word, 1))
        }
        ValueKind::Number => {
            let word = CURRENCIES.iter().find_map(|sign| word.strip_prefix(sign)).unwrap_or(&word);
            let word = word.trim_start_matches('.').trim_end_matches(",-");
            amount(word).map(|_| (word.to_owned(), 1))
        }
        ValueKind::Date => {
            if is_date(&word) {
                return Some((word, 1));
            }
            let [day, month, year] = words.get(..3)? else { return None };
            let written = [bare(day), bare(month), bare(year)].join(" ");
            is_date(&written).then_some((written, 3))
        }
    }
}

const CURRENCIES: [&str; 5] = ["Rp", "IDR", "USD", "US$", "$"];

fn is_currency(word: &str) -> bool {
    CURRENCIES.contains(&word.trim_end_matches(['.', ':']))
}

/// Besar sebuah angka, dikali sejuta. Satu pemisah yang diikuti tepat tiga angka berarti ribuan, seperti `1.250`.
pub(crate) fn amount(text: &str) -> Option<i128> {
    let (is_negative, digits) = text.strip_prefix('-').map_or((false, text), |rest| (true, rest));
    let is_plain = digits.bytes().all(|c| c.is_ascii_digit() || matches!(c, b'.' | b','));
    if !is_plain || !digits.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let marks: Vec<char> = digits.chars().filter(|c| !c.is_ascii_digit()).collect();
    let last = marks.last().copied();
    let decimal = last.filter(|last| {
        let is_mixed = marks.iter().any(|mark| mark != last);
        let tail = digits.rsplit(*last).next().map_or(0, str::len);
        marks.iter().filter(|mark| *mark == last).count() == 1 && (is_mixed || tail != 3)
    });
    let (whole, fraction) = decimal.and_then(|mark| digits.rsplit_once(mark)).unwrap_or((digits, ""));
    // Kelompok ribuannya harus utuh dan memakai satu tanda, supaya "1.2.3" atau "10,20,30" bukan angka.
    let mut groups = whole.split(['.', ',']);
    let head = groups.next()?.len();
    let mut is_grouped = false;
    for group in groups {
        is_grouped = true;
        if group.len() != 3 {
            return None;
        }
    }
    let has_two_signs = whole.contains('.') && whole.contains(',');
    let is_sound = !has_two_signs && (!is_grouped || (1..=3).contains(&head));
    let whole: String = whole.chars().filter(char::is_ascii_digit).collect();
    let is_short = whole.len() <= WHOLE_DIGITS && fraction.len() <= FRACTION_DIGITS;
    if !is_sound || !is_short || decimal.is_some() && fraction.is_empty() {
        return None;
    }
    let value: i128 = format!("{whole}{fraction:0<FRACTION_DIGITS$}").parse().ok()?;
    Some(if is_negative { -value } else { value })
}

fn is_date(text: &str) -> bool {
    let parts: Vec<&str> = text.split(['/', '-', '.', ' ']).collect();
    let [one, two, three] = parts[..] else { return false };
    let number = |part: &str, sizes: &[usize]| -> Option<u32> {
        (sizes.contains(&part.len()) && part.bytes().all(|c| c.is_ascii_digit()))
            .then(|| part.parse().ok())?
    };
    let month = |part: &str| number(part, &[1, 2]).or_else(|| month_name(part));
    let is_real = |day: Option<u32>, month: Option<u32>, year: Option<u32>| {
        matches!((day, month, year), (Some(day), Some(month), Some(year))
            if (1..=12).contains(&month) && (1900..3000).contains(&year) && (1..=days_in(month, year)).contains(&day))
    };
    is_real(number(three, &[1, 2]), number(two, &[1, 2]), number(one, &[4]))
        || is_real(number(one, &[1, 2]), month(two), number(three, &[4]))
}

const fn days_in(month: u32, year: u32) -> u32 {
    match month {
        2 if year.is_multiple_of(4) && !year.is_multiple_of(100)
            || month == 2 && year.is_multiple_of(400) =>
        {
            29
        }
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Nama bulan Indonesia atau Inggris, utuh atau tiga huruf pertamanya.
fn month_name(word: &str) -> Option<u32> {
    const NAMES: [[&str; 2]; 12] = [
        ["januari", "january"],
        ["februari", "february"],
        ["maret", "march"],
        ["april", "april"],
        ["mei", "may"],
        ["juni", "june"],
        ["juli", "july"],
        ["agustus", "august"],
        ["september", "september"],
        ["oktober", "october"],
        ["november", "november"],
        ["desember", "december"],
    ];
    let word = word.to_lowercase();
    let is_meant = |name: &&str| word == **name || word.len() == 3 && name.starts_with(&word);
    let at = NAMES.iter().position(|names| names.iter().any(is_meant))?;
    u32::try_from(at + 1).ok()
}
