//! Pembaca header GGUF. File berasal dari luar, jadi tiap jumlah dan panjang dibatasi sebelum dipakai, dan isi tensor
//! tidak pernah dibaca.

use std::{
    collections::HashMap,
    io::{self, Read},
};

use cosmus_domain::model::Needs;

/// Tokenizer terbesar yang wajar masih jauh di bawah ini.
const HEADER_BYTES: u64 = 256 << 20;
const PAIRS: u64 = 4_096;
const TENSORS: u64 = 65_536;
const NAME_BYTES: u64 = 256;
const TEXT_BYTES: u64 = 128;
const ITEMS: u64 = 8 << 20;
/// Susunan per lapisan, misalnya jumlah kepala. Yang lebih panjang dilewati.
const KEPT_ITEMS: u64 = 1_024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GgufError {
    #[error("file ini bukan GGUF")]
    NotGguf,
    #[error("versi GGUF ini tidak didukung")]
    Version,
    #[error("model ini terbagi menjadi beberapa file")]
    Sharded,
    #[error("isi filenya terpotong")]
    Truncated,
    #[error("header filenya rusak atau di luar batas")]
    Damaged,
    #[error("file tidak bisa dibaca")]
    Unreadable,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Header {
    pub architecture: String,
    pub quantization: Option<&'static str>,
    /// `None` bila metadatanya tidak cukup untuk memperkirakan memori.
    pub needs: Option<Needs>,
}

/// Membaca header dari file sepanjang `length` byte.
pub fn read_header(file: impl Read, length: u64) -> Result<Header, GgufError> {
    let mut source = Source { file, position: 0, limit: length.min(HEADER_BYTES), length };
    if source.bytes::<4>()? != *b"GGUF" {
        return Err(GgufError::NotGguf);
    }
    if !(2..=3).contains(&source.u32()?) {
        return Err(GgufError::Version);
    }
    let (tensors, pairs) = (source.u64()?, source.u64()?);
    if tensors == 0 || tensors > TENSORS || pairs > PAIRS {
        return Err(GgufError::Damaged);
    }
    let mut known = HashMap::new();
    for _ in 0..pairs {
        let key = source.text(NAME_BYTES)?.ok_or(GgufError::Damaged)?;
        let kind = source.u32()?;
        let value = source.value(kind)?;
        if known.insert(key, value).is_some() {
            return Err(GgufError::Damaged);
        }
    }
    let number = |key: &str| known.get(key).and_then(Value::number);
    if number("split.count").is_some_and(|count| count > 1) {
        return Err(GgufError::Sharded);
    }
    let Some(Value::Text(architecture)) = known.get("general.architecture") else {
        return Err(GgufError::Damaged);
    };
    let is_name =
        |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || matches!(byte, b'_' | b'-');
    if architecture.is_empty() || !architecture.bytes().all(is_name) {
        return Err(GgufError::Damaged);
    }
    let alignment = number("general.alignment").unwrap_or(32);
    if !alignment.is_power_of_two() || alignment > 65_536 {
        return Err(GgufError::Damaged);
    }

    let mut end = 0;
    for _ in 0..tensors {
        end = end.max(source.tensor(alignment)?);
    }
    let start = source.position.checked_next_multiple_of(alignment).ok_or(GgufError::Damaged)?;
    if start.checked_add(end).is_none_or(|end| end > length) {
        return Err(GgufError::Truncated);
    }
    Ok(Header {
        quantization: number("general.file_type").and_then(quantization),
        needs: needs(architecture, &known, length),
        architecture: architecture.clone(),
    })
}

/// Memori konteks dihitung untuk semua lapisan dengan presisi 16 bit, seperti bawaan runtime.
fn needs(architecture: &str, known: &HashMap<String, Value>, weights: u64) -> Option<Needs> {
    let find = |name: &str| known.get(&format!("{architecture}.{name}"));
    let number = |name: &str| find(name).and_then(Value::number);
    let layers = number("block_count").filter(|layers| (1..=KEPT_ITEMS).contains(layers))?;
    let heads = find("attention.head_count")?;
    let widest = (0..layers).filter_map(|layer| heads.at(layer)).max().filter(|heads| *heads > 0)?;
    let width = number("embedding_length")? / widest;
    let long = |name: &str| number(name).unwrap_or(width);
    let whole = long("attention.key_length").checked_add(long("attention.value_length"))?;
    let sliding = match (number("attention.key_length_swa"), number("attention.value_length_swa")) {
        (Some(key), Some(value)) => key.checked_add(value)?,
        _ => whole,
    };
    let (kept, pattern) =
        (find("attention.head_count_kv").unwrap_or(heads), find("attention.sliding_window_pattern"));
    let mut kv_per_token: u64 = 0;
    for layer in 0..layers {
        // Pola berupa satu angka tidak mengatakan lapisan mana, jadi semuanya dihitung yang terbesar.
        let is_sliding =
            matches!(pattern, Some(Value::Numbers(pattern)) if pattern.get(layer as usize) == Some(&1));
        let length = if is_sliding { sliding } else { whole };
        kv_per_token = kv_per_token.checked_add(kept.at(layer)?.checked_mul(length)?.checked_mul(2)?)?;
    }
    let max_context = u32::try_from(number("context_length")?).ok().filter(|context| *context > 0)?;
    Some(Needs { weights, kv_per_token, max_context })
}

const fn quantization(kind: u64) -> Option<&'static str> {
    Some(match kind {
        0 => "F32",
        1 => "F16",
        2 => "Q4_0",
        3 => "Q4_1",
        7 => "Q8_0",
        8 => "Q5_0",
        9 => "Q5_1",
        10 => "Q2_K",
        11 => "Q3_K_S",
        12 => "Q3_K_M",
        13 => "Q3_K_L",
        14 => "Q4_K_S",
        15 => "Q4_K_M",
        16 => "Q5_K_S",
        17 => "Q5_K_M",
        18 => "Q6_K",
        30 => "IQ4_XS",
        32 => "BF16",
        _ => return None,
    })
}

/// Jumlah nilai dan jumlah byte satu blok. `None` untuk jenis yang tidak dikenal di sini.
const fn block(kind: u32) -> Option<(u64, u64)> {
    Some(match kind {
        0 | 26 => (1, 4),
        1 | 25 | 30 => (1, 2),
        2 => (32, 18),
        3 => (32, 20),
        6 => (32, 22),
        7 => (32, 24),
        8 => (32, 34),
        10 => (256, 84),
        11 => (256, 110),
        12 => (256, 144),
        13 => (256, 176),
        14 => (256, 210),
        24 => (1, 1),
        27 | 28 => (1, 8),
        _ => return None,
    })
}

/// Nilai metadata yang dipakai di sini. Yang lain dilewati tanpa disimpan.
enum Value {
    Number(u64),
    Numbers(Vec<u64>),
    Text(String),
    Other,
}

impl Value {
    const fn number(&self) -> Option<u64> {
        if let Self::Number(number) = self { Some(*number) } else { None }
    }

    /// Nilai untuk satu lapisan. Satu angka berlaku untuk semuanya.
    fn at(&self, layer: u64) -> Option<u64> {
        match self {
            Self::Number(number) => Some(*number),
            Self::Numbers(numbers) => numbers.get(usize::try_from(layer).ok()?).copied(),
            _ => None,
        }
    }
}

struct Source<R> {
    file: R,
    position: u64,
    /// Header tidak pernah dibaca melewati ini.
    limit: u64,
    length: u64,
}

impl<R: Read> Source<R> {
    fn take(&mut self, count: u64) -> Result<(), GgufError> {
        let next = self.position.checked_add(count).ok_or(GgufError::Damaged)?;
        if next > self.limit {
            return Err(if self.limit == self.length { GgufError::Truncated } else { GgufError::Damaged });
        }
        self.position = next;
        Ok(())
    }

    fn bytes<const N: usize>(&mut self) -> Result<[u8; N], GgufError> {
        self.take(N as u64)?;
        let mut bytes = [0; N];
        self.file.read_exact(&mut bytes).map_err(unreadable)?;
        Ok(bytes)
    }

    fn skip(&mut self, count: u64) -> Result<(), GgufError> {
        self.take(count)?;
        let read = io::copy(&mut self.file.by_ref().take(count), &mut io::sink()).map_err(unreadable)?;
        if read == count { Ok(()) } else { Err(GgufError::Truncated) }
    }

    fn u32(&mut self) -> Result<u32, GgufError> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }

    fn u64(&mut self) -> Result<u64, GgufError> {
        Ok(u64::from_le_bytes(self.bytes()?))
    }

    /// `None` bila teksnya lebih panjang dari `most`. Teks itu tetap dilewati.
    fn text(&mut self, most: u64) -> Result<Option<String>, GgufError> {
        let length = self.u64()?;
        if length > most {
            self.skip(length)?;
            return Ok(None);
        }
        self.take(length)?;
        let mut text = vec![0; length as usize];
        self.file.read_exact(&mut text).map_err(unreadable)?;
        String::from_utf8(text).map(Some).map_err(|_| GgufError::Damaged)
    }

    fn value(&mut self, kind: u32) -> Result<Value, GgufError> {
        Ok(match kind {
            8 => self.text(TEXT_BYTES)?.map_or(Value::Other, Value::Text),
            9 => {
                let (kind, count) = (self.u32()?, self.u64()?);
                if count > ITEMS {
                    return Err(GgufError::Damaged);
                }
                if kind == 8 {
                    for _ in 0..count {
                        let length = self.u64()?;
                        self.skip(length)?;
                    }
                    return Ok(Value::Other);
                }
                let size = size(kind).ok_or(GgufError::Damaged)?;
                if count > KEPT_ITEMS {
                    self.skip(count * size)?;
                    return Ok(Value::Other);
                }
                let numbers = (0..count).map(|_| self.scalar(kind)).collect::<Result<Vec<_>, _>>()?;
                numbers.into_iter().collect::<Option<_>>().map_or(Value::Other, Value::Numbers)
            }
            kind => self.scalar(kind)?.map_or(Value::Other, Value::Number),
        })
    }

    /// `None` untuk bilangan pecahan dan negatif, karena tidak ada yang dipakai di sini.
    fn scalar(&mut self, kind: u32) -> Result<Option<u64>, GgufError> {
        Ok(match kind {
            0 | 7 => Some(u64::from(self.bytes::<1>()?[0])),
            1 => u64::try_from(i8::from_le_bytes(self.bytes()?)).ok(),
            2 => Some(u64::from(u16::from_le_bytes(self.bytes()?))),
            3 => u64::try_from(i16::from_le_bytes(self.bytes()?)).ok(),
            4 => Some(u64::from(self.u32()?)),
            5 => u64::try_from(i32::from_le_bytes(self.bytes()?)).ok(),
            10 => Some(self.u64()?),
            11 => u64::try_from(i64::from_le_bytes(self.bytes()?)).ok(),
            kind => {
                self.skip(size(kind).ok_or(GgufError::Damaged)?)?;
                None
            }
        })
    }

    /// Akhir data satu tensor, dihitung dari awal bagian data.
    fn tensor(&mut self, alignment: u64) -> Result<u64, GgufError> {
        self.text(NAME_BYTES)?.ok_or(GgufError::Damaged)?;
        let dimensions = self.u32()?;
        if !(1..=4).contains(&dimensions) {
            return Err(GgufError::Damaged);
        }
        let mut values: u64 = 1;
        for _ in 0..dimensions {
            values = values.checked_mul(self.u64()?).ok_or(GgufError::Damaged)?;
        }
        let (kind, offset) = (self.u32()?, self.u64()?);
        if !offset.is_multiple_of(alignment) {
            return Err(GgufError::Damaged);
        }
        let size = match block(kind) {
            Some((count, bytes)) => values.div_ceil(count).checked_mul(bytes).ok_or(GgufError::Damaged)?,
            None => 0,
        };
        offset.checked_add(size).ok_or(GgufError::Damaged)
    }
}

const fn size(kind: u32) -> Option<u64> {
    Some(match kind {
        0 | 1 | 7 => 1,
        2 | 3 => 2,
        4..=6 => 4,
        10..=12 => 8,
        _ => return None,
    })
}

fn unreadable(error: io::Error) -> GgufError {
    if error.kind() == io::ErrorKind::UnexpectedEof { GgufError::Truncated } else { GgufError::Unreadable }
}
