use std::{fmt, str::FromStr};

use serde::{Deserialize, Serialize};

/// Versi seperti `0.2.0+20270101.900`. Bagian sesudah `+` adalah nomor build dan ikut menentukan mana yang lebih baru.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Version {
    numbers: [u32; 3],
    build: [u32; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("nomor versi tidak dikenal")]
pub struct NotAVersion;

/// Satu sampai tiga angka. Yang tidak ditulis bernilai nol.
fn numbers(text: &str) -> Result<([u32; 3], usize), NotAVersion> {
    let (mut found, mut count) = ([0; 3], 0);
    for part in text.split('.') {
        // `parse` menerima tanda tambah di depan angka.
        if !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(NotAVersion);
        }
        *found.get_mut(count).ok_or(NotAVersion)? = part.parse().map_err(|_| NotAVersion)?;
        count += 1;
    }
    Ok((found, count))
}

impl FromStr for Version {
    type Err = NotAVersion;

    fn from_str(text: &str) -> Result<Self, NotAVersion> {
        let (main, build) = text.split_once('+').map_or((text, None), |(main, build)| (main, Some(build)));
        let (main, count) = numbers(main)?;
        if count < 2 {
            return Err(NotAVersion);
        }
        let build = build.map(numbers).transpose()?.map_or([0; 3], |(build, _)| build);
        Ok(Self { numbers: main, build })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let [major, minor, patch] = self.numbers;
        write!(f, "{major}.{minor}.{patch}")?;
        match self.build {
            [0, 0, 0] => Ok(()),
            [first, 0, 0] => write!(f, "+{first}"),
            [first, second, 0] => write!(f, "+{first}.{second}"),
            [first, second, third] => write!(f, "+{first}.{second}.{third}"),
        }
    }
}

impl TryFrom<String> for Version {
    type Error = NotAVersion;

    fn try_from(text: String) -> Result<Self, NotAVersion> {
        text.parse()
    }
}

impl From<Version> for String {
    fn from(version: Version) -> Self {
        version.to_string()
    }
}
