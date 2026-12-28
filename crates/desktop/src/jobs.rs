//! Pintu masuk halaman Otomasi: empat pekerjaan yang bisa dipilih, dan bagian-bagian halaman satu aplikasi. Dari sini
//! belum ada yang dijalankan. Tiap pekerjaan tetap punya persetujuannya sendiri.

use cosmus_app_core::{AppGrant, Board, Part, rules::Ability, spelled};
use gpui::{Context, Div, FontWeight, Role, SharedString, div, prelude::*, px};

use crate::{
    control::can_steer,
    flows::{FlowDesk, Shown},
    shell::{FarStop, Shell},
    text::Tone,
    theme,
    vigils::is_watchable,
    widgets::{self, Control, Icon, Look, button, disc, heading, muted, panel},
};

/// Aplikasi yang tombolnya tampil langsung di kartunya. Sisanya ada di daftar kiri.
const DIRECT_APPS: usize = 3;

/// Bagian halaman satu aplikasi. Hanya satu yang tampil.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum AppPart {
    #[default]
    Steer,
    Watch,
    Plan,
    Permit,
}

impl AppPart {
    const ALL: [Self; 4] = [Self::Steer, Self::Watch, Self::Plan, Self::Permit];

    const fn id(self) -> &'static str {
        match self {
            Self::Steer => "bagian-kendali",
            Self::Watch => "bagian-pantau",
            Self::Plan => "bagian-rencana",
            Self::Permit => "bagian-izin",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Steer => "Kendali AI",
            Self::Watch => "Pantau layar",
            Self::Plan => "Rencana",
            Self::Permit => "Izin",
        }
    }
}

/// Bagian yang bisa dibuka untuk aplikasi ini. Yang belum diizinkan hanya punya Izin.
pub(crate) fn parts_of(target: &AppGrant, may_change: bool, may_plan: bool) -> Vec<AppPart> {
    let is_open = |part: &AppPart| match part {
        AppPart::Steer => may_change && can_steer(target),
        AppPart::Watch => may_change && is_watchable(target),
        AppPart::Plan => may_plan,
        AppPart::Permit => true,
    };
    AppPart::ALL.into_iter().filter(is_open).collect()
}

struct Job {
    icon: Icon,
    title: (&'static str, &'static str),
    about: (&'static str, &'static str),
    /// Yang masih kurang sebelum bisa dimulai.
    lack: Option<(&'static str, &'static str)>,
    buttons: Vec<Control>,
}

fn job_card(job: Job) -> Div {
    panel()
        .flex_1()
        .min_w(px(280.))
        .flex()
        .flex_col()
        .gap_3()
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .child(disc(job.icon, Tone::Good))
                .child(heading(job.title.0, job.title.1).flex_1().min_w_0()),
        )
        .child(muted(job.about.0, job.about.1))
        // Tombol di kartu yang bersebelahan sejajar walaupun penjelasannya berbeda panjang.
        .child(div().flex_1())
        .children(job.lack.map(|(id, text)| muted(id, text).text_size(px(13.))))
        .child(div().flex().flex_wrap().gap_2().children(job.buttons))
}

impl Shell {
    /// Yang tampil sebelum ada yang dipilih di halaman Otomasi.
    pub(crate) fn job_choices(&self, board: &Board, cx: &mut Context<Self>) -> Div {
        let may_start = self.may(Ability::Automate);
        let is_ready = self.busy.is_none();
        let apps = |is_fit: fn(&AppGrant) -> bool, part: AppPart, id: &str, cx: &mut Context<Self>| {
            let fit = board.targets.iter().filter(|target| is_fit(target)).take(DIRECT_APPS);
            let buttons = fit.enumerate().map(|(index, target)| {
                let target_id = target.id.clone();
                button(
                    format!("{id}-{index}"),
                    spelled(&target.name).into_owned(),
                    Look::Secondary,
                    is_ready,
                    cx.listener(move |shell, _, _, cx| shell.show_app_part(target_id.clone(), part, cx)),
                )
                .aria_label(format!("{} di {}", part.label(), spelled(&target.name)))
            });
            let mut buttons: Vec<_> = buttons.collect();
            let has_app = !buttons.is_empty();
            if !has_app {
                buttons.push(button(
                    format!("{id}-tambah"),
                    "Pilih aplikasi",
                    Look::Primary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.find_apps(window, cx)),
                ));
            }
            (buttons, has_app)
        };
        let (steer, has_steer) = apps(can_steer, AppPart::Steer, "kerja-di", cx);
        let (watch, has_watch) = apps(is_watchable, AppPart::Watch, "pantau-di", cx);
        let has_service = board.connectors.iter().any(|connector| connector.is_ready());
        let service = if has_service {
            button(
                "kerja-layanan",
                "Tulis tujuannya",
                Look::Secondary,
                is_ready,
                cx.listener(|shell, _, _, cx| _ = shell.show_in_workflows(Shown::NewMission, cx)),
            )
        } else {
            button(
                "hubungkan-layanan",
                "Hubungkan layanan",
                Look::Secondary,
                is_ready,
                cx.listener(|shell, _, window, cx| shell.go_to_services(window, cx)),
            )
        };
        let steps = button(
            "susun-langkah",
            "Workflow baru",
            Look::Secondary,
            is_ready && !board.projects.is_empty(),
            cx.listener(|shell, _, window, cx| shell.start_naming(window, cx)),
        );
        let control = Job {
            icon: Icon::Asked,
            title: ("kerja-kendali", "Suruh AI bekerja di aplikasi"),
            about: (
                "kerja-kendali-tentang",
                "Tulis satu tujuan dan setujui satu kali. AI membaca, mengisi, dan menekan di aplikasi itu, lalu \
                 melaporkan hasilnya.",
            ),
            lack: (!has_steer).then_some(("kerja-kendali-kurang", "Butuh satu aplikasi yang Anda izinkan.")),
            buttons: steer,
        };
        let vigil = Job {
            icon: Icon::App,
            title: ("kerja-pantau", "Kabari saya saat sesuatu muncul"),
            about: (
                "kerja-pantau-tentang",
                "Pilih jendela dan tulisan yang ditunggu. COSMUS melihatnya setiap 15 detik tanpa menyentuh mouse, \
                 dan Anda bebas bekerja.",
            ),
            lack: (!has_watch).then_some(("kerja-pantau-kurang", "Butuh satu aplikasi yang Anda izinkan.")),
            buttons: watch,
        };
        let mission = Job {
            icon: Icon::Models,
            title: ("kerja-connector", "Kerjakan dengan layanan lain"),
            about: (
                "kerja-connector-tentang",
                "Catatan, papan tugas, atau layanan lain yang Anda hubungkan. AI memakai alatnya, dan yang mengubah \
                 sesuatu ditanyakan dulu.",
            ),
            lack: (!has_service)
                .then_some(("kerja-connector-kurang", "Belum ada layanan yang siap dipakai.")),
            buttons: vec![service],
        };
        let repeat = Job {
            icon: Icon::History,
            title: ("kerja-ulang", "Ulangi langkah yang sama"),
            about: (
                "kerja-ulang-tentang",
                "Susun langkahnya satu kali, lalu ajukan kapan saja atau jadwalkan. Setiap langkah yang mengubah \
                 sesuatu tetap Anda setujui.",
            ),
            lack: board.projects.is_empty().then_some(("kerja-ulang-kurang", "Buat proyek di Tugas dulu.")),
            buttons: vec![steps],
        };
        let row = || div().w_full().flex().flex_wrap().gap_4();
        let has_services = self.offers(Part::Connectors);
        let choices = if may_start {
            div()
                .w_full()
                .flex()
                .flex_col()
                .gap_4()
                .child(row().child(job_card(control)).child(job_card(vigil)))
                .child(row().when(has_services, |row| row.child(job_card(mission))).child(job_card(repeat)))
        } else {
            panel().child(muted(
                "kerja-tanpa-izin",
                "Anda bisa melihat pekerjaannya di daftar, tetapi tidak memulainya.",
            ))
        };
        choices.child(
            panel()
                .flex()
                .flex_col()
                .gap_2()
                .child(muted(
                    "panduan-batas",
                    "Belum ada yang berjalan sebelum Anda membaca dan menyetujuinya, dan tidak ada tombol untuk \
                     menyetujui semuanya sekaligus.",
                ))
                .child(muted("panduan-berhenti", stop_words(self.far_stop))),
        )
    }

    /// Nama aplikasinya, dan pilihan bagiannya bila ada lebih dari satu.
    pub(crate) fn app_head(
        &self,
        flows: &FlowDesk,
        target: &AppGrant,
        parts: &[AppPart],
        state: Div,
        cx: &mut Context<Self>,
    ) -> Div {
        let shown = flows.part_among(parts);
        let palette = theme::now();
        let tabs: Vec<_> = parts
            .iter()
            .map(|part| {
                let (part, is_shown) = (*part, *part == shown);
                button(
                    part.id(),
                    part.label(),
                    Look::Plain,
                    true,
                    cx.listener(move |shell, _, _, cx| {
                        shell.notice = None;
                        shell.change_flows(|flows| flows.part = part, cx);
                    }),
                )
                .role(Role::Tab)
                .aria_selected(is_shown)
                .h(px(38.))
                .px(px(14.))
                .when(is_shown, |tab| {
                    tab.bg(palette.primary)
                        .text_color(palette.primary_foreground)
                        .font_weight(FontWeight::SEMIBOLD)
                })
            })
            .collect();
        let name: SharedString = spelled(&target.name).into_owned().into();
        div()
            .w_full()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(heading("aplikasi-nama", name).text_size(px(20.)))
                    .child(state),
            )
            .when(tabs.len() > 1, |head| {
                head.child(
                    widgets::bar()
                        .id("bagian-aplikasi")
                        .role(Role::TabList)
                        .aria_label("Yang bisa dilakukan di aplikasi ini")
                        .rounded(px(theme::RADIUS_INSET))
                        .p(px(3.))
                        .flex()
                        .flex_wrap()
                        .gap(px(2.))
                        .children(tabs),
                )
            })
    }
}

/// Cara menghentikan otomasi saat COSMUS tidak di depan.
fn stop_words(far_stop: FarStop) -> &'static str {
    match far_stop {
        FarStop::MenuAndShortcut => {
            "Dari aplikasi mana pun, hentikan otomasi dengan ⌃⌥⌘. (Control, Option, Command, titik) atau lewat COSMUS \
             di bar menu."
        }
        FarStop::MenuOnly => {
            "Dari aplikasi mana pun, hentikan otomasi lewat COSMUS di bar menu. Pintasan ⌃⌥⌘. sedang dipakai aplikasi \
             lain."
        }
        FarStop::Missing => "Di perangkat ini otomasi hanya bisa dihentikan dari jendela COSMUS.",
    }
}
