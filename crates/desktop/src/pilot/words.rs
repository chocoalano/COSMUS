//! Kalimat khusus uji coba. Semuanya fungsi murni, seperti di `text.rs`.

use cosmus_app_core::{
    Part,
    pilot::{
        Delivery, DeliveryStep, FieldError, LegalError, LicenseError, PilotError, PilotStatus, Stage, date,
    },
};

use crate::text::{self, Notice, Tone};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Mulai dari sini sisa waktunya ditandai.
const NEARLY_OVER_DAYS: i64 = 3;

pub fn error(error: &PilotError) -> Notice {
    let (tone, text) = match error {
        PilotError::Field(error) => (Tone::Attention, field(*error)),
        PilotError::Legal(error) => (Tone::Danger, legal(error)),
        PilotError::License(error) => (Tone::Attention, license_refused(*error)),
        PilotError::AlreadyEnded => (
            Tone::Attention,
            "Lisensi ini sudah pernah berakhir di perangkat ini, jadi tidak bisa dipakai lagi. Minta lisensi baru.",
        ),
        PilotError::NoIssuer => (
            Tone::Danger,
            "Build ini belum memuat kunci penerbit lisensi, jadi belum ada lisensi yang bisa diterima. Hubungi \
             penyelenggara.",
        ),
        PilotError::NoOwner => (Tone::Attention, NO_OWNER),
        PilotError::NotYet => {
            (Tone::Attention, "Langkah ini belum bisa dilakukan. Selesaikan langkah sebelumnya.")
        }
        PilotError::NotWritten(_) => (
            Tone::Danger,
            "File gagal ditulis. Periksa ruang disk dan izin foldernya, lalu simpan lagi. Buktinya tetap utuh di \
             COSMUS.",
        ),
        PilotError::NoRandomness => {
            (Tone::Danger, "Sumber acak perangkat gagal, jadi buktinya tidak dibuat. Ulangi.")
        }
        PilotError::App(error) => return text::app_error(error),
    };
    Notice::new(tone, text)
}

pub const NO_OWNER: &str = "Nomor WhatsApp penerima belum dikonfigurasi di build ini. Simpan PDF buktinya, lalu \
                            kirim lewat kontak dukungan.";

const fn field(error: FieldError) -> &'static str {
    match error {
        FieldError::Name => "Nama harus 2 sampai 80 huruf Latin.",
        FieldError::Invitation => {
            "ID undangan hanya boleh berisi huruf, angka, dan tanda hubung, paling banyak 40 karakter."
        }
        FieldError::Organization => "Isi nama organisasi dan kapasitas Anda, keduanya dengan huruf Latin.",
    }
}

const fn legal(error: &LegalError) -> &'static str {
    match error {
        LegalError::Unfilled(_) => {
            "Naskah syarat di build ini belum lengkap, jadi uji coba belum bisa dimulai. Hubungi penyelenggara."
        }
        LegalError::Unprintable => {
            "Naskah syarat di build ini memuat huruf yang tidak bisa dicetak, jadi uji coba belum bisa dimulai."
        }
    }
}

const fn license_refused(error: LicenseError) -> &'static str {
    match error {
        LicenseError::Malformed => {
            "Ini bukan lisensi COSMUS, atau isinya terpotong. Salin seluruhnya, lalu ulangi."
        }
        LicenseError::Forged => {
            "Tanda tangan lisensi ini tidak sah, jadi ditolak. Minta yang baru dari penyelenggara."
        }
        LicenseError::OtherParticipant => "Lisensi ini diterbitkan untuk peserta lain.",
        LicenseError::OtherEvidence => {
            "Lisensi ini diterbitkan untuk bukti persetujuan lain. Cocokkan ID buktinya dengan penyelenggara."
        }
        LicenseError::OtherInstallation => "Lisensi ini diterbitkan untuk perangkat lain.",
        LicenseError::OtherScope => "Lisensi ini bukan untuk uji coba macOS.",
        LicenseError::NotStarted => {
            "Masa aktif lisensi ini belum dimulai. Periksa tanggalnya, lalu coba lagi nanti."
        }
        LicenseError::Expired => "Masa aktif lisensi ini sudah berakhir.",
    }
}

/// Sampai mana buktinya, tanpa pernah menyebutnya terkirim sebelum pemilik produk mengonfirmasi.
pub fn delivery(status: &PilotStatus) -> Notice {
    match status.delivery_failed {
        Some(DeliveryStep::SaveFailed) => return Notice::new(Tone::Danger, "PDF terakhir gagal disimpan"),
        Some(_) => return Notice::new(Tone::Danger, "WhatsApp gagal dibuka"),
        None => {}
    }
    let (tone, text) = match status.delivery {
        Delivery::NotSent => (Tone::Attention, "Belum dikirim"),
        Delivery::Saved => (Tone::Attention, "PDF tersimpan, belum dikirim"),
        Delivery::AwaitingConfirmation => (Tone::Attention, "Menunggu konfirmasi"),
        Delivery::Received => (Tone::Good, "Diterima pemilik produk"),
    };
    Notice::new(tone, text)
}

/// Keadaan uji cobanya untuk header, layar kunci, dan rincian akun.
pub fn standing(status: &PilotStatus, now_ms: i64) -> Notice {
    match (&status.stage, &status.license) {
        (Stage::Active, Some(license)) => {
            let left = license.expires_at_ms - now_ms;
            let tone = if left < NEARLY_OVER_DAYS * DAY_MS { Tone::Attention } else { Tone::Good };
            Notice::new(tone, format!("Uji coba · sisa {}", text::grace_left(left.max(0))))
        }
        (Stage::Ended, _) => Notice::new(Tone::Attention, "Uji coba berakhir"),
        _ => Notice::new(Tone::Info, "Uji coba belum aktif"),
    }
}

pub fn valid_until(expires_at_ms: i64) -> String {
    format!("Berlaku sampai {}", date(expires_at_ms))
}

/// Mengapa lisensi yang ada belum membuka aplikasi.
pub fn held(status: &PilotStatus, reason: Option<&str>) -> Notice {
    if status.vault_failed {
        return VAULT_FAILED.notice();
    }
    let text = match reason {
        Some("clock_rollback") => {
            "Jam perangkat mundur dari waktu yang terakhir tercatat. Betulkan tanggal dan jamnya di Pengaturan \
             Sistem, lalu periksa lagi. Data Anda tetap tersimpan."
        }
        _ => "Lisensi Anda tersimpan, tetapi sesinya belum terbuka. Periksa lagi.",
    };
    Notice::new(Tone::Attention, text)
}

pub struct Sentence(Tone, &'static str);

impl Sentence {
    pub fn notice(&self) -> Notice {
        Notice::new(self.0, self.1)
    }
}

pub const VAULT_FAILED: Sentence = Sentence(
    Tone::Danger,
    "Keychain tidak bisa dibuka, jadi lisensi belum bisa diperiksa dan fitur uji coba tetap tertutup. Buka kunci \
     Keychain login, lalu periksa lagi.",
);

/// Bagian yang bisa ditahan, untuk disebut di tengah kalimat.
pub(super) const fn part(part: Part) -> &'static str {
    match part {
        Part::Apps => "membaca dan mengendalikan aplikasi lain",
        Part::Agenda => "Kalender dan Pengingat",
        Part::Telegram => "bot Telegram",
        Part::Cloud => "model AI cloud",
        Part::Connectors => "connectors ke layanan lain",
        Part::Guests => "agen coding yang meminta sesi",
        Part::Voice => "bicara dan pembacaan hasil",
    }
}

#[cfg(test)]
mod tests {
    use cosmus_app_core::{
        StoreError,
        pilot::{ConsentEntry, Consented, LicenseEntry},
    };

    use super::*;

    fn status(delivery: Delivery, failed: Option<DeliveryStep>) -> PilotStatus {
        PilotStatus {
            stage: Stage::Evidence,
            participant: None,
            installation_id: "a".into(),
            consent: Some(ConsentEntry {
                id: "CSM-1".into(),
                decision: Consented::Accepted,
                decided_at_ms: 0,
                terms_version: "1.0".into(),
            }),
            has_new_terms: false,
            delivery,
            delivery_failed: failed,
            license: None,
            vault_failed: false,
        }
    }

    /// Membuka WhatsApp tidak pernah disebut terkirim.
    #[test]
    fn only_the_owner_can_make_the_evidence_received() {
        let said = |delivery, failed| delivery_text(&status(delivery, failed));
        assert_eq!(said(Delivery::NotSent, None), "Belum dikirim");
        assert_eq!(said(Delivery::AwaitingConfirmation, None), "Menunggu konfirmasi");
        assert_eq!(said(Delivery::Received, None), "Diterima pemilik produk");
        let failed = said(Delivery::Saved, Some(DeliveryStep::ChatFailed));
        assert_eq!(failed, "WhatsApp gagal dibuka");
        for step in [Delivery::NotSent, Delivery::Saved, Delivery::AwaitingConfirmation] {
            assert!(!said(step, None).contains("Terkirim"));
        }
    }

    fn delivery_text(status: &PilotStatus) -> String {
        delivery(status).text
    }

    #[test]
    fn the_last_days_are_pointed_out() {
        let license = LicenseEntry {
            id: "LIC-1".into(),
            consent_id: "CSM-1".into(),
            starts_at_ms: 0,
            expires_at_ms: 14 * DAY_MS,
            activated_at_ms: 0,
            ended: None,
            erased_at_ms: None,
        };
        let active =
            PilotStatus { stage: Stage::Active, license: Some(license), ..status(Delivery::Received, None) };
        let at = |days| standing(&active, days * DAY_MS);
        assert_eq!((at(1).tone, at(1).text.as_str()), (Tone::Good, "Uji coba · sisa 13 hari"));
        assert_eq!(at(12).tone, Tone::Attention);
        assert_eq!(standing(&active, 14 * DAY_MS - 1).text, "Uji coba · sisa kurang dari 1 jam");
    }

    #[test]
    fn every_refusal_has_its_own_sentence() {
        let errors = [
            PilotError::Field(FieldError::Name),
            PilotError::Field(FieldError::Invitation),
            PilotError::Field(FieldError::Organization),
            PilotError::Legal(LegalError::Unprintable),
            PilotError::Legal(LegalError::Unfilled(vec!["BIAYA".into()])),
            PilotError::License(LicenseError::Malformed),
            PilotError::License(LicenseError::Forged),
            PilotError::License(LicenseError::OtherParticipant),
            PilotError::License(LicenseError::OtherEvidence),
            PilotError::License(LicenseError::OtherInstallation),
            PilotError::License(LicenseError::OtherScope),
            PilotError::License(LicenseError::NotStarted),
            PilotError::License(LicenseError::Expired),
            PilotError::AlreadyEnded,
            PilotError::NoIssuer,
            PilotError::NoOwner,
            PilotError::NotYet,
            PilotError::NotWritten(std::io::Error::other("penuh")),
            PilotError::NoRandomness,
            StoreError::VaultUnavailable.into(),
        ];
        let mut sentences: Vec<_> = errors.iter().map(|e| error(e).text).collect();
        sentences.sort();
        sentences.dedup();
        assert_eq!(sentences.len(), errors.len());
        assert!(sentences.iter().all(|text| !text.contains("SSO")));
    }
}
