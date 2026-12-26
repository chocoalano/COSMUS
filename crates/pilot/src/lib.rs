//! Aturan uji coba tanpa akun SSO: lisensi, persetujuan, dan buktinya. Desainnya ada di `docs/12-pilot-macos.md`.
//!
//! Crate ini hanya menghitung. Penyimpanannya ada di `storage_sqlite`, dan aplikasi yang memakainya dibangun dengan
//! fitur `pilot`. Build SSO tidak memuatnya.

mod consent;
mod contact;
mod legal;
mod license;
mod pdf;
mod time;

pub use consent::{Consent, Decision, Evidence, FieldError, NAME_CHARS, Organization, Participant};
pub use contact::{Phone, chat_message, chat_url};
pub use legal::{Document, Facts, Kind, LegalError, Part};
pub use license::{Claims, License, LicenseError, PublicKey, SCOPE, SigningKey, digest_reference};
pub use pdf::{Marks, marks_of, render};
pub use time::{date, day_start, moment};

use sha2::{Digest, Sha256};

/// Tanpa I, L, O, dan U, supaya ID yang dibacakan atau diketik ulang tidak tertukar.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("sumber acak OS gagal")]
pub struct NoRandomness;

/// `CSM-7K3M9QRT` dan sejenisnya. Delapan huruf berarti 40 bit acak.
pub fn new_code(prefix: &str) -> Result<String, NoRandomness> {
    let mut bytes = [0; 8];
    getrandom::fill(&mut bytes).map_err(|_| NoRandomness)?;
    let letters: String = bytes.iter().map(|byte| char::from(LETTERS[usize::from(byte % 32)])).collect();
    Ok(format!("{prefix}-{letters}"))
}

pub fn hex_digest(content: &[u8]) -> String {
    Sha256::digest(content).iter().map(|byte| format!("{byte:02x}")).collect()
}
