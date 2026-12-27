//! Uji coba selama Kantor terbuka: tanggal berakhirnya, dan bagiannya di Pengaturan.

use cosmus_app_core::Part;
use gpui::{Context, Div, div, prelude::*, px};

use super::{steps::span, words};
use crate::{
    shell::{Page, Shell},
    text::Notice,
    widgets::{self, Look, MARGIN, button, chip, eyebrow, fact, mono, muted, notice, section},
};

impl Shell {
    /// Menggantikan keterangan sesi SSO di header, layar kunci, dan rincian akun.
    pub(crate) fn session_label(&self) -> Notice {
        self.standing()
    }

    /// Baris di atas setiap halaman: halaman mana, dan sampai kapan lisensinya berlaku.
    pub(crate) fn trial_strip(&self, cx: &mut Context<Self>) -> Div {
        let place = match self.page {
            Page::Office => "kantor",
            Page::Queue => "menunggu anda",
            Page::Crew => "agen",
            Page::Tasks => "tugas",
            Page::Workflows => "jadwal",
            Page::Inbox => "inbox",
            Page::Knowledge => "pengetahuan",
            Page::History => "riwayat",
            Page::Usage => "pemakaian",
            Page::Models => "model ai",
            Page::Settings => "pengaturan",
            Page::Legal => "syarat dan privasi",
        };
        let trial = self.trial();
        let license = trial.and_then(|trial| trial.license.as_ref());
        div()
            .flex_none()
            .px(px(MARGIN))
            .pt_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(eyebrow("tempat", place))
                    .children(license.map(|license| {
                        let text =
                            Notice::new(self.standing().tone, words::valid_until(license.expires_at_ms));
                        chip("berlaku-sampai", &text)
                    })),
            )
            .when(trial.is_some_and(|trial| trial.vault_failed), |strip| strip.child(self.vault_trouble(cx)))
    }

    /// Bagian pertama di Pengaturan.
    pub(crate) fn trial_section(&self, cx: &mut Context<Self>) -> Div {
        let Some(trial) = self.trial() else { return div() };
        let license = trial.license.as_ref();
        let consent = trial.consent.as_ref();
        let held = Part::ALL.iter().filter(|part| !self.offers(**part));
        let held: Vec<_> = held.map(|part| words::part(*part)).collect();
        section("uji-coba-judul", "Uji coba")
            .child(chip("uji-coba-keadaan", &self.standing()))
            .children(license.map(|license| {
                let text = span(license.starts_at_ms, license.expires_at_ms);
                fact("masa-aktif", "Masa aktif", widgets::text("masa-aktif-nilai", text))
            }))
            .children(license.map(|license| fact("lisensi-id", "ID lisensi", mono("lisensi-id-nilai", &license.id))))
            .children(consent.map(|consent| fact("bukti-id", "ID bukti", mono("bukti-id-nilai", &consent.id))))
            .children(self.support().map(|support| {
                fact("dukungan", "Kontak dukungan", widgets::line("dukungan-nilai", support))
            }))
            .child(muted(
                "uji-coba-bantuan",
                "Saat masa aktifnya habis, agen berhenti, fiturnya tertutup, dan lisensinya dihapus dari Keychain. \
                 Pekerjaan Anda tetap bisa diekspor.",
            ))
            .when(!held.is_empty(), |section| {
                let text = format!(
                    "Ditahan selama uji coba: {}. Bagian ini belum terbukti aman terhadap aplikasi atau layanan yang \
                     asli, jadi tidak bisa dinyalakan.",
                    held.join(", ")
                );
                section.child(widgets::line("yang-ditahan", text))
            })
            .when(trial.has_new_terms, |section| {
                section.child(notice(
                    "naskah-baru",
                    &Notice::new(
                        crate::text::Tone::Attention,
                        "Ada versi baru syarat uji coba. Yang sudah Anda setujui tetap berlaku sampai masa aktifnya \
                         habis.",
                    ),
                ))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(button(
                        "buka-legal",
                        "Syarat dan privasi",
                        Look::Secondary,
                        self.busy.is_none(),
                        cx.listener(|shell, _, window, cx| shell.open_legal(window, cx)),
                    ))
                    .child(self.save_evidence_button(Look::Secondary, cx)),
            )
            .child(self.work_section(cx))
    }
}
