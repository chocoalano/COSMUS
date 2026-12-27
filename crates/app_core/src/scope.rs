//! Bagian yang bisa ditahan sebuah profil sampai terbukti terhadap aplikasi, perangkat, atau layanan yang asli.
//!
//! Yang ditahan tertutup di tiga tempat: layarnya tidak menawarkannya, tindakannya ditolak di sini, dan jalur keluarnya
//! tidak punya adapter atau tidak pernah mengambil pekerjaan.

use crate::{AppError, AppService};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    /// Membaca dan mengendalikan aplikasi lain, lewat aksesibilitas maupun layar.
    Apps,
    /// Kalender dan Pengingat milik OS.
    Agenda,
    Telegram,
    /// Provider AI di luar perangkat.
    Cloud,
    /// Layanan lain lewat Model Context Protocol.
    Connectors,
    /// Agen coding di komputer ini yang meminta sesi Kendali AI.
    Guests,
    /// Mikrofon, dan pembaca hasil.
    Voice,
}

impl Part {
    pub const ALL: [Self; 7] =
        [Self::Apps, Self::Agenda, Self::Telegram, Self::Cloud, Self::Connectors, Self::Guests, Self::Voice];

    /// Bagian yang dibuka atau dipakai sebuah tindakan. Yang mematikan, mencabut, dan membatalkan tidak disebut, supaya
    /// wewenang lama selalu bisa ditutup.
    fn of(action: &str) -> Option<Self> {
        Some(match action {
            "target.permission" | "target.discover" | "target.add" | "target.enable" | "target.inspect"
            | "task.plan" | "workflow.create" | "workflow.save" | "workflow.activate"
            | "workflow.suggest" | "flow.request" | "flow.resume" | "proposal.accept" | "approval.ask"
            | "approval.approve" | "automation.release" | "control.preview" | "control.start"
            | "control.allow" | "film.on" | "vigil.places" | "vigil.preview" | "vigil.start" => Self::Apps,
            "source.permission" => Self::Agenda,
            "telegram.connect"
            | "telegram.unblock"
            | "telegram.policy"
            | "telegram.test"
            | "telegram.resend"
            | "telegram.pair"
            | "telegram.allow_approval" => Self::Telegram,
            "model.connect" | "model.check" | "model.price" | "cost.limit" | "cloud.allow"
            | "run.preview" => Self::Cloud,
            "connector.add" | "connector.sign_in" | "connector.read" | "connector.tools"
            | "connector.preview" | "connector.start" | "connector.allow" => Self::Connectors,
            "guest.add" => Self::Guests,
            _ => return None,
        })
    }
}

impl AppService {
    /// Build SSO menawarkan semuanya. Profil uji coba hanya yang sudah dibuka pemilik produk.
    pub fn offers(&self, part: Part) -> bool {
        #[cfg(feature = "pilot")]
        if let Some(pilot) = &self.pilot {
            return pilot.offers(part);
        }
        let _ = part;
        true
    }

    pub(crate) fn must_offer(&self, part: Part) -> Result<(), AppError> {
        if self.offers(part) { Ok(()) } else { Err(AppError::Held) }
    }

    /// Diperiksa untuk setiap tindakan, sebelum isi ruang kerja dibaca.
    pub(crate) fn must_offer_for(&self, action: &str) -> Result<(), AppError> {
        Part::of(action).map_or(Ok(()), |part| self.must_offer(part))
    }
}
