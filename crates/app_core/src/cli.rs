//! `OPENAI_API_KEY` dan `OPENAI_API_BASE` dari konfigurasi terminal. Aplikasi yang dibuka dari Dock tidak mewarisi
//! environment terminal, jadi orangnya bisa menunjuk file tempat keduanya sudah ditulis.
//!
//! File itu dibaca sebagai teks dan tidak pernah dijalankan. Nilai yang bergantung pada perintah atau variabel lain
//! ditolak, bukan ditebak.

use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

use crate::{
    cloud::KEY_BYTES,
    settings::{BASE_NAMES, KEY_NAME, Offered},
};

/// Tempat yang biasa dipakai, dari yang paling dulu dibaca shell.
const KNOWN: [&str; 9] = [
    ".zshenv",
    ".zprofile",
    ".zshrc",
    ".bash_profile",
    ".bashrc",
    ".profile",
    ".config/fish/config.fish",
    ".env",
    ".codex/auth.json",
];
const MOST_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CliError {
    #[error("file tidak bisa dibaca")]
    Unreadable,
    #[error("file terlalu besar")]
    TooLarge,
    #[error("tidak ada OPENAI_API_KEY")]
    NoKey,
    #[error("nilainya disusun oleh perintah atau variabel lain")]
    Computed,
}

/// Konfigurasi yang ada di folder rumah. Isinya belum dibaca.
pub fn cli_files(home: &Path) -> Vec<PathBuf> {
    KNOWN.iter().map(|name| home.join(name)).filter(|path| path.is_file()).collect()
}

/// Hanya dua nama yang diambil dari file itu. Sisanya dilupakan, dan tidak ikut disebut di pesan galat.
pub fn read_cli(path: &Path) -> Result<Offered, CliError> {
    // Membuka pipa akan menunggu tanpa akhir, jadi jenisnya diperiksa lebih dulu.
    if !fs::metadata(path).is_ok_and(|about| about.is_file()) {
        return Err(CliError::Unreadable);
    }
    let mut bytes = Vec::new();
    let file = File::open(path).map_err(|_| CliError::Unreadable)?;
    file.take(MOST_BYTES + 1).read_to_end(&mut bytes).map_err(|_| CliError::Unreadable)?;
    if bytes.len() as u64 > MOST_BYTES {
        return Err(CliError::TooLarge);
    }
    let text = String::from_utf8(bytes).map_err(|_| CliError::Unreadable)?;
    let find =
        |name: &str| if text.trim_start().starts_with('{') { member(&text, name) } else { last(&text, name) };
    let key = find(KEY_NAME)?.filter(|key| key.len() <= *KEY_BYTES.end()).ok_or(CliError::NoKey)?;
    let bases = BASE_NAMES.map(find);
    let base = bases.into_iter().find_map(Result::transpose).transpose()?;
    Ok(Offered { base, key: key.into() })
}

/// Anggota teratas sebuah berkas JSON, misalnya `auth.json` milik Codex.
fn member(text: &str, name: &str) -> Result<Option<String>, CliError> {
    let all: serde_json::Value = serde_json::from_str(text).map_err(|_| CliError::Unreadable)?;
    Ok(all.get(name).and_then(serde_json::Value::as_str).filter(|value| !value.is_empty()).map(Into::into))
}

/// Penetapan terakhir untuk `name`. Bentuknya `NAMA=nilai`, `export NAMA=nilai`, atau `set -gx NAMA nilai`.
fn last(text: &str, name: &str) -> Result<Option<String>, CliError> {
    let given = text.lines().rev().find_map(|line| written(line.trim(), name));
    given.map_or(Ok(None), |given| Ok(Some(literal(given)?).filter(|value| !value.is_empty())))
}

fn written<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    if let Some(rest) = line.strip_prefix("set ") {
        let mut rest = rest.trim_start();
        while rest.starts_with('-') {
            rest = rest.split_once(' ')?.1.trim_start();
        }
        return rest.strip_prefix(name)?.strip_prefix(' ').map(str::trim_start);
    }
    let line = line.strip_prefix("export ").unwrap_or(line).trim_start();
    line.strip_prefix(name)?.trim_start().strip_prefix('=').map(str::trim_start)
}

/// Nilai yang sudah tertulis utuh. Di dalam kutip tunggal, shell tidak mengubah apa pun.
fn literal(given: &str) -> Result<String, CliError> {
    let is_computed = |text: &str| text.contains(['$', '`', '\\']);
    let (value, rest) = match given.chars().next() {
        Some(quote @ ('\'' | '"')) => {
            let (value, rest) = given[1..].split_once(quote).ok_or(CliError::Computed)?;
            if quote == '"' && is_computed(value) {
                return Err(CliError::Computed);
            }
            (value, rest)
        }
        _ => {
            let (value, rest) = given.split_at(given.find([' ', '\t', ';']).unwrap_or(given.len()));
            if is_computed(value) || value.contains(['\'', '"', '(', '&', '|', '<', '>']) {
                return Err(CliError::Computed);
            }
            (value, rest)
        }
    };
    // Potongan yang menempel di belakang kutip ikut menjadi nilai di shell.
    let is_whole = rest.is_empty() || rest.starts_with([' ', '\t', ';']);
    if is_whole { Ok(value.to_owned()) } else { Err(CliError::Computed) }
}
