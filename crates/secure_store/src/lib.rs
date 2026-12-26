//! Vault OS dan kunci data. Aturannya ada di `docs/03-database.md` bagian "Enkripsi dan koneksi".

use std::{fmt, path::Path};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::{
    KeyInit, XChaCha20Poly1305, XNonce,
    aead::{Aead, Payload},
};
use hkdf::Hkdf;
use sha2::Sha256;
pub use zeroize::Zeroizing;

#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("vault OS tidak tersedia atau terkunci")]
    Unavailable,
}

/// Penyimpan rahasia. Implementasinya tidak boleh menulis ke file biasa sebagai pengganti.
pub trait Vault {
    fn read(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError>;
    fn write(&self, name: &str, secret: &[u8]) -> Result<(), VaultError>;
    fn delete(&self, name: &str) -> Result<(), VaultError>;
}

/// Keychain Services, Credential Manager, atau Secret Service menurut platform.
pub struct OsVault {
    service: &'static str,
}

impl OsVault {
    pub const fn new(service: &'static str) -> Self {
        Self { service }
    }

    fn entry(&self, name: &str) -> Result<keyring::v1::Entry, VaultError> {
        keyring::v1::Entry::new(self.service, name).map_err(|_| VaultError::Unavailable)
    }
}

impl Vault for OsVault {
    fn read(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        match self.entry(name)?.get_secret() {
            Ok(secret) => Ok(Some(Zeroizing::new(secret))),
            Err(keyring::v1::Error::NoEntry) => Ok(None),
            Err(_) => Err(VaultError::Unavailable),
        }
    }

    fn write(&self, name: &str, secret: &[u8]) -> Result<(), VaultError> {
        self.entry(name)?.set_secret(secret).map_err(|_| VaultError::Unavailable)
    }

    fn delete(&self, name: &str) -> Result<(), VaultError> {
        match self.entry(name)?.delete_credential() {
            Ok(()) | Err(keyring::v1::Error::NoEntry) => Ok(()),
            Err(_) => Err(VaultError::Unavailable),
        }
    }
}

/// Kunci 32 byte. Dihapus dari memori saat dilepas, tanpa `Clone`, `Display`, atau serialisasi.
pub struct DataKey(Zeroizing<[u8; 32]>);

impl DataKey {
    pub fn from_bytes(bytes: [u8; 32]) -> Self {
        Self(Zeroizing::new(bytes))
    }

    pub fn expose(&self) -> &[u8; 32] {
        &self.0
    }

    /// HKDF-SHA256. `context` membedakan kegunaan, misalnya `audit/v1`.
    pub fn derive(&self, context: &str) -> Self {
        let mut out = Zeroizing::new([0; 32]);
        Hkdf::<Sha256>::new(None, self.expose())
            .expand(context.as_bytes(), &mut *out)
            .expect("32 byte selalu di bawah batas HKDF-SHA256");
        Self(out)
    }

    fn random() -> Result<Self, KeyError> {
        let mut bytes = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *bytes).map_err(|_| KeyError::NoRandomness)?;
        Ok(Self(bytes))
    }
}

impl fmt::Debug for DataKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("DataKey(disensor)")
    }
}

#[derive(Debug, thiserror::Error)]
pub enum KeyError {
    #[error("vault OS tidak tersedia atau terkunci")]
    VaultUnavailable,
    #[error("data ada, tetapi kuncinya tidak ada di vault")]
    Lost,
    #[error("isi vault bukan kunci yang sah")]
    Corrupt,
    #[error("vault sudah menyimpan kunci lain untuk data ini")]
    Different,
    #[error("sumber acak OS gagal")]
    NoRandomness,
}

impl From<VaultError> for KeyError {
    fn from(VaultError::Unavailable: VaultError) -> Self {
        Self::VaultUnavailable
    }
}

/// Kunci untuk `database`. Kunci baru hanya dibuat bila file itu belum ada, karena mengganti kunci yang
/// hilang akan menutup jalan pemulihan data lama.
pub fn database_key(vault: &dyn Vault, name: &str, database: &Path) -> Result<DataKey, KeyError> {
    if let Some(key) = stored_key(vault, name)? {
        return Ok(key);
    }
    if database.symlink_metadata().is_ok() {
        return Err(KeyError::Lost);
    }
    let key = DataKey::random()?;
    put_key(vault, name, &key)?;
    Ok(key)
}

/// Menyimpan kunci yang datanya sudah ada, misalnya dari cadangan. Kunci lain yang sudah tersimpan tidak ditimpa.
pub fn put_key(vault: &dyn Vault, name: &str, key: &DataKey) -> Result<(), KeyError> {
    match stored_key(vault, name)? {
        Some(stored) if stored.expose() == key.expose() => return Ok(()),
        Some(_) => return Err(KeyError::Different),
        None => vault.write(name, key.expose())?,
    }
    // Baca ulang: data yang ditulis dengan kunci yang tidak tersimpan tidak bisa dibuka lagi.
    match stored_key(vault, name)? {
        Some(stored) if stored.expose() == key.expose() => Ok(()),
        _ => Err(KeyError::VaultUnavailable),
    }
}

/// Kunci yang sudah tersimpan, atau `None` bila belum pernah dibuat.
pub fn stored_key(vault: &dyn Vault, name: &str) -> Result<Option<DataKey>, KeyError> {
    let Some(secret) = vault.read(name)? else { return Ok(None) };
    let bytes: &[u8; 32] = secret.as_slice().try_into().map_err(|_| KeyError::Corrupt)?;
    Ok(Some(DataKey::from_bytes(*bytes)))
}

/// Penanda versi format. Ikut diautentikasi. ID artefak terikat lewat kuncinya.
const ARTIFACT_V1: &[u8; 8] = b"COSMUSA1";
const NONCE_BYTES: usize = 24;

#[derive(Debug, thiserror::Error)]
#[error("artefak rusak, dipindah, atau bukan milik workspace ini")]
pub struct ArtifactRefused;

/// Mengunci satu artefak: penanda versi, nonce acak 24 byte, lalu isi XChaCha20-Poly1305 beserta tag-nya.
/// Kuncinya turunan DEK untuk ID ini, sehingga isi yang dipindah ke ID lain tidak terbuka.
pub fn seal_artifact(dek: &DataKey, id: &str, content: &[u8]) -> Result<Vec<u8>, KeyError> {
    let mut nonce = [0; NONCE_BYTES];
    getrandom::fill(&mut nonce).map_err(|_| KeyError::NoRandomness)?;
    let payload = Payload { msg: content, aad: ARTIFACT_V1 };
    let sealed = artifact_cipher(dek, id)
        .encrypt(&XNonce::from(nonce), payload)
        .expect("satu artefak jauh di bawah batas 256 GiB XChaCha20-Poly1305");
    Ok([ARTIFACT_V1, nonce.as_slice(), &sealed].concat())
}

pub fn open_artifact(dek: &DataKey, id: &str, stored: &[u8]) -> Result<Zeroizing<Vec<u8>>, ArtifactRefused> {
    let rest = stored.strip_prefix(ARTIFACT_V1).ok_or(ArtifactRefused)?;
    let (nonce, sealed) = rest.split_first_chunk::<NONCE_BYTES>().ok_or(ArtifactRefused)?;
    let payload = Payload { msg: sealed, aad: ARTIFACT_V1 };
    let content = artifact_cipher(dek, id).decrypt(&XNonce::from(*nonce), payload);
    content.map(Zeroizing::new).map_err(|_| ArtifactRefused)
}

fn artifact_cipher(dek: &DataKey, id: &str) -> XChaCha20Poly1305 {
    XChaCha20Poly1305::new(dek.derive(&format!("artifact/{id}")).expose().into())
}

/// Panjang minimal passphrase cadangan. File cadangan bisa ditebak tanpa batas percobaan.
pub const PASSPHRASE_CHARS: usize = 12;
const SALT_BYTES: usize = 16;

#[derive(Debug, thiserror::Error)]
#[error("passphrase salah, atau isinya berubah")]
pub struct PassphraseRefused;

/// Argon2id dengan 64 MiB dan 3 putaran, untuk PIN dan passphrase.
pub fn stretch(secret: &str, salt: &[u8]) -> DataKey {
    let params = Params::new(64 * 1024, 3, 1, Some(32)).expect("parameter tetap yang sah");
    let mut out = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(secret.as_bytes(), salt, &mut *out)
        .expect("panjang rahasia, salt, dan hasil berada dalam batas Argon2");
    DataKey(out)
}

/// Mengunci `content` dengan passphrase: salt acak 16 byte, nonce acak 24 byte, lalu isi XChaCha20-Poly1305.
/// `context` ikut diautentikasi dan harus sama saat dibuka.
pub fn seal_with_passphrase(passphrase: &str, context: &[u8], content: &[u8]) -> Result<Vec<u8>, KeyError> {
    let (mut salt, mut nonce) = ([0; SALT_BYTES], [0; NONCE_BYTES]);
    getrandom::fill(&mut salt).map_err(|_| KeyError::NoRandomness)?;
    getrandom::fill(&mut nonce).map_err(|_| KeyError::NoRandomness)?;
    let sealed = XChaCha20Poly1305::new(stretch(passphrase, &salt).expose().into())
        .encrypt(&XNonce::from(nonce), Payload { msg: content, aad: context })
        .expect("kepala cadangan jauh di bawah batas 256 GiB XChaCha20-Poly1305");
    Ok([salt.as_slice(), &nonce, &sealed].concat())
}

pub fn open_with_passphrase(
    passphrase: &str,
    context: &[u8],
    stored: &[u8],
) -> Result<Zeroizing<Vec<u8>>, PassphraseRefused> {
    let (salt, rest) = stored.split_first_chunk::<SALT_BYTES>().ok_or(PassphraseRefused)?;
    let (nonce, sealed) = rest.split_first_chunk::<NONCE_BYTES>().ok_or(PassphraseRefused)?;
    let content = XChaCha20Poly1305::new(stretch(passphrase, salt).expose().into())
        .decrypt(&XNonce::from(*nonce), Payload { msg: sealed, aad: context });
    content.map(Zeroizing::new).map_err(|_| PassphraseRefused)
}
