//! Konfigurasi privat uji coba. Build rilis menanamnya saat dikompilasi, sehingga peserta tidak bisa menggantinya.

use std::collections::HashMap;

use cosmus_pilot::{Document, Facts, LegalError, Phone, PublicKey};

use crate::{SettingsError, scope::Part};

/// Diganti setiap kali naskahnya berubah. Persetujuan lama tetap memakai salinannya sendiri.
pub const LEGAL_VERSION: &str = "1.0";
const EFFECTIVE: &str = "9 Januari 2027";
const TERMS: &str = include_str!("../../../../docs/legal/syarat-uji-coba.md");
const PRIVACY: &str = include_str!("../../../../docs/legal/pemberitahuan-privasi.md");

/// Setiap nilai, penandanya di naskah legal, dan isi yang tertanam di build ini.
const VALUES: [(&str, Option<&str>, Option<&str>); 13] = [
    ("PILOT_OWNER_NAME", None, option_env!("PILOT_OWNER_NAME")),
    ("PILOT_OWNER_WHATSAPP", Some("WHATSAPP_PEMILIK"), option_env!("PILOT_OWNER_WHATSAPP")),
    ("PILOT_LICENSE_PUBLIC_KEY", None, option_env!("PILOT_LICENSE_PUBLIC_KEY")),
    ("PILOT_ORGANIZER_NAME", Some("PENYELENGGARA_NAMA"), option_env!("PILOT_ORGANIZER_NAME")),
    ("PILOT_ORGANIZER_FORM", Some("PENYELENGGARA_BENTUK"), option_env!("PILOT_ORGANIZER_FORM")),
    ("PILOT_ORGANIZER_ADDRESS", Some("PENYELENGGARA_ALAMAT"), option_env!("PILOT_ORGANIZER_ADDRESS")),
    ("PILOT_SUPPORT_CONTACT", Some("KONTAK_DUKUNGAN"), option_env!("PILOT_SUPPORT_CONTACT")),
    ("PILOT_PRIVACY_CONTACT", Some("KONTAK_PRIVASI"), option_env!("PILOT_PRIVACY_CONTACT")),
    ("PILOT_TRIAL_DAYS", Some("DURASI_HARI"), option_env!("PILOT_TRIAL_DAYS")),
    ("PILOT_FEE", Some("BIAYA"), option_env!("PILOT_FEE")),
    ("PILOT_DISPUTE_VENUE", Some("DOMISILI_SENGKETA"), option_env!("PILOT_DISPUTE_VENUE")),
    ("PILOT_EVIDENCE_RETENTION", Some("RETENSI_BUKTI"), option_env!("PILOT_EVIDENCE_RETENTION")),
    ("PILOT_OPEN_PARTS", None, option_env!("PILOT_OPEN_PARTS")),
];

/// Bagian yang boleh dibuka pemilik produk lewat konfigurasi, sesudah pengujian di `docs/12-pilot-macos.md` dijalankan
/// terhadap layanannya. Mengendalikan aplikasi lain tidak ada di sini, karena masih harus dibuktikan di kodenya.
const OPENABLE: [(&str, Part); 3] =
    [("cloud", Part::Cloud), ("telegram", Part::Telegram), ("kalender", Part::Agenda)];

/// Nomor tujuan bukti, bersama nama yang ditampilkan sebelum peserta mengirim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    pub name: String,
    pub phone: Phone,
}

#[derive(Debug, Clone, Default)]
pub struct PilotConfig {
    /// `None` berarti tujuan pengirimannya belum dikonfigurasi.
    pub owner: Option<Owner>,
    /// Kunci publik penerbit lisensi. Tanpa itu tidak ada lisensi yang bisa diterima.
    pub issuer: Option<PublicKey>,
    pub support: Option<String>,
    pub facts: Facts,
    /// Kosong berarti semua yang bisa ditahan tetap ditahan.
    pub open: Vec<Part>,
    /// Pengganti naskah bawaan, untuk pengujian versi baru.
    pub legal: Option<Legal>,
}

#[derive(Debug, Clone, Copy)]
pub struct Legal {
    pub version: &'static str,
    pub effective: &'static str,
    pub terms: &'static str,
    pub privacy: &'static str,
}

impl PilotConfig {
    /// `env` hanya dibaca di build pengembangan. Nilai yang ada tetapi tidak sah menghentikan aplikasi, sedangkan yang
    /// kosong hanya menahan langkah yang membutuhkannya.
    pub fn load(is_development: bool, env: &HashMap<String, String>) -> Result<Self, SettingsError> {
        let value = |name: &str| {
            let (.., embedded) = VALUES.iter().find(|(known, ..)| *known == name)?;
            let given = env.get(name).filter(|_| is_development).map(String::as_str);
            given.or(*embedded).map(str::trim).filter(|value| !value.is_empty())
        };
        let checked = |name: &'static str, is_valid: bool| match value(name) {
            Some(_) if !is_valid => Err(SettingsError::Invalid(name)),
            _ => Ok(()),
        };
        let phone = value("PILOT_OWNER_WHATSAPP").and_then(Phone::parse);
        checked("PILOT_OWNER_WHATSAPP", phone.is_some())?;
        let issuer = value("PILOT_LICENSE_PUBLIC_KEY").and_then(PublicKey::parse);
        checked("PILOT_LICENSE_PUBLIC_KEY", issuer.is_some())?;
        let days = value("PILOT_TRIAL_DAYS").and_then(|days| days.parse::<u16>().ok());
        checked("PILOT_TRIAL_DAYS", days.is_some_and(|days| (1..=366).contains(&days)))?;

        let names = value("PILOT_OPEN_PARTS").unwrap_or_default();
        let names = names.split(',').map(str::trim).filter(|name| !name.is_empty());
        let part = |name| OPENABLE.iter().find(|(known, _)| *known == name).map(|(_, part)| *part);
        let open: Option<Vec<_>> = names.map(part).collect();
        checked("PILOT_OPEN_PARTS", open.is_some())?;

        let mut facts: Facts = VALUES
            .iter()
            .filter_map(|(name, blank, _)| Some(((*blank)?.to_owned(), value(name)?.to_owned())))
            .collect();
        if let Some(phone) = &phone {
            facts.insert("WHATSAPP_PEMILIK".into(), phone.to_string());
        }
        let owner = value("PILOT_OWNER_NAME").zip(phone);
        Ok(Self {
            owner: owner.map(|(name, phone)| Owner { name: name.to_owned(), phone }),
            issuer,
            support: value("PILOT_SUPPORT_CONTACT").map(str::to_owned),
            facts,
            open: open.unwrap_or_default(),
            legal: None,
        })
    }

    pub(super) fn legal_version(&self) -> &'static str {
        self.legal.map_or(LEGAL_VERSION, |legal| legal.version)
    }

    /// Syarat dan Pemberitahuan Privasi yang siap ditampilkan. Gagal selama ada penanda yang belum diisi.
    pub fn documents(&self) -> Result<(Document, Document), LegalError> {
        let legal = self.legal.unwrap_or(Legal {
            version: LEGAL_VERSION,
            effective: EFFECTIVE,
            terms: TERMS,
            privacy: PRIVACY,
        });
        let fill = |text| Document::fill(text, legal.version, legal.effective, &self.facts);
        Ok((fill(legal.terms)?, fill(legal.privacy)?))
    }
}
