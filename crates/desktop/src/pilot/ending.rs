//! "Masa uji coba berakhir". Fiturnya tertutup, tetapi bukti dan data peserta tetap bisa diambil.

use cosmus_app_core::pilot::{PilotStatus, moment};
use gpui::{AnyElement, Context, Div, div, prelude::*, px};

use super::{steps::Told, words};
use crate::{
    shell::Shell,
    text::{Notice, Tone},
    theme,
    widgets::{self, Look, button, fact, heading, line, mono, muted, notice},
};

impl Shell {
    pub(super) fn ended_step(&self, trial: &PilotStatus, cx: &mut Context<Self>) -> AnyElement {
        let divide = || div().w_full().h(px(1.)).bg(theme::now().border);
        let license = trial.license.as_ref();
        let erased = match license.and_then(|license| license.erased_at_ms) {
            Some(at_ms) => format!("Dihapus {}", moment(at_ms)),
            None => "Belum terhapus, dicoba lagi otomatis".into(),
        };
        let about = div()
            .flex()
            .flex_col()
            .gap_3()
            .children(license.map(|license| {
                let at = moment(license.expires_at_ms);
                fact("berakhir", "Berakhir", widgets::text("berakhir-nilai", at))
            }))
            .children(
                license
                    .map(|license| fact("lisensi-id", "ID lisensi", mono("lisensi-id-nilai", &license.id))),
            )
            .child(fact("keychain-lisensi", "Lisensi di Keychain", widgets::text("keychain-nilai", erased)))
            .children(
                self.support()
                    .map(|support| fact("dukungan", "Kontak dukungan", line("dukungan-nilai", support))),
            );
        let content = div()
            .flex()
            .flex_col()
            .gap_5()
            .child(about)
            .when(trial.vault_failed, |content| content.child(self.vault_trouble(cx)))
            .child(divide())
            .child(self.continuing(trial, cx))
            .child(divide())
            .child(self.evidence_section(trial, cx))
            .child(divide())
            .child(self.work_section(cx));
        let told = Told {
            step: None,
            eyebrow: "uji coba · selesai",
            title: "Masa uji coba berakhir".into(),
            body:
                "Agen sudah berhenti dan fitur uji coba tertutup. Bukti persetujuan dan pekerjaan Anda masih \
                   tersimpan di Mac ini."
                    .into(),
            points: vec![
                "Ekspor pekerjaan yang ingin Anda simpan".into(),
                "Hapus data kerja bila sudah tidak diperlukan".into(),
                "Bukti persetujuan disimpan sesuai Pemberitahuan Privasi".into(),
            ],
        };
        self.step(told, content, None, cx)
    }

    /// Lisensi baru. Bila naskahnya sudah berganti, yang baru harus disetujui lebih dulu.
    fn continuing(&self, trial: &PilotStatus, cx: &mut Context<Self>) -> Div {
        if !trial.has_new_terms {
            return self.license_section("Lanjut dengan lisensi baru", cx);
        }
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(heading("lisensi-judul", "Lanjut dengan lisensi baru"))
            .child(notice(
                "naskah-baru",
                &Notice::new(
                    Tone::Attention,
                    "Syaratnya sudah berganti. Baca dan setujui versi barunya, kirim buktinya, lalu masukkan \
                     lisensi yang Anda terima.",
                ),
            ))
            .child(div().flex().child(button(
                "baca-versi-baru",
                "Baca versi baru",
                Look::Primary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.decide_again(window, cx)),
            )))
    }

    /// Ekspor dan penghapusan pekerjaan. Dipakai juga di Pengaturan selama uji coba berjalan.
    pub(super) fn work_section(&self, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let section = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(heading("pekerjaan-judul", "Pekerjaan Anda"))
            .child(muted(
                "pekerjaan-bantuan",
                "Ekspornya berisi tugas, hasil, dan dokumen dalam satu file JSON yang bisa dibaca program lain. \
                 Kunci API, lisensi, dan catatan audit tidak ikut.",
            ));
        let export = button(
            "ekspor-kerja",
            "Ekspor data kerja",
            Look::Secondary,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.export_work(window, cx)),
        );
        if !self.pilot.is_erasing {
            return section.child(div().flex().flex_wrap().gap_3().child(export).child(button(
                "hapus-kerja",
                "Hapus data kerja",
                Look::Plain,
                is_ready,
                cx.listener(|shell, _, _, cx| {
                    shell.pilot.is_erasing = true;
                    cx.notify();
                }),
            )));
        }
        section
            .child(notice(
                "hapus-peringatan",
                &Notice::new(
                    Tone::Danger,
                    "Semua ruang kerja di Mac ini dihapus beserta kuncinya dan tidak bisa dikembalikan, kecuali dari \
                     cadangan milik Anda. Bukti persetujuan tidak ikut terhapus.",
                ),
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(button(
                        "ya-hapus-kerja",
                        self.busy.unwrap_or("Hapus semua data kerja"),
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.erase_work(window, cx)),
                    ))
                    .child(button(
                        "batal-hapus",
                        "Batal",
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, _, cx| {
                            shell.pilot.is_erasing = false;
                            cx.notify();
                        }),
                    )),
            )
    }

    pub(super) fn standing(&self) -> Notice {
        let now_ms = self.feed.app.now_ms();
        self.trial().map_or_else(
            || Notice::new(Tone::Info, "Uji coba belum aktif"),
            |trial| words::standing(trial, now_ms),
        )
    }
}
