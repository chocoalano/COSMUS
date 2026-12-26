//! Konfigurasi, penerbit, dan langkah peserta untuk menguji profil uji coba.

use cosmus_app_core::{
    AppService,
    pilot::{Legal, Owner, Phone, PilotConfig},
};
use cosmus_pilot::{Claims, SCOPE, SigningKey, hex_digest};

use super::{
    Backstage,
    sso::perangkat::{DAY, T0},
};

pub const TERMS: Legal = Legal {
    version: "1.0",
    effective: "9 Januari 2027",
    terms: include_str!("../../../../docs/legal/syarat-uji-coba.md"),
    privacy: include_str!("../../../../docs/legal/pemberitahuan-privasi.md"),
};

pub fn issuer() -> SigningKey {
    SigningKey::from_seed(&[7; 32])
}

/// Nilai contoh. Tidak satu pun milik orang atau badan yang nyata.
pub fn config() -> PilotConfig {
    let facts = [
        ("WHATSAPP_PEMILIK", "+447700900123"),
        ("PENYELENGGARA_NAMA", "PT Contoh Penyelenggara"),
        ("PENYELENGGARA_BENTUK", "perseroan terbatas"),
        ("PENYELENGGARA_ALAMAT", "Jalan Contoh 1, Jakarta"),
        ("KONTAK_DUKUNGAN", "dukungan@contoh.id, telepon 021 5550100"),
        ("KONTAK_PRIVASI", "privasi@contoh.id"),
        ("DURASI_HARI", "14"),
        ("BIAYA", "tidak ada"),
        ("DOMISILI_SENGKETA", "Pengadilan Negeri Jakarta Selatan"),
        ("RETENSI_BUKTI", "5 tahun"),
    ];
    PilotConfig {
        owner: Some(Owner { name: "Pemilik Contoh".into(), phone: Phone::parse("+44 7700 900123").unwrap() }),
        issuer: Some(issuer().public()),
        support: Some("dukungan@contoh.id, telepon 021 5550100".into()),
        facts: facts.map(|(name, value)| (name.to_owned(), value.to_owned())).into(),
        open: Vec::new(),
        legal: Some(TERMS),
    }
}

pub fn with(app: AppService, config: PilotConfig) -> AppService {
    app.with_pilot(config).unwrap()
}

impl Backstage {
    /// Yang dilakukan pemilik produk sesudah menerima PDF-nya: menerbitkan lisensi untuk bukti itu, selama `days`.
    pub fn issue(&self, id: &str, days: i64) -> String {
        let status = self.app.pilot_status().unwrap();
        let evidence_id = status.consent.expect("bukti sudah ada").id;
        let pdf = self.app.evidence_pdf(&evidence_id).unwrap();
        let now_ms = self.app.now_ms();
        issuer().issue(&Claims {
            id: id.into(),
            participant_id: status.participant.unwrap().id,
            evidence_id,
            evidence_sha256: hex_digest(&pdf),
            scope: SCOPE.into(),
            starts_at_ms: now_ms.max(T0),
            expires_at_ms: now_ms + days * DAY,
            issued_at_ms: now_ms,
            installation_id: None,
            reference: None,
        })
    }

    /// Persetujuan lengkap tanpa menyentuh jendela.
    pub fn agree(&self) -> String {
        self.app
            .save_participant("UND-7", "Sitti Rahma", "PT Contoh Sentosa", "Manajer Operasional")
            .unwrap();
        let shown = self.app.pilot_config().unwrap().documents().unwrap();
        self.app.decide_terms(cosmus_app_core::pilot::Consented::Accepted, &shown).unwrap()
    }

    /// Kantor sudah terbuka dengan lisensi `days` hari.
    pub fn licensed(&self, days: i64) {
        self.agree();
        self.app.activate_license(&self.issue("LIC-1", days)).unwrap();
    }
}
