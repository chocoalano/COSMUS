//! Bagian **Kesiapan** di Pengaturan. Pemeriksaannya hanya melihat, dan laporannya bisa disalin tanpa membawa nama, alamat,
//! atau ID apa pun.

use cosmus_app_core::{Checked, Fitness};
use gpui::{ClipboardItem, Context, Div, Role, div, prelude::*, px};

use crate::{
    shell::Shell,
    text::{self, Notice, Tone},
    widgets::{Look, button, chip, line, muted, section},
};

const ABOUT: &str =
    "Memeriksa apa yang dibutuhkan COSMUS di perangkat ini. Tidak ada yang diubah, dikirim, atau diminta.";
const REPORT: &str = "Laporannya berisi daftar ini serta versi COSMUS dan sistemnya. Tidak ada nama, alamat, atau isi \
                      pekerjaan di dalamnya.";

#[derive(Default)]
pub(crate) struct CheckUp {
    /// Hasil pemeriksaan terakhir di layar ini.
    found: Vec<Checked>,
    is_running: bool,
}

impl Shell {
    /// Membaca seluruh catatan audit dan bertanya kepada OS, jadi tidak ditunggu layar.
    fn check_up(&mut self, cx: &mut Context<Self>) {
        self.check_up.is_running = true;
        self.notice = None;
        let app = self.feed.app.clone();
        let job = self.runtime.spawn_blocking(move || app.check_up());
        cx.spawn(async move |this, cx| {
            let found = job.await;
            let _ = this.update(cx, |shell, cx| {
                // Terkunci atau berpindah akun selama memeriksa membuang hasilnya.
                if std::mem::take(&mut shell.check_up.is_running) {
                    match found {
                        Ok(Ok(found)) => shell.check_up.found = found,
                        Ok(Err(error)) => shell.note(&error),
                        Err(_) => shell.notice = Some(text::crashed()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
    }

    pub(crate) fn check_up_section(&self, cx: &mut Context<Self>) -> Div {
        let CheckUp { found, is_running } = &self.check_up;
        let check = button(
            "periksa-kesiapan",
            if *is_running { "Memeriksa…" } else { "Periksa sekarang" },
            Look::Secondary,
            !is_running,
            cx.listener(|shell, _, _, cx| shell.check_up(cx)),
        );
        let copy = button(
            "salin-kesiapan",
            "Salin laporannya",
            Look::Secondary,
            true,
            cx.listener(|shell, _, _, cx| {
                let report = text::check_report(shell.about.version, &shell.check_up.found);
                cx.write_to_clipboard(ClipboardItem::new_string(report));
                shell.notice = Some(Notice::new(Tone::Good, "Laporannya tersalin."));
                cx.notify();
            }),
        );
        let has_found = !found.is_empty();
        section("kesiapan-judul", "Kesiapan")
            .child(muted("kesiapan-bantuan", ABOUT))
            .children(found.iter().map(|checked| check_row(*checked)))
            .when(has_found, |section| section.child(muted("kesiapan-laporan", REPORT)))
            .child(div().flex().flex_wrap().gap_3().child(check).when(has_found, |row| row.child(copy)))
    }
}

fn check_row(checked: Checked) -> impl IntoElement {
    let (name, sentence) = text::checked(checked);
    let tone = match checked.fitness() {
        Fitness::Ready => Tone::Good,
        Fitness::NeedsWork => Tone::Attention,
        Fitness::Unused => Tone::Info,
    };
    let state = text::fitness(checked.fitness());
    div()
        .id(name)
        .role(Role::ListItem)
        .aria_label(format!("{name}: {state}"))
        .flex()
        .flex_wrap()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w(px(220.))
                .flex()
                .flex_col()
                .gap_1()
                .child(line("nama", name))
                .child(muted("sebab", sentence)),
        )
        .child(chip("keadaan", &Notice::new(tone, state)))
}
