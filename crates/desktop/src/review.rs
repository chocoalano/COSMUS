//! Isi yang harus dibaca seluruhnya sebelum bisa disetujui. Dipakai pratinjau pengiriman cloud, sheet persetujuan
//! perangkat, dan Kendali AI, sehingga ketiganya tidak bisa berbeda aturan. Lihat `docs/05-design-system.md` bagian "Sheet
//! persetujuan".

use std::{
    cell::Cell,
    rc::Rc,
    time::{Duration, Instant},
};

use gpui::{
    ClickEvent, Context, Div, FocusHandle, KeyBinding, KeyDownEvent, Pixels, Role, ScrollHandle,
    SharedString, Stateful, Task, Window, actions, canvas, div, point, prelude::*, px,
};

use crate::{
    shell::Shell,
    theme,
    widgets::{self, Control, Look, MARGIN, button, muted},
};

/// Klik atau tombol yang datang lebih cepat dari ini mungkin ditujukan ke layar sebelumnya.
const PAUSE: Duration = Duration::from_millis(800);
const ROW: f32 = 40.;

actions!(pratinjau, [RowUp, RowDown, PageUp, PageDown]);

pub fn bind_keys(cx: &mut gpui::App) {
    let context = Some("Pratinjau");
    cx.bind_keys([
        KeyBinding::new("up", RowUp, context),
        KeyBinding::new("down", RowDown, context),
        KeyBinding::new("pageup", PageUp, context),
        KeyBinding::new("pagedown", PageDown, context),
    ]);
}

/// Bagian isi yang sudah terlihat, tanpa celah, sejak awalnya.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
struct Seen {
    height: Pixels,
    until: Pixels,
}

impl Seen {
    /// Menambahkan bagian yang sekarang tampil. Yang dilompati tidak dihitung, dan isi yang tingginya berubah dibaca
    /// dari awal lagi.
    fn and(self, height: Pixels, top: Pixels, bottom: Pixels) -> Self {
        let until = if self.height == height { self.until } else { px(0.) };
        Self { height, until: if top <= until + px(1.) { until.max(bottom) } else { until } }
    }

    fn is_whole(self) -> bool {
        self.height > px(0.) && self.until >= self.height - px(1.)
    }

    fn percent(self) -> i64 {
        if self.height > px(0.) { (self.until / self.height * 100.) as i64 } else { 0 }
    }
}

/// Satu bacaan yang menunggu keputusan. Isi yang berubah selalu menghasilkan bacaan baru.
pub(crate) struct Review {
    since: Instant,
    /// Ukuran isinya, misalnya `1.234 karakter`.
    size: Option<String>,
    seen: Rc<Cell<Seen>>,
    scroll: ScrollHandle,
    /// Tombol menolak. Selalu menjadi fokus awal.
    refuse: FocusHandle,
    /// Tombol setuju terakhir kali ditekan sebagai penekanan baru, bukan pengulangan tombol yang ditahan.
    is_fresh_press: bool,
    _wake: Task<()>,
}

impl Review {
    pub fn new(size: Option<String>, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let refuse = cx.focus_handle();
        refuse.focus(window, cx);
        Self {
            since: cx.background_executor().now(),
            size,
            seen: Rc::default(),
            scroll: ScrollHandle::new(),
            refuse,
            is_fresh_press: false,
            _wake: cx.spawn(async move |this, cx| {
                cx.background_executor().timer(PAUSE).await;
                let _ = this.update(cx, |_, cx| cx.notify());
            }),
        }
    }

    fn is_ready(&self, now: Instant) -> bool {
        self.seen.get().is_whole() && now - self.since >= PAUSE
    }

    /// Penekanan ini memang ditujukan untuk menyetujui yang sudah dibaca.
    pub fn accepts(&self, event: &ClickEvent, now: Instant) -> bool {
        // Klik yang mengaktifkan jendela ditujukan ke jendelanya, bukan ke tombol yang kebetulan ada di bawahnya.
        let is_meant = if event.is_keyboard() { self.is_fresh_press } else { !event.first_focus() };
        is_meant && self.is_ready(now)
    }

    /// Menggulir isi sejauh `by`, positif berarti ke bawah.
    fn roll(&self, by: Pixels) {
        let top = by - self.scroll.offset().y;
        self.scroll.set_offset(point(px(0.), -top.clamp(px(0.), self.scroll.max_offset().y)));
    }

    fn page(&self) -> Pixels {
        (self.scroll.bounds().size.height - px(ROW)).max(px(ROW))
    }

    /// Area gulir yang mencatat bagian mana dari `inner` yang pernah terlihat.
    pub fn pane(&self, id: &'static str, label: &'static str, inner: Div) -> impl IntoElement + use<> {
        let seen = self.seen.clone();
        let watch = canvas(
            move |bounds, window, cx| {
                let shown = window.content_mask().bounds;
                let top = (shown.top() - bounds.top()).max(px(0.));
                let bottom = (shown.bottom() - bounds.top()).min(bounds.size.height);
                let now = seen.get().and(bounds.size.height, top, bottom);
                if seen.replace(now) != now {
                    window.defer(cx, |window, _| window.refresh());
                }
            },
            |_, (), _, _| {},
        );
        let palette = theme::now();
        let inner = inner
            .relative()
            .w_full()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(watch.absolute().top_0().left_0().size_full());
        div()
            .id(id)
            .debug_selector(move || id.into())
            .role(Role::Document)
            .aria_label(label)
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .rounded(px(theme::RADIUS_INSET))
            .bg(palette.muted)
            .border_1()
            .border_color(palette.border)
            .child(inner)
    }
}

/// Isi persis, dalam huruf yang lebarnya sama.
pub(crate) fn literal(id: &'static str, content: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .font_family(theme::MONO)
        .text_size(px(13.))
        .line_height(px(20.))
        .child(widgets::text(id, content))
}

/// Satu keterangan di dalam bacaan.
pub(crate) fn detail(id: &'static str, label: &'static str, value: impl Into<SharedString>) -> Stateful<Div> {
    let label = muted("label", label).flex_none().w(px(130.));
    div().id(id).flex().gap_3().child(label).child(literal("nilai", value).flex_1().min_w_0())
}

impl Shell {
    pub(crate) fn shown_review(&self) -> Option<&Review> {
        let desk = self.desk.as_ref()?;
        let consent = desk.flows.consent.as_ref().map(|consent| &consent.review);
        let control = || desk.flows.control.asking.as_ref().map(|asking| &asking.review);
        let vigil = || desk.flows.vigils.asking.as_ref().map(|asking| &asking.review);
        let mission = || desk.flows.mission.asking.as_ref().map(|asking| &asking.review);
        consent
            .or_else(control)
            .or_else(vigil)
            .or_else(mission)
            .or_else(|| desk.sending.as_ref().map(|sending| &sending.review))
    }

    fn review_mut(&mut self) -> Option<&mut Review> {
        let desk = self.desk.as_mut()?;
        let consent = desk.flows.consent.as_mut().map(|consent| &mut consent.review);
        let control = desk.flows.control.asking.as_mut().map(|asking| &mut asking.review);
        let vigil = desk.flows.vigils.asking.as_mut().map(|asking| &mut asking.review);
        let mission = desk.flows.mission.asking.as_mut().map(|asking| &mut asking.review);
        consent
            .or(control)
            .or(vigil)
            .or(mission)
            .or_else(|| desk.sending.as_mut().map(|sending| &mut sending.review))
    }

    fn roll_review(&self, by: impl FnOnce(&Review) -> Pixels, cx: &mut Context<Self>) {
        if let Some(review) = self.shown_review() {
            review.roll(by(review));
            cx.notify();
        }
    }

    /// Satu halaman penuh untuk satu bacaan, dengan tombol gulir dari papan ketik.
    pub(crate) fn review_page(
        &self,
        id: &'static str,
        label: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id(id)
            .role(Role::Group)
            .aria_label(label)
            .key_context("Pratinjau")
            .on_action(cx.listener(|shell, _: &RowUp, _, cx| shell.roll_review(|_| -px(ROW), cx)))
            .on_action(cx.listener(|shell, _: &RowDown, _, cx| shell.roll_review(|_| px(ROW), cx)))
            .on_action(cx.listener(|shell, _: &PageUp, _, cx| shell.roll_review(|r| -r.page(), cx)))
            .on_action(cx.listener(|shell, _: &PageDown, _, cx| shell.roll_review(Review::page, cx)))
            .flex_1()
            .min_h_0()
            .w_full()
            .p(px(MARGIN))
            // Isi yang disetujui tidak pernah dibaca di atas kaca. Pemanggilnya memakai `theme::solidly`.
            .bg(theme::now().background)
            .rounded_tl(px(theme::RADIUS_PANEL))
            .flex()
            .flex_col()
            .gap_4()
    }

    /// Kemajuan bacaan dan tombolnya. `refuse` menjadi fokus awal, dan `accept` baru hidup sesudah semuanya dibaca.
    /// `purpose` melanjutkan kalimat "Baca sampai akhir untuk …".
    pub(crate) fn review_actions(
        &self,
        review: &Review,
        purpose: &str,
        refuse: Control,
        others: Option<Control>,
        accept: impl FnOnce(bool) -> Control,
        cx: &mut Context<Self>,
    ) -> Div {
        let seen = review.seen.get();
        let mut progress = if seen.is_whole() {
            "Semua isi sudah terlihat".to_owned()
        } else {
            format!("Baca sampai akhir untuk {purpose} · {}%", seen.percent())
        };
        if let Some(size) = &review.size {
            progress = format!("{progress} · {size}");
        }
        let may_accept = self.busy.is_none() && review.is_ready(cx.background_executor().now());
        let is_long = review.scroll.max_offset().y > px(0.);
        let buttons = div()
            .flex()
            .flex_wrap()
            .gap_3()
            .when(is_long, |actions| {
                actions.child(button(
                    "lanjut-baca",
                    "Lanjut membaca",
                    Look::Secondary,
                    !seen.is_whole(),
                    cx.listener(|shell, _, _, cx| {
                        // Dari bagian terakhir yang sudah terlihat, juga bila penggulirannya sempat melompat.
                        shell.roll_review(|r| r.seen.get().until - px(ROW) + r.scroll.offset().y, cx);
                    }),
                ))
            })
            .child(refuse.focused_by(&review.refuse))
            .children(others)
            .child(accept(may_accept).on_key_down(cx.listener(|shell, event: &KeyDownEvent, _, _| {
                if let Some(review) = shell.review_mut() {
                    review.is_fresh_press = !event.is_held;
                }
            })));
        div()
            .flex_none()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_3()
            .child(div().flex_1().min_w(px(220.)).child(muted("terlihat", progress)))
            .child(buttons)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(parts: &[(f32, f32)]) -> Seen {
        parts.iter().fold(Seen::default(), |seen, (top, bottom)| seen.and(px(100.), px(*top), px(*bottom)))
    }

    #[test]
    fn only_an_unbroken_reading_counts() {
        assert!(!Seen::default().is_whole(), "isi yang belum digambar belum terlihat");
        assert!(seen(&[(0., 100.)]).is_whole());
        assert!(seen(&[(0., 40.), (30., 70.), (70., 100.)]).is_whole());
        let jumped = seen(&[(0., 40.), (60., 100.)]);
        assert_eq!((jumped.is_whole(), jumped.percent()), (false, 40));
        assert!(jumped.and(px(100.), px(35.), px(75.)).and(px(100.), px(60.), px(100.)).is_whole());
        let folded = seen(&[(0., 100.)]).and(px(140.), px(60.), px(140.));
        assert!(!folded.is_whole(), "lebar jendela yang berubah menyusun ulang isinya");
    }
}
