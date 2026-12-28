//! Halaman Pengaturan: tema, gerak, kunci otomatis, dan lokasi data.

use cosmus_app_core::{DeviceSettings, OpenedWorkspace, Part, Theme};
use gpui::{AnyElement, Context, Div, Role, Toggled, div, prelude::*, px};

use crate::{
    feed::Snapshot,
    shell::{Page, Shell},
    text,
    widgets::{self, Control, Look, button, group, muted, notice, section, title},
};

/// Pilihan menit. Batasnya 1 sampai 60, dan tidak ada pilihan "tidak pernah".
pub(crate) const MINUTES: [u8; 6] = [1, 5, 10, 15, 30, 60];

impl Shell {
    pub(crate) fn settings_page(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> AnyElement {
        let page = div()
            .w_full()
            .max_w(px(760.))
            .flex()
            .flex_col()
            .gap_4()
            .child(title("judul", "Pengaturan"))
            .children(self.trial_settings(cx))
            .child(self.appearance(snapshot, cx))
            .child(self.lock_settings(&snapshot.settings, cx))
            .child(self.notice_settings(&snapshot.settings, cx))
            .children(self.pace_section(&snapshot.settings, cx))
            .children(self.voice_section(snapshot, cx))
            .children(snapshot.opened.as_ref().and_then(|opened| self.phrases_section(&opened.board, cx)))
            .child(self.staying_section(&snapshot.settings, cx))
            .children(snapshot.opened.as_ref().map(|_| self.models_pointer(cx)))
            .children(
                snapshot
                    .opened
                    .as_ref()
                    .filter(|_| self.offers(Part::Connectors))
                    .and_then(|opened| self.services_section(&opened.board, cx)),
            )
            .children(snapshot.guests.as_ref().and_then(|guests| self.guests_section(guests, cx)))
            .children(
                snapshot
                    .opened
                    .as_ref()
                    .filter(|_| self.offers(Part::Telegram))
                    .and_then(|opened| self.telegram_section(opened, cx)),
            )
            .children(snapshot.opened.as_ref().map(|opened| self.backup_section(opened, cx)))
            .children(snapshot.opened.as_ref().map(|opened| self.copies_section(opened, cx)))
            .children(snapshot.opened.as_ref().and_then(|opened| Self::audit_warning(&opened.board)))
            .children(snapshot.opened.as_ref().map(|opened| Self::audit_section(&opened.board)))
            // Di uji coba, data kerjanya dihapus dari bagian Uji coba di atas.
            .children(
                snapshot
                    .opened
                    .as_ref()
                    .filter(|_| !cfg!(feature = "pilot"))
                    .and_then(|opened| self.leaving_section(opened, cx)),
            )
            .child(self.storage())
            .child(self.update_section(cx))
            .children(snapshot.opened.as_ref().map(|_| self.check_up_section(cx)))
            .child(self.health_section(&snapshot.health, cx))
            // Turnya berjalan di atas halaman ruang kerja, jadi baru ada sesudah ruang kerjanya terbuka dan siap.
            .children(
                snapshot.opened.as_ref().filter(|_| self.guide.is_none()).map(|_| self.tour_section(cx)),
            )
            .child(self.introduction(cx));
        self.scroll.body().child(page).into_any_element()
    }

    #[cfg(feature = "pilot")]
    fn trial_settings(&self, cx: &mut Context<Self>) -> Option<Div> {
        Some(self.trial_section(cx))
    }

    #[cfg(not(feature = "pilot"))]
    fn trial_settings(&self, _: &mut Context<Self>) -> Option<Div> {
        None
    }

    fn appearance(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Div {
        let current = snapshot.settings;
        let themes = [
            ("tema-terang", "Terang", Theme::Light),
            ("tema-gelap", "Gelap", Theme::Dark),
            ("tema-sistem", "Ikuti sistem", Theme::System),
        ];
        let options = themes.map(|(id, label, theme)| {
            self.radio(
                id.into(),
                label.into(),
                current.theme == theme,
                DeviceSettings { theme, ..current },
                cx,
            )
        });
        section("tampilan-judul", "Tampilan")
            .child(group("tema", "Tema").children(options))
            .children(snapshot.opened.as_ref().map(|opened| self.motion(opened, snapshot.reduces_motion, cx)))
            .children(snapshot.opened.as_ref().map(|opened| self.xp(opened, cx)))
    }

    fn motion(&self, opened: &OpenedWorkspace, os_reduces: bool, cx: &mut Context<Self>) -> Div {
        let current = opened.office.preferences;
        let is_on = current.reduce_motion || os_reduces;
        let help = if os_reduces {
            "Perangkat ini meminta gerakan dikurangi, jadi agen berpindah tanpa berjalan."
        } else {
            "Agen berpindah ruang tanpa animasi berjalan. Berlaku untuk ruang kerja ini."
        };
        switch(
            "kurangi-gerakan",
            "Kurangi gerakan",
            help,
            is_on,
            self.busy.is_none() && !os_reduces,
            cx.listener(move |shell, _, window, cx| {
                shell.show_office_as(current.view, !current.reduce_motion, window, cx);
            }),
        )
    }

    fn xp(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Div {
        let is_on = opened.office.preferences.show_xp;
        switch(
            "tampilkan-xp",
            "Tampilkan tingkat agen",
            "Agen mendapat XP saat Anda menyetujui hasilnya. Menyembunyikannya tidak menghapus catatannya.",
            is_on,
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| {
                shell.act("Menyimpan pilihan…", move |app| app.show_xp(!is_on), |_, _, _, _| {}, window, cx);
            }),
        )
    }

    fn lock_settings(&self, current: &DeviceSettings, cx: &mut Context<Self>) -> Div {
        let options = MINUTES.map(|minutes| {
            let wanted = DeviceSettings { lock_after_minutes: minutes, ..*current };
            let is_chosen = current.lock_after_minutes == minutes;
            self.radio(format!("kunci-{minutes}"), format!("{minutes} menit"), is_chosen, wanted, cx)
        });
        section("kunci-judul", "Kunci otomatis")
            .child(muted(
                "kunci-bantuan",
                "COSMUS terkunci setelah tidak ada input selama waktu ini, saat layar perangkat dikunci, dan saat \
                 perangkat tidur. Kunci otomatis tidak bisa dimatikan.",
            ))
            .child(group("kunci-waktu", "Terkunci setelah").children(options))
    }

    fn pace_section(&self, current: &DeviceSettings, cx: &mut Context<Self>) -> Option<Div> {
        let wanted = DeviceSettings { is_calm: !current.is_calm, ..*current };
        self.offers(Part::Apps).then(|| {
            section("kendali-judul", "Kendali aplikasi").child(switch(
                "tenang",
                "Tenang sebelum bertindak",
                "Tempat yang akan ditekan atau diisi ditandai di layar selama dua detik sebelum dikerjakan, jadi Anda \
                 sempat menghentikannya. Berlaku untuk Kendali AI dan agen coding. Sesinya menjadi lebih lama.",
                current.is_calm,
                self.busy.is_none(),
                cx.listener(move |shell, _, window, cx| shell.change_settings(wanted, window, cx)),
            ))
        })
    }

    fn notice_settings(&self, current: &DeviceSettings, cx: &mut Context<Self>) -> Div {
        let wanted = DeviceSettings { notifies: !current.notifies, ..*current };
        let with_sound = DeviceSettings { notify_sound: !current.notify_sound, ..*current };
        let is_ready = self.busy.is_none();
        section("pemberitahuan-judul", "Pemberitahuan")
            .child(switch(
                "pemberitahuan",
                "Beri tahu di luar jendela COSMUS",
                if cfg!(target_os = "macos") {
                    "Pemberitahuan macOS dan angka di ikon Dock saat ada yang menunggu keputusan, selesai, atau gagal. \
                     Isinya hanya jumlah, jadi aman terlihat di layar terkunci."
                } else {
                    "Pemberitahuan sistem saat ada yang menunggu keputusan, selesai, atau gagal. Isinya hanya jumlah."
                },
                current.notifies,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.change_settings(wanted, window, cx)),
            ))
            .when(current.notifies, |section| {
                section
                    .child(switch(
                        "suara-pemberitahuan",
                        "Suara",
                        "Memutar suara peringatan dari pengaturan suara perangkat ini.",
                        current.notify_sound,
                        is_ready,
                        cx.listener(move |shell, _, window, cx| shell.change_settings(with_sound, window, cx)),
                    ))
                    .child(muted("pemberitahuan-izin", text::NOTICE_PERMISSION))
                    .child(div().flex().child(button(
                        "contoh-pemberitahuan",
                        "Kirim contoh",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, _, cx| shell.send_sample_notice(cx)),
                    )))
            })
    }

    fn storage(&self) -> Div {
        let place = section("data-judul", "Data").child(muted(
            "data-bantuan",
            "Semua data tersimpan terenkripsi di perangkat ini. Kuncinya berada di penyimpanan kunci milik OS.",
        ));
        place
            .children(
                self.feed
                    .app
                    .sync_service()
                    .map(|service| notice("sinkronisasi", &text::sync_warning(service))),
            )
            .when(!cfg!(feature = "pilot"), |place| {
                let server = widgets::mono("server-nilai", &self.about.server);
                place.child(widgets::fact("server", "Server SSO", server))
            })
            .child(widgets::fact("versi", "Versi", widgets::mono("versi-nilai", self.about.version)))
    }

    /// Model AI punya halamannya sendiri. Di sini hanya jalannya.
    fn models_pointer(&self, cx: &mut Context<Self>) -> Div {
        section("model-judul", "Model AI")
            .child(muted(
                "model-bantuan",
                if self.offers(Part::Cloud) {
                    "Model cloud, kunci API, batas biaya, dan model di komputer ini diatur di satu halaman."
                } else {
                    "Model di komputer ini diatur di halamannya sendiri."
                },
            ))
            .child(div().flex().child(button(
                "buka-model",
                "Buka Model AI",
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.turn_to(Page::Models, window, cx)),
            )))
    }

    /// Memutar tur menu lagi.
    fn tour_section(&self, cx: &mut Context<Self>) -> Div {
        section("tur-pengaturan", "Tur menu")
            .child(muted(
                "tur-bantuan",
                "Penjelasan singkat tentang kegunaan tiap menu, langsung di halamannya.",
            ))
            .child(div().flex().child(button(
                "putar-tur",
                "Putar tur",
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.play_tour(window, cx)),
            )))
    }

    fn introduction(&self, cx: &mut Context<Self>) -> Div {
        section("perkenalan-judul", "Perkenalan sistem")
            .child(muted(
                "perkenalan-bantuan",
                "Penjelasan singkat tentang kantor agen, persetujuan, dan penyimpanan data. Tidak mengubah apa pun, \
                 dan bisa dilewati kapan saja.",
            ))
            .child(div().flex().child(button(
                "putar-perkenalan",
                "Putar perkenalan",
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.play_intro(window, cx)),
            )))
    }

    pub(crate) fn radio(
        &self,
        id: String,
        label: String,
        is_chosen: bool,
        wanted: DeviceSettings,
        cx: &mut Context<Self>,
    ) -> Control {
        button(
            id,
            label,
            if is_chosen { Look::Chosen } else { Look::Secondary },
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| shell.change_settings(wanted, window, cx)),
        )
        .role(Role::RadioButton)
        .aria_toggled(Toggled::from(is_chosen))
    }
}

pub(crate) fn switch(
    id: &'static str,
    label: &'static str,
    help: &'static str,
    is_on: bool,
    is_enabled: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Div {
    let look = if is_on { Look::Chosen } else { Look::Secondary };
    let control = button(id, if is_on { "Aktif" } else { "Tidak aktif" }, look, is_enabled, on_click)
        .role(Role::Switch)
        .aria_label(label)
        .aria_toggled(Toggled::from(is_on));
    let about = div().id(label).flex_1().min_w_0();
    div()
        .flex()
        .items_center()
        .gap_4()
        .child(about.child(widgets::text("nama", label)).child(muted("bantuan", help)))
        .child(control)
}
