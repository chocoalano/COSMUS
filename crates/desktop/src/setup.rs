//! Persiapan di halaman Kantor: semua yang harus ada sebelum agen bisa bekerja, dan satu tombol untuk masing-masing.
//! Kartunya hilang sendiri sesudah lengkap.

use cosmus_app_core::{Board, OpenedWorkspace, Part, rules::Ability};
use gpui::{Context, Div, Role, Stateful, Window, div, prelude::*, px};

use crate::{
    feed::Automation,
    screens::TIGHT,
    shell::{Page, Shell},
    theme,
    widgets::{self, Look, button, muted, panel},
};

/// Berurutan. Izin berjalan paling akhir, karena dicabut lagi setiap kali COSMUS terkunci.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Model,
    Apps,
    Controls,
    Screen,
    Telegram,
    Run,
}

impl Step {
    const ALL: [Self; 6] = [Self::Model, Self::Apps, Self::Controls, Self::Screen, Self::Telegram, Self::Run];

    const fn id(self) -> &'static str {
        match self {
            Self::Model => "siap-model",
            Self::Apps => "siap-aplikasi",
            Self::Controls => "siap-aksesibilitas",
            Self::Screen => "siap-layar",
            Self::Telegram => "siap-telegram",
            Self::Run => "siap-berjalan",
        }
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Model => "Model AI",
            Self::Apps => "Aplikasi yang boleh dibaca",
            Self::Controls => "Izin Aksesibilitas",
            Self::Screen => "Izin Perekaman Layar",
            Self::Telegram => "Laporan dan perintah lewat Telegram",
            Self::Run => "Izin membaca aplikasi sekarang",
        }
    }

    const fn why(self) -> &'static str {
        match self {
            Self::Model => "Tanpa model, agen tidak bisa menulis apa pun.",
            Self::Apps => "Pilih aplikasi seperti WhatsApp, supaya agen menulis laporan dari isinya.",
            Self::Controls => "Diminta macOS sebelum COSMUS boleh membuka percakapan dan menggulir.",
            Self::Screen => "Diminta macOS sebelum COSMUS boleh membaca tulisan di jendela aplikasi lain.",
            Self::Telegram => "Semua kabar tim, hasil, dan persetujuan muncul di chat Anda.",
            Self::Run => "Otomasi selalu berhenti saat COSMUS baru dibuka atau terkunci.",
        }
    }

    const fn action(self) -> &'static str {
        match self {
            Self::Model => "Pasang model",
            Self::Apps => "Pilih aplikasi",
            Self::Controls | Self::Screen => "Minta izin",
            Self::Telegram => "Atur Telegram",
            Self::Run => "Izinkan berjalan",
        }
    }

    const fn needs(self) -> Ability {
        match self {
            Self::Model => Ability::Connect,
            Self::Telegram => Ability::Connect,
            Self::Apps | Self::Controls | Self::Screen => Ability::Automate,
            Self::Run => Ability::ReleaseStop,
        }
    }

    const fn part(self) -> Option<Part> {
        match self {
            Self::Model => None,
            Self::Telegram => Some(Part::Telegram),
            Self::Apps | Self::Controls | Self::Screen | Self::Run => Some(Part::Apps),
        }
    }

    fn is_done(self, board: &Board, automation: &Automation) -> bool {
        match self {
            Self::Model => {
                let has_cloud = board.models.iter().any(|model| model.cloud.is_some());
                !board.local.is_empty() || board.is_cloud_allowed && has_cloud
            }
            Self::Apps => board.targets.iter().any(|target| target.is_enabled),
            Self::Controls => automation.readiness.controls && automation.readiness.input,
            Self::Screen => automation.readiness.screen,
            Self::Telegram => {
                let chat = board.telegram.bot.as_ref().and_then(|bot| bot.chat.as_ref());
                chat.is_some_and(|chat| chat.manages_team)
            }
            Self::Run => !automation.is_stopped,
        }
    }
}

impl Shell {
    pub(crate) fn setup_card(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Option<Div> {
        if self.hides_setup {
            return None;
        }
        let automation = &self.snapshot()?.automation;
        let steps: Vec<Step> = Step::ALL
            .into_iter()
            .filter(|step| step.part().is_none_or(|part| self.offers(part)) && self.may(step.needs()))
            .collect();
        let (done, open): (Vec<_>, Vec<_>) =
            steps.iter().copied().partition(|step| step.is_done(&opened.board, automation));
        // Mengizinkan otomasi berjalan adalah urusan harian. Tombolnya sudah ada di bagian atas jendela.
        if open.iter().all(|step| *step == Step::Run) {
            return None;
        }
        // Di jendela kecil satu langkah saja, supaya isi Kantor tetap terlihat.
        if self.width < TIGHT {
            let name =
                format!("Siapkan tim Anda, {} dari {}: {}", done.len() + 1, steps.len(), open[0].name());
            let row = self.setup_row(open[0], name, true, cx).py_1().child(self.later_button(cx));
            return Some(panel().px_4().child(row));
        }
        let rows = open.iter().enumerate();
        let rows = rows.map(|(index, step)| {
            let row = self.setup_row(*step, step.name().to_owned(), index == 0, cx);
            row.border_t_1().border_color(theme::now().border)
        });
        let rows: Vec<_> = rows.collect();
        let ready: Vec<_> = done.iter().map(|step| step.name()).collect();
        let head = div()
            .flex()
            .items_center()
            .gap_3()
            .child(widgets::heading("persiapan-judul", "Siapkan tim Anda").flex_1())
            .child(muted("persiapan-jumlah", format!("{} dari {} siap", done.len(), steps.len())))
            .child(self.later_button(cx));
        let list = div().id("persiapan").role(Role::List).aria_label("Yang belum siap").flex().flex_col();
        Some(
            panel()
                .px_6()
                .py_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(head)
                .child(list.children(rows))
                .when(!ready.is_empty(), |card| {
                    card.child(muted("persiapan-selesai", format!("Sudah siap: {}.", ready.join(", "))))
                }),
        )
    }

    fn later_button(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        button(
            "persiapan-nanti",
            "Nanti saja",
            Look::Plain,
            true,
            cx.listener(|shell, _, _, cx| {
                shell.hides_setup = true;
                cx.notify();
            }),
        )
    }

    fn setup_row(&self, step: Step, name: String, is_next: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let go = button(
            step.id(),
            step.action(),
            if is_next { Look::Primary } else { Look::Secondary },
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| shell.prepare(step, window, cx)),
        );
        div()
            .id(step.name())
            .role(Role::ListItem)
            .aria_label(step.name())
            .py_3()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w(px(280.))
                    .child(widgets::line("persiapan-nama", name))
                    .child(muted("persiapan-sebab", step.why())),
            )
            .child(go)
    }

    fn prepare(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        match step {
            Step::Model => self.turn_to(Page::Models, window, cx),
            Step::Apps => self.choose_apps(window, cx),
            Step::Controls => self.request_permission(window, cx),
            Step::Screen => self.request_screen_permission(window, cx),
            Step::Telegram => self.open_telegram(window, cx),
            Step::Run => self.release_automation(window, cx),
        }
    }
}
