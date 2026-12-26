//! Siapa yang menyetujui, dokumen mana, dan kapan.

use crate::{Document, NoRandomness, hex_digest, new_code, pdf};

pub const NAME_CHARS: usize = 80;
const ID_CHARS: usize = 40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FieldError {
    #[error("nama harus 2 sampai 80 huruf Latin")]
    Name,
    #[error("ID undangan hanya boleh berisi huruf, angka, dan tanda hubung, paling banyak 40 karakter")]
    Invitation,
    #[error("nama organisasi dan kapasitas Anda harus diisi bersama, dengan huruf Latin")]
    Organization,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Organization {
    pub name: String,
    /// Misalnya "Manajer Operasional", yang menjelaskan wewenangnya mewakili organisasi.
    pub capacity: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    /// ID undangan, atau ID yang dibuat sekali di perangkat ini. Tidak berubah selama uji coba.
    pub id: String,
    pub name: String,
    pub organization: Option<Organization>,
}

impl Participant {
    /// Isian yang kosong untuk `invitation` menghasilkan ID baru. Organisasi dan kapasitas harus ada dua-duanya atau
    /// tidak sama sekali.
    pub fn new(invitation: &str, name: &str, organization: &str, capacity: &str) -> Result<Self, FieldError> {
        let name = tidy(name);
        if name.chars().count() < 2 || !is_printable(&name) {
            return Err(FieldError::Name);
        }
        let (organization, capacity) = (tidy(organization), tidy(capacity));
        let organization = match (organization.is_empty(), capacity.is_empty()) {
            (true, true) => None,
            (false, false) if is_printable(&organization) && is_printable(&capacity) => {
                Some(Organization { name: organization, capacity })
            }
            _ => return Err(FieldError::Organization),
        };
        let invitation = invitation.trim().to_uppercase();
        let id = if invitation.is_empty() {
            new_code("PST").map_err(|NoRandomness| FieldError::Invitation)?
        } else if invitation.len() <= ID_CHARS
            && invitation.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        {
            invitation
        } else {
            return Err(FieldError::Invitation);
        };
        Ok(Self { id, name, organization })
    }
}

fn tidy(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Huruf lain tidak punya bentuk di PDF buktinya, dan nama yang tercetak sebagai tanda tanya bukan bukti.
fn is_printable(text: &str) -> bool {
    text.chars().count() <= NAME_CHARS && text.chars().all(|c| pdf::code_of(c).is_some())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Accepted,
    Declined,
}

impl Decision {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Accepted => "accepted",
            Self::Declined => "declined",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [Self::Accepted, Self::Declined].into_iter().find(|decision| decision.as_str() == text)
    }
}

/// Keputusan seorang peserta atas dokumen yang benar-benar ditampilkan kepadanya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Consent {
    pub id: String,
    pub participant: Participant,
    pub decision: Decision,
    pub decided_at_ms: i64,
    pub terms: Document,
    pub privacy: Document,
    pub app_version: String,
}

/// Persetujuan bersama PDF-nya. PDF dibuat satu kali, lalu disimpan dan diekspor sebagai byte yang sama.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Evidence {
    pub consent: Consent,
    pub pdf: Vec<u8>,
    pub pdf_sha256: String,
}

impl Consent {
    /// Mengikat semua isinya, termasuk naskah kedua dokumen. Dicetak di PDF dan disimpan bersama rekamannya.
    pub fn digest(&self) -> String {
        let at = self.decided_at_ms.to_string();
        let (organization, capacity) = match &self.participant.organization {
            Some(organization) => (organization.name.as_str(), organization.capacity.as_str()),
            None => ("", ""),
        };
        let (terms, privacy) = (self.terms.digest(), self.privacy.digest());
        let fields = [
            "cosmus/persetujuan/v1",
            &self.id,
            &self.participant.id,
            &self.participant.name,
            organization,
            capacity,
            self.decision.as_str(),
            &at,
            &terms,
            &privacy,
            &self.app_version,
        ];
        // Panjang tiap bagian ikut dihitung, sehingga dua isi yang berbeda tidak pernah menjadi masukan yang sama.
        let mut content = Vec::new();
        for field in fields {
            content.extend_from_slice(&(field.len() as u64).to_be_bytes());
            content.extend_from_slice(field.as_bytes());
        }
        hex_digest(&content)
    }

    pub fn into_evidence(self) -> Evidence {
        let pdf = pdf::render(&self);
        Evidence { pdf_sha256: hex_digest(&pdf), pdf, consent: self }
    }
}
