//! Lisensi bertanda tangan Ed25519. Isinya terbaca siapa pun, tetapi hanya pemegang kunci penerbit yang bisa
//! membuatnya. Aplikasi hanya memuat kunci publiknya.

use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use ed25519_dalek::{Signature, Signer, VerifyingKey};
use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use crate::{NoRandomness, hex_digest};

/// Satu-satunya cakupan yang dikenal build ini.
pub const SCOPE: &str = "pilot.macos";
const HEADER: &str = "COSMUS1";
/// Lisensi yang sah jauh lebih pendek. Isi yang lebih panjang ditolak sebelum diurai.
const LONGEST: usize = 4_096;
/// Jam perangkat dan jam penerbit boleh berbeda sebesar ini.
const CLOCK_SKEW_MS: i64 = 5 * 60 * 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LicenseError {
    #[error("ini bukan lisensi COSMUS, atau isinya terpotong")]
    Malformed,
    #[error("tanda tangan lisensi tidak sah")]
    Forged,
    #[error("lisensi ini diterbitkan untuk peserta lain")]
    OtherParticipant,
    #[error("lisensi ini diterbitkan untuk bukti persetujuan lain")]
    OtherEvidence,
    #[error("lisensi ini diterbitkan untuk perangkat lain")]
    OtherInstallation,
    #[error("cakupan lisensi ini bukan uji coba macOS")]
    OtherScope,
    #[error("masa aktif lisensi ini belum dimulai")]
    NotStarted,
    #[error("masa aktif lisensi ini sudah berakhir")]
    Expired,
}

/// Yang dijamin tanda tangannya. Waktu dalam milidetik Unix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Claims {
    pub id: String,
    pub participant_id: String,
    pub evidence_id: String,
    /// Sidik jari PDF yang diterima pemilik produk. Inilah konfirmasi bahwa buktinya sampai.
    pub evidence_sha256: String,
    pub scope: String,
    pub starts_at_ms: i64,
    pub expires_at_ms: i64,
    pub issued_at_ms: i64,
    /// Hanya diisi bila lisensinya dibatasi untuk satu instalasi.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub installation_id: Option<String>,
    /// Sidik jari nilai referensi milik pemilik produk. Nilai aslinya hanya ada di catatan penerbit.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

/// Kunci penerbit. Hanya ada di lingkungan pemilik produk, tidak pernah di aplikasi.
pub struct SigningKey(ed25519_dalek::SigningKey);

impl SigningKey {
    pub fn generate() -> Result<Self, NoRandomness> {
        let mut seed = Zeroizing::new([0; 32]);
        getrandom::fill(&mut *seed).map_err(|_| NoRandomness)?;
        Ok(Self::from_seed(&seed))
    }

    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self(ed25519_dalek::SigningKey::from_bytes(seed))
    }

    pub fn seed(&self) -> Zeroizing<[u8; 32]> {
        Zeroizing::new(self.0.to_bytes())
    }

    pub fn public(&self) -> PublicKey {
        PublicKey(self.0.verifying_key())
    }

    /// Kodenya satu baris, supaya bisa dikirim lewat chat maupun disimpan sebagai berkas.
    pub fn issue(&self, claims: &Claims) -> String {
        let payload =
            URL_SAFE_NO_PAD.encode(serde_json::to_vec(claims).expect("isi lisensi selalu bisa ditulis"));
        let signed = format!("{HEADER}.{payload}");
        let signature = URL_SAFE_NO_PAD.encode(self.0.sign(signed.as_bytes()).to_bytes());
        format!("{signed}.{signature}")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicKey(VerifyingKey);

impl PublicKey {
    pub fn parse(text: &str) -> Option<Self> {
        let bytes: [u8; 32] = URL_SAFE_NO_PAD.decode(text.trim()).ok()?.try_into().ok()?;
        let key = VerifyingKey::from_bytes(&bytes).ok()?;
        (!key.is_weak()).then_some(Self(key))
    }
}

impl std::fmt::Display for PublicKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&URL_SAFE_NO_PAD.encode(self.0.as_bytes()))
    }
}

/// Lisensi yang tanda tangannya sudah diperiksa. Berlaku tidaknya diputuskan [`License::check`].
#[derive(Clone, PartialEq, Eq)]
pub struct License {
    claims: Claims,
    code: Zeroizing<String>,
}

/// Kodenya tidak pernah ikut ke log.
impl std::fmt::Debug for License {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("License").field("id", &self.claims.id).finish_non_exhaustive()
    }
}

impl License {
    /// Spasi dan baris baru dibuang, karena aplikasi chat memecah kode yang panjang.
    pub fn read(text: &str, issuer: &PublicKey) -> Result<Self, LicenseError> {
        if text.len() > LONGEST {
            return Err(LicenseError::Malformed);
        }
        let code: String = text.chars().filter(|c| !c.is_whitespace()).collect();
        let (signed, signature) = code.rsplit_once('.').ok_or(LicenseError::Malformed)?;
        let payload = signed.strip_prefix(HEADER).and_then(|rest| rest.strip_prefix('.'));
        let payload = payload.ok_or(LicenseError::Malformed)?;
        let decode = |part: &str| URL_SAFE_NO_PAD.decode(part).map_err(|_| LicenseError::Malformed);
        let signature = Signature::from_slice(&decode(signature)?).map_err(|_| LicenseError::Malformed)?;
        issuer.0.verify_strict(signed.as_bytes(), &signature).map_err(|_| LicenseError::Forged)?;
        let claims: Claims =
            serde_json::from_slice(&decode(payload)?).map_err(|_| LicenseError::Malformed)?;
        if claims.expires_at_ms <= claims.starts_at_ms {
            return Err(LicenseError::Malformed);
        }
        Ok(Self { claims, code: Zeroizing::new(code) })
    }

    pub fn claims(&self) -> &Claims {
        &self.claims
    }

    /// Bentuk yang disimpan di vault OS.
    pub fn code(&self) -> &str {
        &self.code
    }

    /// Untuk siapa lisensi ini. Tidak bergantung pada waktu.
    pub fn is_for(
        &self,
        participant_id: &str,
        evidence_id: &str,
        evidence_sha256: &str,
        installation_id: &str,
    ) -> Result<(), LicenseError> {
        let claims = &self.claims;
        if claims.scope != SCOPE {
            Err(LicenseError::OtherScope)
        } else if claims.participant_id != participant_id {
            Err(LicenseError::OtherParticipant)
        } else if claims.evidence_id != evidence_id || claims.evidence_sha256 != evidence_sha256 {
            Err(LicenseError::OtherEvidence)
        } else if claims.installation_id.as_deref().is_some_and(|id| id != installation_id) {
            Err(LicenseError::OtherInstallation)
        } else {
            Ok(())
        }
    }

    /// `now_ms` harus waktu yang tidak pernah mundur. Tepat pada waktu berakhirnya, lisensi sudah tidak berlaku.
    pub fn check(&self, now_ms: i64) -> Result<(), LicenseError> {
        if now_ms >= self.claims.expires_at_ms {
            Err(LicenseError::Expired)
        } else if now_ms < self.claims.starts_at_ms - CLOCK_SKEW_MS {
            Err(LicenseError::NotStarted)
        } else {
            Ok(())
        }
    }
}

/// Mencocokkan lisensi dengan catatan penerbit tanpa membagikan nilainya kepada peserta.
pub fn digest_reference(reference: &str) -> String {
    hex_digest(format!("cosmus/referensi/{}", reference.trim().to_lowercase()).as_bytes())[..16].to_owned()
}
