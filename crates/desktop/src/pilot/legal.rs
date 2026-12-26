//! Syarat dan Pemberitahuan Privasi: dibaca sebelum memutuskan, dan dibuka lagi kapan saja selama uji coba.

use cosmus_app_core::pilot::{Consented, LegalDocument, LegalPart};
use gpui::{
    AnyElement, Context, Div, FontWeight, KeyDownEvent, Role, Stateful, Toggled, div, point, prelude::*, px,
};

use super::Paper;
use crate::{
    shell::Shell,
    text::{Notice, Tone},
    theme,
    widgets::{self, Control, Look, button, choice_row, line, muted, notice, panel, title},
};

const STEP: f32 = 48.;

impl Shell {
    /// Kedua naskah dalam satu bidang yang bergulir sendiri, juga lewat papan ketik.
    pub(super) fn papers(
        &self,
        (terms, privacy): (&LegalDocument, &LegalDocument),
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let shown = match self.pilot.paper {
            Paper::Terms => terms,
            Paper::Privacy => privacy,
        };
        let tabs = [
            ("naskah-syarat", "Syarat dan Ketentuan", Paper::Terms),
            ("naskah-privasi", "Pemberitahuan Privasi", Paper::Privacy),
        ];
        let tabs = tabs.map(|(id, label, paper)| {
            let is_chosen = self.pilot.paper == paper;
            let look = if is_chosen { Look::Chosen } else { Look::Secondary };
            button(id, label, look, true, cx.listener(move |shell, _, _, cx| shell.turn_to_paper(paper, cx)))
                .role(Role::Tab)
                .aria_selected(is_chosen)
        });
        let version = format!("Versi {}, berlaku sejak {}", shown.version, shown.effective);
        div()
            .w_full()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .id("naskah-pilihan")
                    .role(Role::TabList)
                    .aria_label("Naskah")
                    .flex()
                    .flex_wrap()
                    .gap_2()
                    .children(tabs),
            )
            .child(muted("naskah-versi", version))
            .child(self.paper(shown, height, cx))
    }

    fn paper(&self, document: &LegalDocument, height: f32, cx: &mut Context<Self>) -> Stateful<Div> {
        let palette = theme::now();
        let parts = document.parts().into_iter().enumerate().map(|(index, part)| {
            let id = ("bagian-naskah", index);
            let strong = |text: &str, size: f32| {
                line(id, text.to_owned())
                    .text_size(px(size))
                    .line_height(px(size * 1.4))
                    .font_weight(FontWeight::SEMIBOLD)
            };
            match part {
                LegalPart::Title(text) => strong(text, 20.),
                LegalPart::Heading(text) => strong(text, 16.).mt_3(),
                LegalPart::Paragraph(text) => line(id, text).line_height(px(23.)),
                LegalPart::Item(text) => div()
                    .flex()
                    .gap_3()
                    .child(div().flex_none().text_color(palette.focus).child("•"))
                    .child(line(id, text).flex_1().min_w_0().line_height(px(23.))),
            }
        });
        let parts: Vec<_> = parts.collect();
        div()
            .id("naskah")
            .debug_selector(|| "naskah".into())
            .role(Role::Document)
            .aria_label("Isi naskah, gulir dengan panah atau Page Down")
            .track_focus(&self.pilot.paper_focus)
            .focus_visible(widgets::ring)
            .on_key_down(cx.listener(|shell, event: &KeyDownEvent, _, cx| {
                shell.scroll_paper(&event.keystroke.key, cx);
            }))
            .track_scroll(&self.pilot.paper_scroll)
            .overflow_y_scroll()
            .w_full()
            .h(px(height))
            .p_5()
            .rounded(px(theme::RADIUS_INSET))
            .bg(palette.background)
            .border_1()
            .border_color(palette.border)
            .flex()
            .flex_col()
            .gap_3()
            .children(parts)
    }

    fn scroll_paper(&self, key: &str, cx: &mut Context<Self>) {
        let scroll = &self.pilot.paper_scroll;
        let page = f32::from(scroll.bounds().size.height) - STEP;
        let (at, last) = (f32::from(scroll.offset().y), -f32::from(scroll.max_offset().y));
        let to = match key {
            "down" => at - STEP,
            "up" => at + STEP,
            "pagedown" => at - page,
            "pageup" => at + page,
            "home" => 0.,
            "end" => last,
            _ => return,
        };
        scroll.set_offset(point(px(0.), px(to.clamp(last.min(0.), 0.))));
        cx.stop_propagation();
        cx.notify();
    }

    /// Dua pernyataan yang terpisah, lalu keputusannya. Tidak ada yang tercentang sejak awal.
    pub(super) fn decision(&self, terms: &LegalDocument, may_decline: bool, cx: &mut Context<Self>) -> Div {
        let (desk, is_ready) = (&self.pilot, self.busy.is_none());
        let agrees = check(
            "setuju-syarat",
            format!(
                "Saya sudah membaca dan menyetujui Syarat dan Ketentuan Uji Coba versi {}.",
                terms.version
            ),
            desk.has_agreed,
            is_ready,
            cx.listener(|shell, _, _, cx| {
                shell.pilot.has_agreed = !shell.pilot.has_agreed;
                cx.notify();
            }),
        );
        let has_read = check(
            "baca-privasi",
            "Saya sudah membaca Pemberitahuan Privasi.".into(),
            desk.has_read_privacy,
            is_ready,
            cx.listener(|shell, _, _, cx| {
                shell.pilot.has_read_privacy = !shell.pilot.has_read_privacy;
                cx.notify();
            }),
        );
        div().w_full().flex().flex_col().gap_3().child(agrees).child(has_read).child(
            div()
                .mt_1()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(button(
                    "setuju",
                    self.busy.unwrap_or("Setuju dan lanjutkan"),
                    Look::Primary,
                    is_ready && desk.has_agreed && desk.has_read_privacy,
                    cx.listener(|shell, _, window, cx| {
                        shell.decide_terms(Consented::Accepted, window, cx);
                    }),
                ))
                .when(may_decline, |row| {
                    row.child(button(
                        "tolak",
                        "Saya tidak setuju",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| {
                            shell.decide_terms(Consented::Declined, window, cx);
                        }),
                    ))
                }),
        )
    }

    /// Halaman yang selalu bisa dibuka selama uji coba. Yang tampil adalah naskah yang disetujui.
    pub(crate) fn legal_page(&self, cx: &mut Context<Self>) -> AnyElement {
        let height = (self.height - 330.).max(260.);
        let has_new = self.trial().is_some_and(|trial| trial.has_new_terms);
        let is_new = self.pilot.is_deciding_again;
        let page = div().w_full().max_w(px(920.)).flex().flex_col().gap_4().child(
            div()
                .flex()
                .flex_wrap()
                .items_center()
                .gap_3()
                .child(title("judul", "Syarat dan privasi").flex_1().min_w(px(280.)))
                .child(self.save_evidence_button(Look::Secondary, cx)),
        );
        let page = match (&self.pilot.current, &self.pilot.agreed) {
            (Ok((terms, privacy)), _) if is_new => page
                .child(panel().child(self.papers((terms, privacy), height, cx)))
                .child(self.decision(terms, false, cx)),
            (_, Some(consent)) => page
                .when(has_new, |page| {
                    page.child(notice(
                        "naskah-baru",
                        &Notice::new(
                            Tone::Attention,
                            "Ada versi baru. Yang sudah Anda setujui tetap berlaku sampai masa aktifnya habis.",
                        ),
                    ))
                    .child(div().flex().child(button(
                        "baca-versi-baru",
                        "Baca versi baru",
                        Look::Primary,
                        true,
                        cx.listener(|shell, _, window, cx| shell.decide_again(window, cx)),
                    )))
                })
                .child(panel().child(self.papers((&consent.terms, &consent.privacy), height, cx))),
            _ => page.child(muted("naskah-memuat", self.busy.unwrap_or("Naskahnya belum terbuka."))).child(
                div().flex().child(button(
                    "buka-naskah",
                    "Buka naskah",
                    Look::Secondary,
                    self.busy.is_none(),
                    cx.listener(|shell, _, window, cx| shell.read_agreed(window, cx)),
                )),
            ),
        };
        self.scroll.body().child(page).into_any_element()
    }
}

fn check(
    id: &'static str,
    label: String,
    is_on: bool,
    is_enabled: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Control {
    let palette = theme::now();
    let mark = div()
        .flex_none()
        .size(px(20.))
        .mt(px(1.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .border_1()
        .border_color(if is_on { palette.focus } else { palette.muted_foreground })
        .text_size(px(13.))
        .when(is_on, |mark| mark.bg(palette.primary).text_color(palette.primary_foreground).child("✓"));
    choice_row(id, label.clone(), is_on, is_enabled, on_click)
        .role(Role::CheckBox)
        .aria_toggled(Toggled::from(is_on))
        .flex_row()
        .gap_3()
        .child(mark)
        .child(div().flex_1().min_w_0().text_size(px(14.)).line_height(px(21.)).child(label))
}
