//! Bagian Pembaruan di Pengaturan. Berkasnya dipilih orangnya, dan COSMUS tidak pernah mencari versi baru sendiri.

use gpui::{Context, Div, Window, div, prelude::*};

use crate::{
    shell::Shell,
    text::{self, Notice, Tone},
    widgets::{Look, button, fact, mono, muted, notice, section},
};

const INSTALLED: &str = "Pembaruan terpasang, dan COSMUS dibuka ulang. Bila tidak terbuka sendiri, buka lagi dari \
                         folder Aplikasi.";

impl Shell {
    pub(crate) fn update_section(&self, cx: &mut Context<Self>) -> Div {
        let section = section("pembaruan-judul", "Pembaruan");
        let Some(state) = self.feed.app.update_state() else {
            return section.child(muted(
                "pembaruan-tidak-ada",
                "COSMUS ini tidak bisa diperbarui dari dalam aplikasinya. Pasang versi baru dari paketnya. Ruang \
                 kerja di perangkat ini tetap ada.",
            ));
        };
        let is_ready = self.busy.is_none();
        let section = section.child(fact(
            "terpasang",
            "Terpasang",
            mono("terpasang-nilai", &text::version(&state.current)),
        ));
        let Some(offered) = &state.offered else {
            return section
                .child(muted(
                    "pembaruan-bantuan",
                    "Pilih berkas pembaruan dari penerbit COSMUS. Tanda tangannya diperiksa di perangkat ini sebelum \
                     ada yang diganti. COSMUS tidak pernah mencari versi baru sendiri.",
                ))
                .child(div().flex().child(button(
                    "pilih-pembaruan",
                    self.busy.unwrap_or("Pilih berkas pembaruan"),
                    Look::Secondary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.pick_update(window, cx)),
                )));
        };
        let help = format!(
            "COSMUS {} siap dipasang. COSMUS akan ditutup, lalu dibuka lagi. Bila susunan datanya berubah, setiap ruang \
             kerja disalin dulu saat pertama kali dibuka. macOS mungkin menanyakan lagi izin yang pernah diberikan.",
            text::version(offered)
        );
        section.child(notice("pembaruan-siap", &Notice::new(Tone::Attention, help))).child(
            div()
                .flex()
                .gap_3()
                .child(button(
                    "pasang-pembaruan",
                    self.busy.unwrap_or("Pasang dan buka ulang"),
                    Look::Primary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.install_update(window, cx)),
                ))
                .child(button(
                    "batal-pembaruan",
                    "Batal",
                    Look::Plain,
                    is_ready,
                    cx.listener(|shell, _, window, cx| {
                        shell.run(
                            "Membatalkan…",
                            |feed| feed.app.discard_update(),
                            |_, (), _, _| {},
                            window,
                            cx,
                        );
                    }),
                )),
        )
    }

    fn pick_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let check =
            |shell: &mut Self, path: std::path::PathBuf, window: &mut Window, cx: &mut Context<Self>| {
                shell.act(
                    "Memeriksa berkas…",
                    move |app| app.check_update(&path),
                    |shell, (), _, _| shell.scroll.follow_focus(),
                    window,
                    cx,
                );
            };
        self.pick_file("Periksa", check, window, cx);
    }

    fn install_update(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.act(
            "Memasang…",
            |app| app.install_update(),
            |shell, place, _, cx| {
                shell.notice = Some(Notice::new(Tone::Good, INSTALLED));
                cx.set_restart_path(place);
                cx.restart();
            },
            window,
            cx,
        );
    }
}
