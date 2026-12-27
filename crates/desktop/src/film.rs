//! Rekaman sesi Kendali AI di halaman sesinya: keterangannya, pemutarnya, dan tombol hapusnya. Gambarnya dibuka satu per
//! satu dan tidak pernah ditulis sebagai berkas biasa. Aturannya di `docs/06-security.md` bagian "Rekam layar".

use std::{sync::Arc, time::Duration};

use cosmus_app_core::{AppService, ControlRun, Recording, rules::Ability};
use gpui::{
    Context, Div, Entity, Image, ImageFormat, ObjectFit, RenderImage, SvgRenderer, Task, Window, div, img,
    prelude::*, px,
};

use crate::{
    flows::FlowDesk,
    preferences::switch,
    shell::Shell,
    text, theme,
    widgets::{Look, button, line, muted},
};

/// Lama satu gambar tampil saat diputar.
const PACE: Duration = Duration::from_millis(700);
const HEIGHT: f32 = 420.;

struct Picture {
    number: usize,
    at_ms: i64,
    image: Arc<RenderImage>,
}

/// Pemutar satu rekaman. Hanya satu gambar yang terbuka, dan gambar itu dilepas saat berganti atau saat pemutarnya
/// ditutup.
pub(crate) struct Player {
    app: Arc<AppService>,
    run_id: String,
    frames: usize,
    /// Yang diminta. Yang tampil bisa masih yang sebelumnya.
    wanted: usize,
    shown: Option<Picture>,
    is_playing: bool,
    is_lost: bool,
    _turning: Task<()>,
}

/// Hanya dipanggil dari thread yang boleh memblokir.
fn open(app: &AppService, run_id: &str, number: usize, renderer: SvgRenderer) -> Option<Picture> {
    let frame = app.film_frame(run_id, number).ok()?;
    let image = Image::from_bytes(ImageFormat::Jpeg, frame.picture.to_vec()).to_image_data(renderer).ok()?;
    Some(Picture { number, at_ms: frame.at_ms, image })
}

impl Player {
    fn new(app: Arc<AppService>, run_id: String, frames: usize, cx: &mut Context<Self>) -> Self {
        cx.on_release(|player, cx| {
            if let Some(old) = player.shown.take() {
                cx.drop_image(old.image, None);
            }
        })
        .detach();
        let mut player = Self {
            app,
            run_id,
            frames,
            wanted: 1,
            shown: None,
            is_playing: false,
            is_lost: false,
            _turning: Task::ready(()),
        };
        player.turn(cx);
        player
    }

    fn step(&mut self, number: usize, cx: &mut Context<Self>) {
        (self.wanted, self.is_playing) = (number.clamp(1, self.frames), false);
        self.turn(cx);
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        self.is_playing = !self.is_playing;
        if self.is_playing && self.wanted >= self.frames {
            self.wanted = 1;
        }
        self.turn(cx);
    }

    /// Membuka gambar yang diminta, lalu yang berikutnya selama masih diputar.
    fn turn(&mut self, cx: &mut Context<Self>) {
        self._turning = cx.spawn(async move |this, cx| {
            loop {
                let opening = this.update(cx, |player, cx| {
                    let (app, run_id, number) = (player.app.clone(), player.run_id.clone(), player.wanted);
                    let renderer = cx.svg_renderer();
                    cx.background_executor().spawn(async move { open(&app, &run_id, number, renderer) })
                });
                let Ok(opening) = opening else { return };
                let opened = opening.await;
                if !this.update(cx, |player, cx| player.show(opened, cx)).unwrap_or(false) {
                    return;
                }
                cx.background_executor().timer(PACE).await;
                if this.update(cx, |player, _| player.wanted += 1).is_err() {
                    return;
                }
            }
        });
        cx.notify();
    }

    /// Mengembalikan apakah masih ada yang diputar sesudahnya.
    fn show(&mut self, opened: Option<Picture>, cx: &mut Context<Self>) -> bool {
        self.is_lost = opened.is_none();
        if let Some(old) = std::mem::replace(&mut self.shown, opened) {
            cx.drop_image(old.image, None);
        }
        self.is_playing &= !self.is_lost && self.wanted < self.frames;
        cx.notify();
        self.is_playing
    }
}

impl Render for Player {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = theme::now();
        let place = self.shown.as_ref().map_or_else(
            || "Membuka gambarnya…".to_owned(),
            |shown| format!("Gambar {} dari {} · {}", shown.number, self.frames, text::when(shown.at_ms)),
        );
        let picture = self.shown.as_ref().map(|shown| {
            img(shown.image.clone())
                .id("gambar-rekaman")
                .aria_label(place.clone())
                .size_full()
                .object_fit(ObjectFit::Contain)
        });
        let wanted = self.wanted;
        let play = if self.is_playing { "Jeda" } else { "Putar" };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .when(self.is_lost, |column| {
                column.child(line(
                    "rekaman-hilang",
                    "Gambar ini tidak bisa dibuka. Rekamannya mungkin sudah dihapus.",
                ))
            })
            .when(!self.is_lost, |column| {
                column
                    .child(
                        div()
                            .w_full()
                            .h(px(HEIGHT))
                            .overflow_hidden()
                            .rounded(px(theme::RADIUS_BUTTON))
                            .border_1()
                            .border_color(palette.border)
                            .bg(palette.muted)
                            .children(picture),
                    )
                    .child(muted("letak-rekaman", place))
            })
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(button(
                        "gambar-sebelumnya",
                        "Sebelumnya",
                        Look::Secondary,
                        wanted > 1,
                        cx.listener(move |player, _, _, cx| player.step(wanted - 1, cx)),
                    ))
                    .child(button(
                        "putar-rekaman",
                        play,
                        Look::Secondary,
                        self.frames > 1,
                        cx.listener(|player, _, _, cx| player.toggle(cx)),
                    ))
                    .child(button(
                        "gambar-berikutnya",
                        "Berikutnya",
                        Look::Secondary,
                        wanted < self.frames,
                        cx.listener(move |player, _, _, cx| player.step(wanted + 1, cx)),
                    )),
            )
    }
}

/// Yang ditulis di persetujuan sebuah sesi.
pub(crate) fn about(recording: Recording, app: &str) -> String {
    match recording {
        Recording::On => format!(
            "Jendela {app} disimpan sebagai gambar setiap dua detik selama ada yang berubah, terenkripsi di perangkat \
             ini dan paling lama tujuh hari. Gambarnya tidak dikirim ke mana pun."
        ),
        Recording::Off => "Tidak direkam".into(),
        Recording::AppNotSeen => {
            "Tidak direkam, karena aplikasi ini belum diizinkan untuk dibaca dari layarnya.".into()
        }
        Recording::PermissionMissing => {
            "Tidak direkam, karena COSMUS belum punya izin Perekaman Layar dari sistem.".into()
        }
    }
}

impl Shell {
    pub(crate) fn film_switch(&self, is_on: bool, cx: &mut Context<Self>) -> Div {
        switch(
            "rekam-sesi",
            "Rekam sesi Kendali AI",
            "Menyimpan gambar jendela aplikasinya selama sesi berjalan, terenkripsi di perangkat ini dan paling lama tujuh \
             hari. Berlaku untuk semua sesi yang baru. Selama kolom kata sandi terlihat, tidak ada yang disimpan.",
            is_on,
            self.busy.is_none() && self.may(Ability::Automate),
            cx.listener(move |shell, _, window, cx| {
                let work = move |app: &AppService| app.set_records(!is_on);
                shell.act("Menyimpan…", work, |_, (), _, _| {}, window, cx);
            }),
        )
    }

    fn toggle_film(&mut self, run_id: String, frames: usize, cx: &mut Context<Self>) {
        let shown = self.desk.as_ref().and_then(|desk| desk.flows.control.film.as_ref());
        let is_open = shown.is_some_and(|film| film.read(cx).run_id == run_id);
        let app = self.feed.app.clone();
        let film = (!is_open).then(|| cx.new(|cx| Player::new(app, run_id, frames, cx)));
        self.change_flows(|flows| flows.control.film = film, cx);
    }

    fn remove_film(&mut self, run_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_sure(&run_id, cx) {
            return;
        }
        let then = |shell: &mut Self, (), _: &mut Window, cx: &mut Context<Self>| {
            shell.change_flows(|flows| flows.control.film = None, cx);
        };
        self.act("Menghapus rekamannya…", move |app| app.remove_film(&run_id), then, window, cx);
    }

    /// Kosong bila sesinya tidak disetujui untuk direkam.
    pub(crate) fn film_part(
        &self,
        flows: &FlowDesk,
        run: &ControlRun,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        run.mandate.as_ref().filter(|mandate| mandate.is_recorded)?;
        let part = div().flex().flex_col().gap_3().child(line("rekaman-label", "Rekaman layar"));
        let Some(film) = run.film else {
            let words = if run.is_running {
                "Sesi ini direkam. Belum ada gambar yang tersimpan."
            } else {
                "Rekamannya tidak ada: sudah dihapus, atau tidak ada gambar yang boleh disimpan."
            };
            return Some(part.child(muted("rekaman-kosong", words)));
        };
        let player: Option<&Entity<Player>> =
            flows.control.film.as_ref().filter(|film| film.read(cx).run_id == run.run_id);
        let is_ready = self.busy.is_none();
        let (id, frames) = (run.run_id.clone(), film.frames);
        let watch = button(
            "lihat-rekaman",
            if player.is_some() { "Tutup rekaman" } else { "Lihat rekaman" },
            Look::Secondary,
            is_ready,
            cx.listener(move |shell, _, _, cx| shell.toggle_film(id.clone(), frames, cx)),
        );
        let is_asking = self.desk.as_ref().is_some_and(|desk| desk.asking.as_ref() == Some(&run.run_id));
        let remove = self.may(Ability::Automate).then(|| {
            let id = run.run_id.clone();
            button(
                "hapus-rekaman",
                if is_asking { "Ya, hapus rekamannya" } else { "Hapus rekaman" },
                if is_asking { Look::Secondary } else { Look::Plain },
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.remove_film(id.clone(), window, cx)),
            )
        });
        let about = format!(
            "{frames} gambar, {} sampai {}. Terenkripsi di perangkat ini, dan dihapus sendiri sesudah tujuh hari.",
            text::when(film.from_ms),
            text::when(film.until_ms)
        );
        Some(
            part.child(muted("rekaman-isi", about))
                .children(player.cloned())
                .child(div().flex().flex_wrap().gap_3().child(watch).children(remove)),
        )
    }
}
