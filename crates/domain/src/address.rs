//! Alamat dasar layanan yang kompatibel dengan OpenAI, yaitu nilai `OPENAI_API_BASE`. Aturannya di
//! `docs/06-security.md` bagian "Jaringan".

use std::fmt;

use crate::work::Provider;

const MOST_BYTES: usize = 200;
const HOST_BYTES: usize = 253;
const LABEL_BYTES: usize = 63;
const SCHEME: &str = "https://";
/// Akhiran yang tidak pernah menunjuk ke internet publik.
const LOCAL: [&str; 8] = ["localhost", "local", "internal", "lan", "home", "corp", "intranet", "test"];

/// Host dan jalur dalam satu ejaan, sehingga yang tampil, yang disimpan, dan yang dihubungi selalu sama.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BaseUrl {
    /// Nama domain dalam huruf kecil, dengan port bila bukan 443.
    host: String,
    /// Kosong atau diawali `/`, tanpa `/` di akhir.
    path: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    #[error("alamat dasar harus diawali https://")]
    NotHttps,
    #[error("alamat dasar harus nama domain publik")]
    NotPublic,
    #[error("bentuk alamat dasar tidak bisa dipakai")]
    Malformed,
    #[error("alamat ini milik provider yang sudah tersedia")]
    Known(Provider),
}

impl BaseUrl {
    /// Hanya huruf, angka, dan `._~-` yang diterima di jalurnya. Bentuk lain bisa dibaca berbeda oleh server.
    pub fn parse(text: &str) -> Result<Self, AddressError> {
        let text = text.trim_matches(' ');
        let scheme = text.get(..SCHEME.len()).filter(|scheme| scheme.eq_ignore_ascii_case(SCHEME));
        let rest = &text[scheme.ok_or(AddressError::NotHttps)?.len()..];
        if text.len() > MOST_BYTES {
            return Err(AddressError::Malformed);
        }
        let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
        let (name, port) = match authority.split_once(':') {
            Some((name, port)) => (name, Some(port_of(port).ok_or(AddressError::Malformed)?)),
            None => (authority, None),
        };
        let name = name.to_ascii_lowercase();
        let path = path.strip_suffix('/').unwrap_or(path);
        if !is_name(&name) || !path.split('/').skip(1).all(is_step) {
            return Err(AddressError::Malformed);
        }
        if !is_public_name(&name) {
            return Err(AddressError::NotPublic);
        }
        if let Some(known) = Provider::of_host(&name) {
            return Err(AddressError::Known(known));
        }
        let host = match port {
            None | Some(443) => name,
            Some(port) => format!("{name}:{port}"),
        };
        Ok(Self { host, path: path.to_owned() })
    }

    pub fn host(&self) -> &str {
        &self.host
    }

    pub fn path(&self) -> &str {
        &self.path
    }
}

impl fmt::Display for BaseUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{SCHEME}{}{}", self.host, self.path)
    }
}

fn port_of(text: &str) -> Option<u16> {
    let is_plain =
        text.starts_with(|c: char| matches!(c, '1'..='9')) && text.bytes().all(|b| b.is_ascii_digit());
    if is_plain { text.parse().ok() } else { None }
}

fn is_name(name: &str) -> bool {
    let is_label = |label: &str| {
        (1..=LABEL_BYTES).contains(&label.len())
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    };
    name.len() <= HOST_BYTES && name.split('.').all(is_label)
}

/// Nama domain yang bisa menunjuk ke internet publik, dalam huruf kecil dan tanpa port.
pub fn is_public_host(name: &str) -> bool {
    is_name(name) && is_public_name(name)
}

/// Bagian terakhir yang diawali angka dibaca sebagai alamat IP, juga dalam bentuk `0x7f.1`.
fn is_public_name(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, last)| {
        last.starts_with(|c: char| c.is_ascii_alphabetic()) && !LOCAL.contains(&last)
    })
}

fn is_step(step: &str) -> bool {
    !matches!(step, "" | "." | "..")
        && step.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'~' | b'-'))
}
