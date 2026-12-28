//! Bagian layar yang dipakai berulang.

use std::{borrow::Cow, cell::Cell, rc::Rc, sync::Arc};

use gpui::{
    AnyElement, App, Bounds, BoxShadow, ClickEvent, Div, ElementId, FocusHandle, FontFeatures, FontWeight,
    Interactivity, Pixels, Point, Rgba, Role, ScrollHandle, SharedString, Stateful, StyleRefinement, Text,
    Window, canvas, div, point, prelude::*, px, relative, svg,
};

use crate::{
    text::{Notice, Tone},
    theme,
};

/// Jarak isi halaman ke tepinya.
pub const MARGIN: f32 = 16.;
/// Ruang untuk cincin fokus di tepi area gulir.
const RING: f32 = 8.;
/// Di bawah lebar jendela ini, dua kolom menjadi satu.
pub const NARROW: f32 = 900.;

/// Tombol atau baris yang bisa dipilih. Fokusnya bertahan selama tombolnya sebentar mati, misalnya saat menyimpan.
#[derive(IntoElement)]
pub struct Control {
    id: SharedString,
    is_enabled: bool,
    focus: Option<FocusHandle>,
    base: Stateful<Div>,
}

impl Control {
    /// Memakai `focus` milik pemanggil, supaya tombol ini bisa difokus begitu layarnya muncul.
    pub fn focused_by(self, focus: &FocusHandle) -> Self {
        Self { focus: Some(focus.clone()), ..self }
    }

    fn new(
        id: SharedString,
        is_enabled: bool,
        hovered: Rgba,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        let selector = id.clone();
        let base = div()
            .id(ElementId::Name(id.clone()))
            .debug_selector(move || selector.to_string())
            .role(Role::Button)
            .focus_visible(ring)
            .map(|base| {
                if is_enabled {
                    base.cursor_pointer()
                        .hover(move |style| style.bg(hovered))
                        .active(|style| style.opacity(0.8))
                        .on_click(on_click)
                } else {
                    base.opacity(0.5).aria_description("Sedang tidak tersedia")
                }
            });
        Self { id, is_enabled, focus: None, base }
    }
}

impl RenderOnce for Control {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let own = window.use_keyed_state(ElementId::Name(self.id), cx, |_, cx| cx.focus_handle());
        let focus = self.focus.unwrap_or_else(|| own.read(cx).clone()).tab_stop(self.is_enabled);
        self.base.track_focus(&focus).child(beacon(focus))
    }
}

impl Styled for Control {
    fn style(&mut self) -> &mut StyleRefinement {
        self.base.style()
    }
}

impl InteractiveElement for Control {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.base.interactivity()
    }
}

impl StatefulInteractiveElement for Control {}

impl ParentElement for Control {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.base.extend(elements);
    }
}

/// Memberi tahu [`Scroll`] di mana elemen yang difokus berada.
pub fn beacon(focus: FocusHandle) -> impl IntoElement {
    let tell = move |bounds, window: &mut Window, _: &mut App| {
        if focus.is_focused(window) {
            window.request_autoscroll(bounds);
        }
    };
    canvas(tell, |_, (), _, _| {}).absolute().top_0().left_0().size_full()
}

/// Isi halaman yang bergulir di bawah header, dan mengikuti fokus papan ketik.
#[derive(Clone, Default)]
pub struct Scroll {
    handle: ScrollHandle,
    is_following: Rc<Cell<bool>>,
    wanted: Rc<Cell<Option<&'static str>>>,
}

impl Scroll {
    /// Pada gambar berikutnya, halaman digulir sampai elemen yang difokus terlihat.
    pub fn follow_focus(&self) {
        self.is_following.set(true);
    }

    /// Klik tidak pernah menggulir halaman di bawah penunjuk.
    pub fn stay(&self) {
        self.is_following.set(false);
    }

    pub fn to_top(&self) {
        self.wanted.set(None);
        self.handle.set_offset(Point::default());
    }

    /// Pada gambar berikutnya, halaman digulir ke bagian yang ditandai [`Self::mark`] dengan nama ini.
    pub fn go_to(&self, part: &'static str) {
        self.wanted.set(Some(part));
    }

    /// Dipasang di dalam bagiannya, yang harus `relative`.
    pub fn mark(&self, part: &'static str) -> impl IntoElement + use<> {
        let scroll = self.clone();
        let tell = move |bounds, window: &mut Window, _: &mut App| {
            if scroll.wanted.get() == Some(part) {
                scroll.wanted.set(None);
                scroll.follow_focus();
                // Yang setinggi halamannya selalu digulir sampai tepi atasnya terlihat.
                let mut bounds: Bounds<Pixels> = bounds;
                bounds.size.height = bounds.size.height.max(scroll.handle.bounds().size.height);
                window.request_autoscroll(bounds);
            }
        };
        canvas(tell, |_, (), _, _| {}).absolute().top_0().left_0().size_full()
    }

    pub fn body(&self) -> Stateful<Div> {
        let scroll = self.clone();
        div()
            .on_children_prepainted(move |_, window, cx| {
                if let Some(bounds) = window.take_autoscroll()
                    && scroll.is_following.take()
                    && scroll.reveal(bounds)
                {
                    window.defer(cx, |window, _| window.refresh());
                }
            })
            .id("isi")
            .debug_selector(|| "halaman".into())
            .track_scroll(&self.handle)
            .flex_1()
            .min_h_0()
            .w_full()
            .overflow_y_scroll()
            .p(px(MARGIN))
            // Fokus di header atau rail bukan urusan halaman ini.
            .child(canvas(|_, window, _| _ = window.take_autoscroll(), |_, (), _, _| {}).absolute())
    }

    /// Mengembalikan `true` bila halamannya bergeser.
    fn reveal(&self, bounds: Bounds<Pixels>) -> bool {
        let seen = self.handle.bounds();
        let (top, bottom) = (seen.top() + px(RING), seen.bottom() - px(RING));
        let shift = if bounds.top() < top || bounds.size.height > bottom - top {
            top - bounds.top()
        } else {
            (bottom - bounds.bottom()).min(px(0.))
        };
        self.handle.set_offset(self.handle.offset() + point(px(0.), shift));
        shift != px(0.)
    }
}

/// Teks yang juga masuk ke pohon aksesibilitas.
pub fn text(id: &'static str, content: impl Into<SharedString>) -> Text {
    Text::new(id.into(), content.into())
}

pub fn title(id: &'static str, content: impl Into<SharedString>) -> Stateful<Div> {
    let content = content.into();
    div()
        .id(id)
        .role(Role::Heading)
        .aria_level(1)
        .aria_label(content.clone())
        .text_size(px(34.))
        .line_height(px(42.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(content)
}

/// Baris kecil di atas judul, dengan huruf terminal dan kursornya.
#[cfg(feature = "pilot")]
pub fn eyebrow(id: &'static str, content: &str) -> Div {
    let palette = theme::now();
    div()
        .flex()
        .flex_none()
        .font_family(theme::MONO)
        .text_size(px(13.))
        .line_height(px(20.))
        .text_color(palette.focus)
        .child(div().child("> "))
        .child(text(id, content.to_lowercase()))
        .child(div().child("_"))
}

pub fn heading(id: &'static str, content: impl Into<SharedString>) -> Stateful<Div> {
    let content = content.into();
    div()
        .id(id)
        .role(Role::Heading)
        .aria_level(2)
        .aria_label(content.clone())
        .text_size(px(18.))
        .line_height(px(26.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(content)
}

pub fn muted(id: &'static str, content: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(14.))
        .line_height(px(21.))
        .text_color(theme::now().muted_foreground)
        .child(text(id, content))
}

/// Cincin fokus 2 dp dengan jarak 3 dp.
pub fn ring(style: StyleRefinement) -> StyleRefinement {
    let shadow = |color: Rgba, spread| BoxShadow::new(px(0.), px(0.), color.into()).spread_radius(px(spread));
    let palette = theme::now();
    style.shadow(vec![shadow(palette.focus, 5.), shadow(palette.raised, 3.)])
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    Primary,
    Secondary,
    /// Tanpa latar, untuk aksi yang jarang dipakai.
    Plain,
    /// Pilihan yang sedang berlaku di antara beberapa pilihan.
    Chosen,
}

/// Ikon lucide. Lisensinya di `assets/icons/LICENSE`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Office,
    Tasks,
    Inbox,
    Knowledge,
    Usage,
    Models,
    Settings,
    Map,
    List,
    Pause,
    Play,
    Terminal,
    Lock,
    Agents,
    History,
    Archive,
    /// Hanya di menu ruang kerja, yang tidak ada di uji coba.
    #[cfg(not(feature = "pilot"))]
    Close,
    Alert,
    Done,
    Failed,
    Started,
    Noted,
    Asked,
    App,
    Down,
    Up,
    Mic,
}

impl Icon {
    const fn data(self) -> &'static [u8] {
        match self {
            Self::Office => include_bytes!("../../../assets/icons/building-2.svg"),
            Self::Tasks => include_bytes!("../../../assets/icons/clipboard-list.svg"),
            Self::Inbox => include_bytes!("../../../assets/icons/inbox.svg"),
            Self::Knowledge => include_bytes!("../../../assets/icons/book-open-text.svg"),
            Self::Usage => include_bytes!("../../../assets/icons/gauge.svg"),
            Self::Models => include_bytes!("../../../assets/icons/cpu.svg"),
            Self::Settings => include_bytes!("../../../assets/icons/settings.svg"),
            Self::Map => include_bytes!("../../../assets/icons/map.svg"),
            Self::List => include_bytes!("../../../assets/icons/list.svg"),
            Self::Pause => include_bytes!("../../../assets/icons/pause.svg"),
            Self::Play => include_bytes!("../../../assets/icons/play.svg"),
            Self::Terminal => include_bytes!("../../../assets/icons/terminal.svg"),
            Self::Lock => include_bytes!("../../../assets/icons/lock-keyhole.svg"),
            Self::Agents => include_bytes!("../../../assets/icons/users.svg"),
            Self::History => include_bytes!("../../../assets/icons/history.svg"),
            Self::Archive => include_bytes!("../../../assets/icons/archive.svg"),
            #[cfg(not(feature = "pilot"))]
            Self::Close => include_bytes!("../../../assets/icons/log-out.svg"),
            Self::Alert => include_bytes!("../../../assets/icons/triangle-alert.svg"),
            Self::Done => include_bytes!("../../../assets/icons/circle-check.svg"),
            Self::Failed => include_bytes!("../../../assets/icons/circle-x.svg"),
            Self::Started => include_bytes!("../../../assets/icons/circle-play.svg"),
            Self::Noted => include_bytes!("../../../assets/icons/circle-dot.svg"),
            Self::Asked => include_bytes!("../../../assets/icons/send.svg"),
            Self::App => include_bytes!("../../../assets/icons/app-window.svg"),
            Self::Down => include_bytes!("../../../assets/icons/chevron-down.svg"),
            Self::Up => include_bytes!("../../../assets/icons/chevron-up.svg"),
            Self::Mic => include_bytes!("../../../assets/icons/mic.svg"),
        }
    }
}

/// Artinya selalu tertulis di sebelahnya, jadi ikon tidak dibacakan.
pub fn icon(icon: Icon, size: f32, color: Rgba) -> impl IntoElement {
    svg().data(icon.data()).size(px(size)).flex_none().text_color(color)
}

/// Tombol dengan ikon di depan teksnya.
pub fn icon_button(
    id: impl Into<SharedString>,
    mark: Icon,
    label: impl Into<SharedString>,
    look: Look,
    is_enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Control {
    // Ikonnya ditambahkan sesudah label, tetapi tampil di depannya.
    button(id, label, look, is_enabled, on_click).flex_row_reverse().gap_2().child(icon(
        mark,
        16.,
        look.colors().1,
    ))
}

/// Seperti [`icon_button`]. Bila `is_short`, hanya ikonnya yang tampil dan labelnya tetap dibacakan.
pub fn folding_button(
    id: impl Into<SharedString>,
    mark: Icon,
    label: &'static str,
    is_short: bool,
    look: Look,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Control {
    icon_button(id, mark, if is_short { "" } else { label }, look, true, on_click)
        .aria_label(label)
        .when(is_short, |button| button.gap_0())
}

impl Look {
    /// Warna latar, teks, dan latar saat disentuh.
    fn colors(self) -> (Rgba, Rgba, Rgba) {
        let palette = theme::now();
        match self {
            Self::Primary => (palette.primary, palette.primary_foreground, palette.primary_hover),
            Self::Secondary | Self::Plain => (palette.background, palette.foreground, palette.hovered),
            Self::Chosen => (palette.muted, palette.foreground, palette.hovered),
        }
    }
}

/// `is_enabled` mematikan klik dan melewatkannya saat Tab, tetapi tombolnya tetap terlihat.
pub fn button(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    look: Look,
    is_enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Control {
    let label = label.into();
    let palette = theme::now();
    let (background, color, hovered) = match look {
        // Hijau terang yang diredupkan masih tampak seperti tombol yang siap ditekan.
        Look::Primary if palette.is_terminal && !is_enabled => {
            (palette.muted, palette.foreground, palette.muted)
        }
        _ => look.colors(),
    };
    Control::new(id.into(), is_enabled, hovered, on_click)
        .aria_label(label.clone())
        .h(px(40.))
        .px_4()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .map(|button| {
            if palette.is_terminal { button.rounded_full() } else { button.rounded(px(theme::RADIUS_BUTTON)) }
        })
        .when(palette.is_terminal && look == Look::Primary, |button| button.font_family(theme::MONO))
        .when(look != Look::Plain, |button| button.bg(background))
        .when(look == Look::Secondary, |button| button.border_1().border_color(palette.input))
        .when(look == Look::Chosen, |button| button.border_1().border_color(palette.focus))
        .when(look == Look::Primary && is_enabled, |button| button.shadow(vec![theme::shade(6.)]))
        .text_color(color)
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .whitespace_nowrap()
        .child(label)
}

/// Baris atau ikon yang bisa ditekan, tanpa bentuk sendiri. `label` dibacakan sebagai ganti isinya.
pub fn pressable(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    is_enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Control {
    Control::new(id.into(), is_enabled, theme::now().hovered, on_click)
        .aria_label(label.into())
        .flex()
        .items_center()
        .rounded(px(theme::RADIUS_BUTTON))
}

/// Pesan dengan batas dan teks yang jelas. Warnanya hanya pelengkap.
pub fn notice(id: &'static str, notice: &Notice) -> Stateful<Div> {
    let role = if notice.tone == Tone::Danger { Role::Alert } else { Role::Status };
    div()
        .id(id)
        .debug_selector(|| id.into())
        .role(role)
        .aria_label(notice.text.clone())
        .w_full()
        .px_4()
        .py_3()
        .rounded(px(theme::RADIUS_INSET))
        .bg(theme::now().muted)
        .border_1()
        .border_color(notice.tone.color())
        .text_size(px(14.))
        .line_height(px(21.))
        .child(notice.text.clone())
}

pub fn chip(id: &'static str, notice: &Notice) -> Div {
    div()
        .flex()
        .items_center()
        .gap_2()
        .text_size(px(13.))
        .child(div().size(px(8.)).flex_none().rounded_full().bg(notice.tone.color()))
        .child(text(id, notice.text.clone()))
}

/// Status dalam bentuk pil. Artinya selalu tertulis, warnanya hanya pelengkap.
pub fn pill(id: &'static str, notice: &Notice) -> Div {
    chip(id, notice).px_3().py(px(4.)).rounded_full().bg(soft(notice.tone)).whitespace_nowrap()
}

/// Latar pucat untuk sebuah status.
fn soft(tone: Tone) -> Rgba {
    let palette = theme::now();
    match tone {
        Tone::Attention => palette.caution,
        Tone::Good => palette.tint,
        Tone::Danger => Rgba { a: 0.12, ..palette.destructive },
        Tone::Info => palette.hovered,
    }
}

/// Ikon di dalam lingkaran pucat. Artinya harus tertulis di sebelahnya.
pub fn disc(mark: Icon, tone: Tone) -> Div {
    div()
        .size(px(34.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(soft(tone))
        .child(icon(mark, 17., tone.color()))
}

/// Angka dengan lebar yang sama, supaya tidak bergeser saat nilainya berubah.
pub fn digits<E: Styled>(content: E) -> E {
    content.font_features(FontFeatures(Arc::new(vec![("tnum".into(), 1)])))
}

/// Kaca di bilah atas, sidebar, dan kontrol segmen. Hanya latarnya yang tembus pandang, teks dan ikonnya tetap pekat.
/// GPUI hanya bisa memburamkan yang ada di belakang jendela, jadi buramnya berasal dari jendelanya sendiri.
pub fn bar() -> Div {
    let palette = theme::now();
    div().bg(palette.bar).border_1().border_color(palette.border).shadow(theme::lift(16.))
}

/// Lembar yang harus dibaca, hampir pekat di atas kaca.
pub fn panel() -> Div {
    div()
        .p_6()
        .rounded(px(theme::RADIUS_PANEL))
        .bg(theme::now().card)
        .border_1()
        .border_color(theme::now().border)
        .shadow(theme::lift(18.))
}

/// Dua cahaya redup di latar jendela, supaya kacanya punya sesuatu untuk dilihat. Hanya hiasan.
pub fn aurora() -> Div {
    const SIZE: f32 = 320.;
    let orb = || {
        div().absolute().size(px(SIZE)).rounded_full().shadow(vec![theme::glow(
            theme::now().aurora,
            theme::now().aurora.a,
            110.,
        )])
    };
    div()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .overflow_hidden()
        .child(orb().top(px(-SIZE / 2.)).right(px(SIZE / 4.)))
        .child(orb().bottom(px(-SIZE / 3.)).left(px(-SIZE / 4.)))
}

pub fn section(id: &'static str, name: &'static str) -> Div {
    panel().flex().flex_col().gap_4().child(heading(id, name))
}

/// Beberapa pilihan dengan satu nama.
pub fn group(id: &'static str, label: &'static str) -> Stateful<Div> {
    div().id(id).role(Role::RadioGroup).aria_label(label).flex().flex_wrap().gap_2()
}

/// Daftar di kiri dan isinya di kanan, atau bertumpuk di jendela sempit.
pub fn columns(window_width: f32, side: Div, main: Div) -> Div {
    if window_width < NARROW {
        div().w_full().flex().flex_col().gap_4().child(side.w_full()).child(main.w_full())
    } else {
        let main = div().flex_1().min_w_0().child(main);
        div().w_full().flex().items_start().gap_4().child(side.w(px(280.)).flex_none()).child(main)
    }
}

/// Seperti [`columns`], tetapi di jendela sempit isinya di atas dan daftarnya menyusul di bawah.
pub fn columns_content_first(window_width: f32, side: Div, main: Div) -> Div {
    if window_width < NARROW {
        div().w_full().flex().flex_col().gap_4().child(main.w_full()).child(side.w_full())
    } else {
        columns(window_width, side, main)
    }
}

/// Satu baris teks biasa.
pub fn line(id: impl Into<ElementId>, content: impl Into<SharedString>) -> Div {
    div().text_size(px(14.)).line_height(px(21.)).child(Text::new(id.into(), content.into()))
}

/// Teks panjang milik pengguna atau model, dengan barisnya sendiri.
pub fn passage(id: &'static str, content: Cow<'_, str>) -> Div {
    div().w_full().text_size(px(14.)).line_height(px(22.)).child(text(id, content.into_owned()))
}

/// Baris daftar yang bisa dipilih. Isinya ditambahkan pemanggil, dan `label` dibacakan sebagai gantinya.
pub fn choice_row(
    id: impl Into<SharedString>,
    label: impl Into<SharedString>,
    is_chosen: bool,
    is_enabled: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Control {
    let palette = theme::now();
    Control::new(id.into(), is_enabled, palette.hovered, on_click)
        .aria_label(label.into())
        .aria_selected(is_chosen)
        .w_full()
        .px_4()
        .py_3()
        .flex()
        .flex_col()
        .gap_1()
        .rounded(px(theme::RADIUS_INSET))
        .border_1()
        .border_color(if is_chosen { palette.focus } else { palette.border })
        .bg(if is_chosen { palette.muted } else { palette.card })
}

/// Kemajuan sebuah pemindahan. Angkanya juga harus tertulis di dekatnya.
pub fn progress(label: &'static str, percent: u8) -> Stateful<Div> {
    let palette = theme::now();
    div()
        .id("kemajuan")
        .role(Role::ProgressIndicator)
        .aria_label(label)
        .aria_min_numeric_value(0.)
        .aria_max_numeric_value(100.)
        .aria_numeric_value(f64::from(percent))
        .w_full()
        .h(px(6.))
        .rounded_full()
        .bg(palette.muted)
        .child(div().h_full().w(relative(f32::from(percent) / 100.)).rounded_full().bg(palette.primary))
}

pub fn fact(id: &'static str, label: &'static str, value: impl IntoElement) -> Div {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap_4()
        .child(div().flex_none().text_color(theme::now().muted_foreground).child(text(id, label)))
        .child(div().min_w_0().child(value))
}

pub fn mono(id: &'static str, value: &str) -> Div {
    div().font_family(theme::MONO).text_size(px(13.)).truncate().child(text(id, value.to_owned()))
}
