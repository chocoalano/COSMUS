//! Pembaca ZIP yang hanya mengenal yang dipakai dokumen Office. Tidak ada yang ditulis ke disk, dan nama di dalamnya
//! hanya dipakai untuk mencari.

use std::cell::Cell;

use miniz_oxide::inflate::{TINFLStatus, decompress_to_vec_with_limit};

use crate::{Broken, PART_BYTES, WHOLE_BYTES};

/// Dokumen Office yang dikunci kata sandi dibungkus format lama ini, bukan ZIP.
const LOCKED: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
const LAST: &[u8] = b"PK\x05\x06";
const LISTED: &[u8] = b"PK\x01\x02";
const STORED: &[u8] = b"PK\x03\x04";
/// Catatan penutupnya, dengan komentar terpanjang yang mungkin.
const TAIL: usize = 22 + u16::MAX as usize;
const PARTS: usize = 4_096;

pub struct Archive<'a> {
    bytes: &'a [u8],
    parts: Vec<Part<'a>>,
    left: Cell<usize>,
}

struct Part<'a> {
    name: &'a [u8],
    is_locked: bool,
    method: u16,
    packed: usize,
    at: usize,
}

impl<'a> Archive<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self, Broken> {
        if bytes.starts_with(LOCKED) {
            return Err(Broken::Locked);
        }
        let from = bytes.len().saturating_sub(TAIL);
        let tail = &bytes[from..];
        let end = tail.windows(LAST.len()).rposition(|window| window == LAST).ok_or(Broken::Damaged)? + from;
        let (count, mut at) = (short(bytes, end + 10)?, long(bytes, end + 16)?);
        if count > PARTS {
            return Err(Broken::TooLarge);
        }
        let mut parts: Vec<Part<'a>> = Vec::with_capacity(count);
        for _ in 0..count {
            if slice(bytes, at, 4)? != LISTED {
                return Err(Broken::Damaged);
            }
            let (name, extra, note) =
                (short(bytes, at + 28)?, short(bytes, at + 30)?, short(bytes, at + 32)?);
            let part = Part {
                name: slice(bytes, at + 46, name)?,
                is_locked: short(bytes, at + 8)? & 1 == 1,
                method: u16::try_from(short(bytes, at + 10)?).unwrap_or(u16::MAX),
                packed: long(bytes, at + 20)?,
                at: long(bytes, at + 42)?,
            };
            // Dua bagian bernama sama dibaca berbeda oleh program yang berbeda.
            if parts.iter().any(|other| other.name == part.name) {
                return Err(Broken::Damaged);
            }
            parts.push(part);
            at = at + 46 + name + extra + note;
        }
        Ok(Self { bytes, parts, left: Cell::new(WHOLE_BYTES) })
    }

    /// Kosong bila bagiannya tidak ada.
    pub fn text(&self, name: &str) -> Result<Option<String>, Broken> {
        let Some(part) = self.parts.iter().find(|part| part.name == name.as_bytes()) else {
            return Ok(None);
        };
        if part.is_locked {
            return Err(Broken::Locked);
        }
        if slice(self.bytes, part.at, 4)? != STORED {
            return Err(Broken::Damaged);
        }
        let start = part.at + 30 + short(self.bytes, part.at + 26)? + short(self.bytes, part.at + 28)?;
        let packed = slice(self.bytes, start, part.packed)?;
        let limit = PART_BYTES.min(self.left.get());
        let content = match part.method {
            0 if packed.len() > limit => return Err(Broken::TooLarge),
            0 => packed.to_vec(),
            8 => decompress_to_vec_with_limit(packed, limit).map_err(|error| match error.status {
                TINFLStatus::HasMoreOutput => Broken::TooLarge,
                _ => Broken::Damaged,
            })?,
            _ => return Err(Broken::Damaged),
        };
        self.left.set(self.left.get() - content.len());
        let text = String::from_utf8(content).map_err(|_| Broken::Damaged)?;
        Ok(Some(text.strip_prefix('\u{FEFF}').map(ToOwned::to_owned).unwrap_or(text)))
    }
}

fn slice(bytes: &[u8], at: usize, length: usize) -> Result<&[u8], Broken> {
    let end = at.checked_add(length).ok_or(Broken::Damaged)?;
    bytes.get(at..end).ok_or(Broken::Damaged)
}

fn short(bytes: &[u8], at: usize) -> Result<usize, Broken> {
    let part = slice(bytes, at, 2)?;
    Ok(usize::from(u16::from_le_bytes([part[0], part[1]])))
}

fn long(bytes: &[u8], at: usize) -> Result<usize, Broken> {
    let part = slice(bytes, at, 4)?;
    let value = u32::from_le_bytes([part[0], part[1], part[2], part[3]]);
    usize::try_from(value).map_err(|_| Broken::Damaged)
}
