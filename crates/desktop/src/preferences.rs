//! Halaman Pengaturan: tema, gerak, kunci otomatis, dan lokasi data.

use cosmus_app_core::{DeviceSettings, OpenedWorkspace, Part, Theme};
use gpui::{AnyElement, Context, Div, Role, Toggled, div, prelude::*, px};

use crate::{
    feed::Snapshot,
    shell::{Page, Shell},
    text, theme,
    widgets::{self, Control, Look, button, group, heading, muted, notice, section, title},
};

/// Pilihan menit. Batasnya 1 sampai 60, dan tidak ada pilihan "tidak pernah".
pub(crate) const MINUTES: [u8; 6] = [1, 5, 10, 15, 30, 60];

/// Mulai lebar jendela ini daftar isinya muat di samping halamannya.
const WIDE: f32 = 1000.;

/// Satu kartu di Pengaturan. `id` juga menjadi tanda untuk daftar isinya.
struct SettingsPart {
    id: &'static str,
    label: &'static str,
    body: Div,
}

struct Group {
    id: &'static str,
    label: &'static str,
    parts: Vec<SettingsPart>,
}

impl Shell {
    pub(crate) fn settings_page(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> AnyElement {
        let groups = self.settings_groups(snapshot, cx);
        let is_wide = self.width >= WIDE;
        let index = self.settings_index(&groups, is_wide, cx);
        let (aside, above) = if is_wide { (Some(index), None) } else { (None, Some(index)) };
        let page = div()
            .w_full()
            .max_w(px(760.))
            .flex()
            .flex_col()
            .gap_4()
            .child(title("judul", "Pengaturan"))
            .children(above)
            .children(groups.into_iter().map(|group| {
                let parts = group.parts.into_iter().map(|part| {
                    // Tandanya ikut bagiannya, jadi daftar isinya tetap tepat walaupun isi di atasnya berubah.
                    div().w_full().relative().child(self.scroll.mark(part.id)).child(part.body)
                });
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        heading(group.id, group.label)
                            .text_size(px(15.))
                            .text_color(theme::now().muted_foreground)
                            .pt_2(),
                    )
                    .children(parts.collect::<Vec<_>>())
            }));
        let body = self.scroll.body().child(page);
        div().flex_1().min_h_0().w_full().flex().children(aside).child(body.min_w_0()).into_any_element()
    }

    /// Semua bagian yang ada sekarang, dalam empat kelompok. Yang tidak ditawarkan tidak ikut di daftar isinya.
    fn settings_groups(&self, snapshot: &Snapshot, cx: &mut Context<Self>) -> Vec<Group> {
        let opened = snapshot.opened.as_ref();
        let settings = &snapshot.settings;
        let part = |id, label, body: Div| Some(SettingsPart { id, label, body });
        let general = vec![
            self.trial_settings(cx).and_then(|body| part("atur-uji-coba", "Uji coba", body)),
            part("atur-tampilan", "Tampilan", self.appearance(snapshot, cx)),
            part("atur-kunci", "Kunci otomatis", self.lock_settings(settings, cx)),
            part("atur-pemberitahuan", "Pemberitahuan", self.notice_settings(settings, cx)),
            self.pace_section(settings, cx).and_then(|body| part("atur-jeda", "Kendali aplikasi", body)),
            self.voice_section(snapshot, cx).and_then(|body| part("atur-suara", "Suara", body)),
            opened
                .and_then(|opened| self.phrases_section(&opened.board, cx))
                .and_then(|body| part("atur-frasa", "Frasa singkat", body)),
            part("atur-menyala", "Saat jendela ditutup", self.staying_section(settings, cx)),
        ];
        let connected = vec![
            opened.and_then(|_| part("atur-model", "Model AI", self.models_pointer(cx))),
            opened
                .filter(|_| self.offers(Part::Connectors))
                .and_then(|opened| self.services_section(&opened.board, cx))
                .and_then(|body| part("atur-connectors", "Connectors", body)),
            snapshot
                .guests
                .as_ref()
                .and_then(|guests| self.guests_section(guests, cx))
                .and_then(|body| part("atur-agen-coding", "Agen coding", body)),
            opened
                .filter(|_| self.offers(Part::Telegram))
                .and_then(|opened| self.telegram_section(opened, cx))
                .and_then(|body| part("atur-telegram", "Telegram", body)),
        ];
        let kept = vec![
            opened.and_then(|opened| part("atur-cadangan", "Cadangan", self.backup_section(opened, cx))),
            opened.and_then(|opened| {
                part("atur-salinan", "Salinan di perangkat ini", self.copies_section(opened, cx))
            }),
            opened.and_then(|opened| {
                let warning = Self::audit_warning(&opened.board);
                let audit = Self::audit_section(&opened.board);
                part(
                    "atur-riwayat",
                    "Riwayat keamanan",
                    div().flex().flex_col().gap_4().children(warning).child(audit),
                )
            }),
            // Di uji coba, data kerjanya dihapus dari bagian Uji coba di atas.
            opened
                .filter(|_| !cfg!(feature = "pilot"))
                .and_then(|opened| self.leaving_section(opened, cx))
                .and_then(|body| part("atur-hapus", "Hapus ruang kerja", body)),
            part("atur-data", "Data", self.storage()),
        ];
        let help = vec![
            part("atur-pembaruan", "Pembaruan", self.update_section(cx)),
            opened.and_then(|_| part("atur-kesiapan", "Kesiapan", self.check_up_section(cx))),
            part("atur-catatan", "Catatan kerja", self.health_section(&snapshot.health, cx)),
            // Turnya berjalan di atas halaman ruang kerja, jadi baru ada sesudah ruang kerjanya terbuka dan siap.
            opened
                .filter(|_| self.guide.is_none())
                .and_then(|_| part("atur-tur", "Tur menu", self.tour_section(cx))),
            part("atur-perkenalan", "Perkenalan sistem", self.introduction(cx)),
        ];
        let groups = [
            ("kelompok-umum", "Umum", general),
            ("kelompok-sambungan", "Sambungan", connected),
            ("kelompok-data", "Data dan keamanan", kept),
            ("kelompok-bantuan", "Bantuan", help),
        ];
        let filled = |(id, label, parts): (&'static str, &'static str, Vec<Option<SettingsPart>>)| {
            let parts: Vec<_> = parts.into_iter().flatten().collect();
            (!parts.is_empty()).then_some(Group { id, label, parts })
        };
        groups.into_iter().filter_map(filled).collect()
    }

    /// Di jendela lebar semua bagiannya di samping halaman. Di jendela sempit hanya kelompoknya, di bawah judul.
    fn settings_index(&self, groups: &[Group], is_wide: bool, cx: &mut Context<Self>) -> AnyElement {
        let link = |id: String, label: &'static str, to: &'static str, look, cx: &mut Context<Self>| {
            button(
                id,
                label,
                look,
                true,
                cx.listener(move |shell, _, _, cx| {
                    shell.scroll.go_to(to);
                    cx.notify();
                }),
            )
            .role(Role::Link)
            .aria_label(format!("Ke bagian {label}"))
        };
        if !is_wide {
            let links = groups.iter().filter_map(|group| {
                let first = group.parts.first()?.id;
                Some(link(format!("ke-{}", group.id), group.label, first, Look::Secondary, cx))
            });
            let links: Vec<_> = links.collect();
            return div()
                .id("daftar-isi")
                .role(Role::Navigation)
                .aria_label("Bagian Pengaturan")
                .flex()
                .flex_wrap()
                .gap_2()
                .children(links)
                .into_any_element();
        }
        let groups = groups.iter().map(|group| {
            let links = group.parts.iter().map(|part| {
                link(format!("ke-{}", part.id), part.label, part.id, Look::Plain, cx)
                    .w_full()
                    .h(px(30.))
                    .px_3()
                    .justify_start()
                    .text_size(px(13.))
            });
            let links: Vec<_> = links.collect();
            div()
                .flex()
                .flex_col()
                .child(muted(group.id, group.label).px_3().pb_1().text_size(px(12.)))
                .children(links)
        });
        let groups: Vec<_> = groups.collect();
        div()
            .id("daftar-isi")
            .role(Role::Navigation)
            .aria_label("Bagian Pengaturan")
            .w(px(204.))
            .h_full()
            .flex_none()
            .overflow_y_scroll()
            .pt(px(22.))
            .pb_4()
            .pl_4()
            .flex()
            .flex_col()
            .gap_4()
            .children(groups)
            .into_any_element()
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
