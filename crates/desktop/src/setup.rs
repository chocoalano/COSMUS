//! Persiapan di halaman Kantor: semua yang harus ada sebelum agen bisa bekerja, dan satu tombol untuk masing-masing.
//! Kartunya hilang sendiri sesudah lengkap. Perintah dari Telegram yang tertahan oleh sebuah izin tampil lebih dulu.

use cosmus_app_core::{Board, Needed, OpenedWorkspace, Part, Unmet, rules::Ability};
use gpui::{Context, Div, Role, Stateful, Window, div, prelude::*, px};

use crate::{
    feed::Automation,
    flows::{self, NewGrant},
    models::has_model,
    screens::TIGHT,
    shell::{Page, Shell},
    text, theme,
    widgets::{self, Look, button, muted, panel},
};

/// Berurutan. Izin berjalan paling akhir, karena dicabut lagi setiap kali COSMUS terkunci.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Model,
    Apps,
    Controls,
    Screen,
    Telegram,
    Run,
}

impl Step {
    /// Yang harus selesai sebelum menu lainnya terbuka. Sisanya boleh menyusul.
    pub const REQUIRED: [Self; 4] = [Self::Model, Self::Apps, Self::Controls, Self::Screen];

    const ALL: [Self; 6] = [Self::Model, Self::Apps, Self::Controls, Self::Screen, Self::Telegram, Self::Run];

    pub const fn id(self) -> &'static str {
        match self {
            Self::Model => "siap-model",
            Self::Apps => "siap-aplikasi",
            Self::Controls => "siap-aksesibilitas",
            Self::Screen => "siap-layar",
            Self::Telegram => "siap-telegram",
            Self::Run => "siap-berjalan",
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Model => "Model AI",
            Self::Apps => "Aplikasi yang boleh dibaca",
            Self::Controls => "Izin Aksesibilitas",
            Self::Screen => "Izin Perekaman Layar",
            Self::Telegram => "Laporan dan perintah lewat Telegram",
            Self::Run => "Izin membaca aplikasi sekarang",
        }
    }

    pub const fn why(self) -> &'static str {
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
            Self::Model => "Siapkan model",
            Self::Apps => "Pilih aplikasi",
            Self::Controls | Self::Screen => "Minta izin",
            Self::Telegram => "Atur Telegram",
            Self::Run => "Aktifkan otomasi",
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
            Self::Model => has_model(board),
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
    /// Langkah wajib yang berlaku di sini: ditawarkan profilnya, bisa dikerjakan platformnya, dan boleh dilakukan
    /// orangnya. Yang tidak mungkin diselesaikan tidak pernah mengunci siapa pun.
    pub(crate) fn required_steps(&self) -> Vec<Step> {
        let Some(snapshot) = self.snapshot() else { return Vec::new() };
        let has_runtime = snapshot.shelf.as_ref().is_none_or(|shelf| shelf.is_supported);
        let is_possible = |step: &Step| match step {
            Step::Model => has_runtime || self.offers(Part::Cloud),
            _ => snapshot.automation.readiness.is_supported,
        };
        let applies = |step: &Step| {
            step.part().is_none_or(|part| self.offers(part)) && self.may(step.needs()) && is_possible(step)
        };
        Step::REQUIRED.into_iter().filter(applies).collect()
    }

    pub(crate) fn has_done(&self, step: Step) -> bool {
        let Some(snapshot) = self.snapshot() else { return false };
        snapshot.opened.as_ref().is_some_and(|opened| step.is_done(&opened.board, &snapshot.automation))
    }

    /// Pekerjaan yang sudah diminta dari chat dan hanya kurang satu izin. Tidak bisa disembunyikan.
    fn unmet_card(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Option<Div> {
        let unmet = &opened.board.telegram.unmet;
        if unmet.is_empty() || !self.offers(Part::Apps) {
            return None;
        }
        let rows = unmet.iter().enumerate();
        let rows = rows.map(|(index, next)| self.unmet_row(index, next, opened, cx)).collect::<Vec<_>>();
        let list = div().id("izin-ditunggu").role(Role::List).aria_label("Izin yang ditunggu");
        Some(
            panel()
                .px_6()
                .py_4()
                .flex()
                .flex_col()
                .gap_2()
                .child(widgets::heading("izin-ditunggu-judul", "Menunggu izin Anda"))
                .child(list.flex().flex_col().children(rows)),
        )
    }

    fn unmet_row(
        &self,
        index: usize,
        unmet: &Unmet,
        opened: &OpenedWorkspace,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let waited = unmet.target_id.as_deref().and_then(|id| self.target(id));
        let offer = waited.and_then(|app| match unmet.needed {
            Needed::App => Some((app, NewGrant::to_read(app)?, flows::direct_terms(app))),
            Needed::Sending => Some((app, NewGrant::to_reply(app)?, flows::REPLY_TERMS.to_owned())),
            Needed::Controls | Needed::Screen => None,
        });
        let app = unmet.app.as_deref().unwrap_or("aplikasi yang Anda sebut");
        let agent = opened.office.agents.iter().find(|agent| Some(&agent.id) == unmet.agent_id.as_ref());
        let agent = agent.map_or("Agen Anda", |agent| agent.name.as_str());
        let (name, why, label) = match unmet.needed {
            Needed::App => (
                format!("{agent} perlu membaca {app}"),
                "Perintah Anda dari Telegram sudah disimpan dan dilanjutkan sendiri begitu diizinkan. Cukup sekali.",
                "Izinkan",
            ),
            Needed::Controls => (
                format!("Izin Aksesibilitas, supaya {agent} bisa membaca {app}"),
                "Nyalakan COSMUS di jendela pengaturan yang muncul. Pekerjaannya dilanjutkan sendiri sesudahnya.",
                Step::Controls.action(),
            ),
            Needed::Screen => (
                format!("Izin Perekaman Layar, supaya {agent} bisa membaca {app}"),
                "Nyalakan COSMUS di jendela pengaturan yang muncul. Buka ulang COSMUS bila sistemnya memintanya.",
                Step::Screen.action(),
            ),
            Needed::Sending => (
                format!("Izinkan balasan dari {agent} dikirim lewat {app}"),
                "Balasannya sudah menunggu di Telegram Anda. Buka izin aplikasinya, lalu nyalakan Mengirim balasan.",
                "Buka izinnya",
            ),
        };
        let row = div().id(("izin", index)).role(Role::ListItem).aria_label(name.clone()).py_2().flex();
        if let Some((target, grant, terms)) = offer {
            return row
                .flex_col()
                .gap_2()
                .child(widgets::line("izin-nama", name))
                .child(muted(
                    "izin-identitas",
                    format!("{} · {}", target.app.id, text::signer(&target.app.signer)),
                ))
                .child(muted("izin-akibat", terms))
                .child(self.offer_buttons(index, grant, cx));
        }
        let wanted = unmet.clone();
        let go = button(
            format!("beri-izin-{index}"),
            self.busy.unwrap_or(label),
            Look::Primary,
            self.busy.is_none() && self.may(Ability::Automate),
            cx.listener(move |shell, _, window, cx| match wanted.needed {
                Needed::App | Needed::Sending => shell.allow_waiting(wanted.clone(), window, cx),
                Needed::Controls => shell.request_permission(window, cx),
                Needed::Screen => shell.request_screen_permission(window, cx),
            }),
        )
        .aria_label(format!("{label}: {name}"));
        row.flex_wrap()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w(px(280.))
                    .child(widgets::line("izin-nama", name))
                    .child(muted("izin-sebab", why)),
            )
            .child(go)
    }

    /// Mengizinkan aplikasinya di tempat, atau memilih sendiri aksinya di halaman izinnya.
    fn offer_buttons(&self, index: usize, grant: NewGrant, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none() && self.may(Ability::Automate);
        let id = grant.target().to_owned();
        let allow = button(
            format!("izinkan-langsung-{index}"),
            self.busy.unwrap_or(grant.label()),
            Look::Primary,
            is_ready,
            cx.listener(move |shell, _, window, cx| shell.permit(grant.clone(), window, cx)),
        );
        let choose = button(
            format!("atur-izin-{index}"),
            "Atur sendiri",
            Look::Secondary,
            is_ready,
            cx.listener(move |shell, _, window, cx| shell.complete_app(id.clone(), true, window, cx)),
        );
        div().flex().flex_wrap().gap_3().child(allow).child(choose)
    }

    pub(crate) fn setup_card(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Option<Div> {
        if let Some(card) = self.unmet_card(opened, cx) {
            return Some(card);
        }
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
