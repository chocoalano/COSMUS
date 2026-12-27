//! Kolom teks satu baris, kolom banyak baris, dan bacaan yang teksnya bisa dipilih. GPUI tidak menyediakannya, jadi
//! bentuknya mengikuti contoh `input.rs` miliknya.

use std::ops::Range;

use gpui::{
    App, AvailableSpace, Bounds, ClipboardItem, Context, CursorStyle, Element, ElementId,
    ElementInputHandler, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId,
    InspectorElementId, KeyBinding, LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    PaintQuad, Pixels, Point, Role, ScrollHandle, SharedString, Style, TextAlign, TextRun, UTF16Selection,
    UnderlineStyle, Window, WrappedLine, actions, div, fill, point, prelude::*, px, relative, size,
};
use secrecy::SecretString;
use unicode_segmentation::UnicodeSegmentation;
use zeroize::{Zeroize, Zeroizing};

use crate::{
    text::{self, Notice, Tone},
    theme,
    widgets::{self, Look},
};

const DOT: &str = "•";
const LINE: f32 = 22.;
/// Jarak atas dan bawah teks di kolom banyak baris.
const INSET: f32 = 8.;
/// Yang boleh melewati batas di kolom yang [`TextField::roomy`], supaya tempelan yang kepanjangan masih bisa diperbaiki.
const SPARE: usize = 20_000;

actions!(
    kolom,
    [
        Backspace,
        Delete,
        Left,
        Right,
        SelectLeft,
        SelectRight,
        SelectAll,
        Home,
        End,
        Paste,
        Cut,
        Copy,
        Submit,
        Up,
        Down,
        SelectUp,
        SelectDown,
        SelectHome,
        SelectEnd,
        Top,
        Bottom
    ]
);

pub fn bind_keys(cx: &mut App) {
    let context = Some("Kolom");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, context),
        KeyBinding::new("delete", Delete, context),
        KeyBinding::new("left", Left, context),
        KeyBinding::new("right", Right, context),
        KeyBinding::new("shift-left", SelectLeft, context),
        KeyBinding::new("shift-right", SelectRight, context),
        KeyBinding::new("home", Home, context),
        KeyBinding::new("end", End, context),
        KeyBinding::new(shortcut!("a"), SelectAll, context),
        KeyBinding::new(shortcut!("v"), Paste, context),
        KeyBinding::new(shortcut!("c"), Copy, context),
        KeyBinding::new(shortcut!("x"), Cut, context),
        KeyBinding::new("enter", Submit, context),
        KeyBinding::new("shift-home", SelectHome, context),
        KeyBinding::new("shift-end", SelectEnd, context),
    ]);
    let context = Some("Baris");
    cx.bind_keys([
        KeyBinding::new("up", Up, context),
        KeyBinding::new("down", Down, context),
        KeyBinding::new("shift-up", SelectUp, context),
        KeyBinding::new("shift-down", SelectDown, context),
        KeyBinding::new(shortcut!("up"), Top, context),
        KeyBinding::new(shortcut!("down"), Bottom, context),
        KeyBinding::new("ctrl-home", Top, context),
        KeyBinding::new("ctrl-end", Bottom, context),
    ]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// Hanya angka. Isinya tidak tampil, tidak bisa disalin, dan tidak dibacakan.
    Pin,
    /// Frasa sandi. Dijaga seperti PIN, tetapi boleh berisi apa saja.
    Passphrase,
    /// Beberapa baris. Enter menambah baris.
    Lines,
    /// Hanya dibaca dan dipilih.
    Reader,
}

/// Enter ditekan di dalam kolom satu baris.
pub struct Submitted;

/// Teks yang sudah dibagi menjadi baris, tanpa posisinya di layar.
struct Laid {
    lines: Vec<WrappedLine>,
    line_height: Pixels,
}

impl Laid {
    fn height(&self) -> Pixels {
        self.lines.iter().map(|line| line.size(self.line_height).height).sum()
    }

    /// Letak sebuah nomor byte. Di tempat baris dilipat, letaknya di awal baris berikutnya.
    fn position(&self, offset: usize) -> Point<Pixels> {
        let (mut start, mut top) = (0, px(0.));
        for line in &self.lines {
            if offset <= start + line.len() {
                let index = offset - start;
                let folds =
                    line.wrap_boundaries().iter().map(|at| line.runs()[at.run_ix].glyphs[at.glyph_ix].index);
                let (row, first) = folds
                    .enumerate()
                    .take_while(|(_, fold)| *fold <= index)
                    .last()
                    .map_or((0, 0), |(row, fold)| (row + 1, fold));
                let x = |index| line.unwrapped_layout.x_for_index(index);
                return point(x(index) - x(first), top + self.line_height * row as f32);
            }
            start += line.len() + 1;
            top += line.size(self.line_height).height;
        }
        point(px(0.), top)
    }

    /// Nomor byte terdekat. Di atas teks berarti awal, dan di bawahnya berarti akhir.
    fn closest(&self, position: Point<Pixels>) -> usize {
        let (mut start, mut top) = (0, px(0.));
        if position.y < px(0.) {
            return 0;
        }
        for line in &self.lines {
            let height = line.size(self.line_height).height;
            if position.y < top + height {
                let inside = point(position.x, position.y - top);
                let (Ok(index) | Err(index)) = line.closest_index_for_position(inside, self.line_height);
                return start + index;
            }
            start += line.len() + 1;
            top += height;
        }
        start.saturating_sub(1)
    }
}

pub struct TextField {
    id: &'static str,
    kind: Kind,
    label: SharedString,
    placeholder: SharedString,
    max_chars: usize,
    is_roomy: bool,
    /// Namanya tampil di atas kolomnya, juga sesudah kolomnya terisi.
    is_titled: bool,
    /// Berapa karakter yang tidak muat pada tempelan atau ketikan terakhir.
    lost: usize,
    focus: FocusHandle,
    content: Zeroizing<String>,
    selected: Range<usize>,
    is_reversed: bool,
    marked: Option<Range<usize>>,
    layout: Option<Laid>,
    bounds: Option<Bounds<Pixels>>,
    is_selecting: bool,
    /// Tinggi yang terlihat, dalam baris.
    rows: usize,
    scroll: ScrollHandle,
    /// Kursornya baru berpindah, jadi harus terlihat.
    follows_cursor: bool,
    /// Kolomnya berisi perintah, jadi boleh diisi dengan bicara.
    takes_speech: bool,
    /// Tempat hasil dikte. Hilang begitu isinya diubah dengan cara lain.
    spoken: Option<Range<usize>>,
}

impl EventEmitter<Submitted> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(
        id: &'static str,
        kind: Kind,
        label: impl Into<SharedString>,
        placeholder: impl Into<SharedString>,
        max_chars: usize,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            id,
            kind,
            label: label.into(),
            placeholder: placeholder.into(),
            max_chars,
            is_roomy: false,
            is_titled: false,
            lost: 0,
            focus: cx.focus_handle().tab_stop(true),
            // Cukup besar agar isi rahasia tidak pernah berpindah tempat di memori dan meninggalkan salinan.
            content: Zeroizing::new(String::with_capacity(match kind {
                Kind::Pin | Kind::Passphrase => max_chars * 4,
                Kind::Text | Kind::Lines | Kind::Reader => 0,
            })),
            selected: 0..0,
            is_reversed: false,
            marked: None,
            layout: None,
            bounds: None,
            is_selecting: false,
            rows: 1,
            scroll: ScrollHandle::new(),
            follows_cursor: false,
            takes_speech: false,
            spoken: None,
        }
    }

    /// Boleh diisi dengan bicara. Tanpa ini kolomnya menolak hasil dikte, dan kolom rahasia selalu menolaknya.
    pub fn takes_speech(self) -> Self {
        Self { takes_speech: matches!(self.kind, Kind::Text | Kind::Lines), ..self }
    }

    /// Tinggi kolom banyak baris.
    pub fn rows(self, rows: usize) -> Self {
        Self { rows, ..self }
    }

    /// Menerima teks yang lewat dari batasnya dan menyebut kelebihannya, bukan memotongnya. Pemakainya wajib memeriksa
    /// [`Self::excess`].
    pub fn roomy(self) -> Self {
        Self { is_roomy: true, ..self }
    }

    /// Menampilkan namanya di atas kolom, sebagai ganti contoh di dalamnya.
    pub fn titled(self) -> Self {
        Self { is_titled: true, placeholder: SharedString::default(), ..self }
    }

    /// Jumlah karakter yang lewat dari batasnya.
    pub fn excess(&self) -> usize {
        self.content.chars().count().saturating_sub(self.max_chars)
    }

    /// Isi awal, sebelum kolomnya pernah tampil.
    pub fn holding(mut self, text: &str) -> Self {
        self.content.push_str(text);
        self
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    /// Nomor karakter yang dipilih, awal inklusif dan akhir eksklusif.
    pub fn chosen(&self) -> Range<usize> {
        cosmus_app_core::rules::scalar_range(&self.content, self.selected.clone())
    }

    /// Mengganti seluruh isinya, dengan kursor di awal.
    pub fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.clear(window, cx);
        self.content.push_str(text);
    }

    /// Mengambil isinya dan mengosongkan kolom.
    pub fn take_secret(&mut self, window: &mut Window, cx: &mut Context<Self>) -> SecretString {
        let secret = SecretString::from(self.content.as_str());
        self.clear(window, cx);
        secret
    }

    /// Menyediakan tempat hasil dikte, di kursornya atau menggantikan yang sedang dipilih. `false` bila kolomnya menolak.
    pub fn begin_speech(&mut self, cx: &mut Context<Self>) -> bool {
        self.spoken = self.takes_speech.then(|| self.selected.clone());
        cx.notify();
        self.is_hearing()
    }

    pub fn is_hearing(&self) -> bool {
        self.spoken.is_some()
    }

    /// Seluruh yang terdengar sejauh ini, menggantikan yang ditulis sebelumnya. `false` bila tempatnya sudah tidak ada.
    pub fn hears(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(place) = self.spoken.take() else { return false };
        let touches = self.content[..place.start].chars().next_back().is_some_and(|c| !c.is_whitespace());
        let written = self.replace(place, &format!("{}{text}", if touches { " " } else { "" }));
        self.selected = written.end..written.end;
        (self.is_reversed, self.marked, self.spoken) = (false, None, Some(written));
        window.notify_text_input_changed(&self.focus);
        cx.notify();
        true
    }

    pub fn end_speech(&mut self, cx: &mut Context<Self>) {
        self.spoken = None;
        cx.notify();
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.content.zeroize();
        self.spoken = None;
        self.lost = 0;
        self.selected = 0..0;
        self.is_reversed = false;
        self.marked = None;
        self.layout = None;
        self.scroll.set_offset(point(px(0.), px(0.)));
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn is_secret(&self) -> bool {
        matches!(self.kind, Kind::Pin | Kind::Passphrase)
    }

    fn is_tall(&self) -> bool {
        matches!(self.kind, Kind::Lines | Kind::Reader)
    }

    /// Yang digambar di layar.
    fn shown(&self) -> SharedString {
        if self.is_secret() {
            DOT.repeat(self.content.chars().count()).into()
        } else {
            self.content.to_string().into()
        }
    }

    fn to_shown(&self, offset: usize) -> usize {
        if self.is_secret() { self.content[..offset].chars().count() * DOT.len() } else { offset }
    }

    /// Yang tergambar bisa berupa petunjuk atau isi sebelumnya, jadi hasilnya dibatasi pada isi sekarang.
    fn content_offset(&self, offset: usize) -> usize {
        if !self.is_secret() {
            return self.content.floor_char_boundary(offset);
        }
        let chars = offset / DOT.len();
        self.content.char_indices().nth(chars).map_or(self.content.len(), |(index, _)| index)
    }

    /// Membuang yang tidak boleh masuk ke kolom ini. Di kolom satu baris, baris baru dan tab menjadi spasi, supaya
    /// katanya tidak menyatu.
    fn accepted(&self, text: &str) -> Zeroizing<String> {
        let is_break = |c: char| matches!(c, '\n' | '\r' | '\t');
        if self.kind == Kind::Text && text.contains(is_break) {
            let parts: Vec<_> = text.split(is_break).filter(|part| !part.is_empty()).collect();
            return self.accepted(&parts.join(" "));
        }
        let allowed = |c: &char| match self.kind {
            Kind::Pin => c.is_ascii_digit(),
            Kind::Text | Kind::Passphrase => !c.is_control(),
            Kind::Lines => !c.is_control() || matches!(c, '\n' | '\t'),
            Kind::Reader => false,
        };
        let mut accepted = Zeroizing::new(String::with_capacity(text.len()));
        accepted.extend(text.chars().filter(allowed));
        accepted
    }

    fn replace(&mut self, range: Range<usize>, text: &str) -> Range<usize> {
        if self.kind == Kind::Reader {
            return self.selected.clone();
        }
        self.follows_cursor = true;
        let kept = self.content.chars().count() - self.content[range.clone()].chars().count();
        let text = self.accepted(text);
        let room = self.max_chars + if self.is_roomy { SPARE } else { 0 };
        let room = room.saturating_sub(kept);
        self.lost = text.chars().count().saturating_sub(room);
        let end = text.char_indices().nth(room).map_or(text.len(), |(index, _)| index);
        self.content.replace_range(range.clone(), &text[..end]);
        range.start..range.start + end
    }

    // Gerak dan pilihan

    fn cursor(&self) -> usize {
        if self.is_reversed { self.selected.start } else { self.selected.end }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.is_reversed = false;
        self.follows_cursor = true;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        if self.is_reversed {
            self.selected.start = offset;
        } else {
            self.selected.end = offset;
        }
        if self.selected.end < self.selected.start {
            self.is_reversed = !self.is_reversed;
            self.selected = self.selected.end..self.selected.start;
        }
        self.follows_cursor = true;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn before(&self, offset: usize) -> usize {
        self.content[..offset].grapheme_indices(true).next_back().map_or(0, |(index, _)| index)
    }

    fn after(&self, offset: usize) -> usize {
        self.content[offset..]
            .graphemes(true)
            .next()
            .map_or(self.content.len(), |grapheme| offset + grapheme.len())
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() { self.before(self.cursor()) } else { self.selected.start };
        self.move_to(to, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selected.is_empty() { self.after(self.cursor()) } else { self.selected.end };
        self.move_to(to, window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.before(self.cursor()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.after(self.cursor()), window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx);
    }

    fn line_start(&self) -> usize {
        self.content[..self.cursor()].rfind('\n').map_or(0, |index| index + 1)
    }

    fn line_end(&self) -> usize {
        self.content[self.cursor()..].find('\n').map_or(self.content.len(), |index| self.cursor() + index)
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_start(), window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_end(), window, cx);
    }

    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_start(), window, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_end(), window, cx);
    }

    fn top(&mut self, _: &Top, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn bottom(&mut self, _: &Bottom, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
    }

    /// Tempat kursor bila bergeser sejumlah baris di layar.
    fn row_away(&self, rows: f32) -> usize {
        let Some(laid) = &self.layout else { return self.cursor() };
        let at = laid.position(self.to_shown(self.cursor()));
        // Setengah baris, supaya titiknya jatuh di tengah baris tujuan.
        let y = at.y + laid.line_height * (rows + 0.5);
        self.content_offset(laid.closest(point(at.x, y)))
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.row_away(-1.), window, cx);
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.row_away(1.), window, cx);
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.row_away(-1.), window, cx);
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.row_away(1.), window, cx);
    }

    // Menyunting

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            self.select_to(self.before(self.cursor()), window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        if self.selected.is_empty() {
            self.select_to(self.after(self.cursor()), window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace_text_in_range(None, &text, window, cx);
        }
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.is_secret() && !self.selected.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selected.clone()].to_owned()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        if !self.is_secret() && !self.selected.is_empty() {
            self.copy(&Copy, window, cx);
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn cut_to_limit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((end, _)) = self.content.char_indices().nth(self.max_chars) {
            self.content.truncate(end);
            (self.lost, self.marked) = (0, None);
            self.move_to(end, window, cx);
            window.notify_text_input_changed(&self.focus);
        }
    }

    /// Yang perlu diketahui tentang panjangnya. Kolom rahasia tidak pernah menyebutnya.
    fn length_note(&self, cx: &mut Context<Self>) -> Option<gpui::Div> {
        let (used, most) = (self.content.chars().count(), text::count(self.max_chars));
        let row = div().w_full().flex().flex_wrap().items_center().gap_2();
        if self.is_secret() || self.kind == Kind::Reader {
            return None;
        }
        if self.excess() > 0 {
            let note = format!(
                "{} dari {most} karakter. Kurangi {} lagi.",
                text::count(used),
                text::count(self.excess())
            );
            let cut = widgets::button(
                format!("{}-potong", self.id),
                "Potong sampai batasnya",
                Look::Secondary,
                true,
                cx.listener(|field, _, window, cx| field.cut_to_limit(window, cx)),
            );
            return Some(row.child(widgets::chip("panjang", &Notice::new(Tone::Danger, note))).child(cut));
        }
        if self.lost > 0 {
            let note = format!(
                "Batasnya {most} karakter, jadi {} karakter terakhir tidak ikut.",
                text::count(self.lost)
            );
            return Some(row.child(widgets::chip("panjang", &Notice::new(Tone::Attention, note))));
        }
        let is_near = self.is_roomy && used * 5 >= self.max_chars * 4;
        is_near.then(|| {
            row.child(widgets::muted("panjang", format!("{} dari {most} karakter", text::count(used))))
        })
    }

    fn submit(&mut self, _: &Submit, window: &mut Window, cx: &mut Context<Self>) {
        match self.kind {
            Kind::Lines => self.replace_text_in_range(None, "\n", window, cx),
            Kind::Reader => {}
            Kind::Text | Kind::Pin | Kind::Passphrase => cx.emit(Submitted),
        }
    }

    // Tetikus

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let (Some(bounds), Some(laid)) = (self.bounds.as_ref(), self.layout.as_ref()) else { return 0 };
        let mut inside = position - bounds.origin;
        if !self.is_tall() {
            // Satu baris saja, jadi hanya letak mendatarnya yang berarti.
            inside.y = px(0.);
        }
        self.content_offset(laid.closest(inside))
    }

    fn on_mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.is_selecting = true;
        let index = self.index_at(event.position);
        if event.modifiers.shift {
            self.select_to(index, window, cx);
        } else {
            self.move_to(index, window, cx);
        }
    }

    fn on_mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.is_selecting = false;
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_selecting {
            self.select_to(self.index_at(event.position), window, cx);
        }
    }

    // OS menghitung posisi dalam UTF-16.

    fn utf8_offset(&self, offset: usize) -> usize {
        let mut units = 0;
        for (index, c) in self.content.char_indices() {
            if units >= offset {
                return index;
            }
            units += c.len_utf16();
        }
        self.content.len()
    }

    fn to_utf16(&self, offset: usize) -> usize {
        self.content[..offset].encode_utf16().count()
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.utf8_offset(range.start)..self.utf8_offset(range.end)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.to_utf16(range.start)..self.to_utf16(range.end)
    }

    fn target(&self, range: Option<&Range<usize>>) -> Range<usize> {
        range
            .map(|range| self.range_from_utf16(range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selected.clone())
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        if self.is_secret() {
            return None;
        }
        let range = self.range_from_utf16(&range);
        actual.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selected), reversed: self.is_reversed })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.range_from_utf16(&range);
        self.is_reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.to_utf16(self.content.len()))
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let written = self.replace(self.target(range.as_ref()), text);
        self.spoken = None;
        self.selected = written.end..written.end;
        self.is_reversed = false;
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let written = self.replace(self.target(range.as_ref()), text);
        self.spoken = None;
        self.marked = (!written.is_empty()).then(|| written.clone());
        let start = self.to_utf16(written.start);
        self.selected = selected.map_or(written.end..written.end, |selected| {
            let clamp = |offset: usize| self.utf8_offset(start + offset).min(written.end);
            clamp(selected.start)..clamp(selected.end)
        });
        self.is_reversed = false;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let laid = self.layout.as_ref()?;
        let range = self.range_from_utf16(&range);
        let at = |offset| bounds.origin + laid.position(self.to_shown(offset));
        let (start, end) = (at(range.start), at(range.end));
        let right = if end.y == start.y { end.x } else { bounds.right() };
        Some(Bounds::from_corners(start, point(right, start.y + laid.line_height)))
    }

    fn character_index_for_point(
        &mut self,
        position: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.bounds?.contains(&position).then(|| self.to_utf16(self.index_at(position)))
    }
}

impl Render for TextField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let role = match self.kind {
            Kind::Text => Role::TextInput,
            Kind::Pin | Kind::Passphrase => Role::PasswordInput,
            Kind::Lines => Role::MultilineTextInput,
            Kind::Reader => Role::Document,
        };
        let field = div()
            .id(self.id)
            .debug_selector(|| self.id.into())
            .key_context(if self.is_tall() { "Kolom Baris" } else { "Kolom" })
            .track_focus(&self.focus)
            .role(role)
            .aria_label(self.label.clone())
            .aria_placeholder(self.placeholder.clone())
            .when(!self.is_secret(), |field| field.aria_value(self.content.to_string()))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .when(self.is_tall(), |field| {
                field
                    .on_action(cx.listener(Self::up))
                    .on_action(cx.listener(Self::down))
                    .on_action(cx.listener(Self::select_up))
                    .on_action(cx.listener(Self::select_down))
                    .on_action(cx.listener(Self::top))
                    .on_action(cx.listener(Self::bottom))
            })
            .when(self.kind != Kind::Reader, |field| {
                field
                    .on_action(cx.listener(Self::backspace))
                    .on_action(cx.listener(Self::delete))
                    .on_action(cx.listener(Self::paste))
                    .on_action(cx.listener(Self::cut))
            })
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .cursor(CursorStyle::IBeam)
            .w_full()
            .px_3()
            .rounded(px(theme::RADIUS_BUTTON))
            .bg(theme::now().background)
            .border_1()
            .border_color(theme::now().input)
            .text_size(px(15.))
            .line_height(px(LINE))
            .focus(widgets::ring);
        let lines = Lines { field: cx.entity() };
        let field = if self.is_tall() {
            let height = LINE * self.rows as f32 + 2. * INSET + 2.;
            field.h(px(height)).py(px(INSET)).overflow_y_scroll().track_scroll(&self.scroll).child(lines)
        } else {
            let beacon = widgets::beacon(self.focus.clone());
            field.h(px(40.)).flex().items_center().overflow_hidden().child(lines).child(beacon)
        };
        let title = self.is_titled.then(|| widgets::muted("nama-kolom", self.label.clone()).mb_1());
        let column = div().id(SharedString::from(format!("{}-kolom", self.id)));
        column.w_full().flex().flex_col().gap_1().children(title).child(field).children(self.length_note(cx))
    }
}

/// Teks beserta kursor dan pilihannya.
struct Lines {
    field: Entity<TextField>,
}

struct Prepared {
    laid: Laid,
    marks: Vec<PaintQuad>,
    is_cursor: bool,
}

/// Membagi isi kolom menjadi baris selebar `width`.
fn lay(field: &TextField, width: Pixels, window: &Window) -> Laid {
    let style = window.text_style();
    let line_height = window.line_height();
    let (text, color) = if field.content.is_empty() {
        (field.placeholder.clone(), theme::now().muted_foreground.into())
    } else {
        (field.shown(), style.color)
    };
    let run = |len, underline| TextRun {
        len,
        font: style.font(),
        color,
        background_color: None,
        underline,
        strikethrough: None,
    };
    let runs = match &field.marked {
        Some(marked) => {
            let (start, end) = (field.to_shown(marked.start), field.to_shown(marked.end));
            let line = UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false };
            [run(start, None), run(end - start, Some(line)), run(text.len() - end, None)]
                .into_iter()
                .filter(|run| run.len > 0)
                .collect()
        }
        None => vec![run(text.len(), None)],
    };
    let font_size = style.font_size.to_pixels(window.rem_size());
    let wrap = field.is_tall().then_some(width);
    // Teks yang gagal disusun tidak menghentikan aplikasi. Isinya tetap ada di kolom.
    let lines = window.text_system().shape_text(text, font_size, &runs, wrap, None).unwrap_or_default();
    Laid { lines: lines.into_vec(), line_height }
}

impl Element for Lines {
    type RequestLayoutState = ();
    type PrepaintState = Prepared;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        if !self.field.read(cx).is_tall() {
            style.size.height = window.line_height().into();
            return (window.request_layout(style, [], cx), ());
        }
        let field = self.field.clone();
        let id = window.request_measured_layout(style, move |known, available, window, cx| {
            let width = known.width.unwrap_or(match available.width {
                AvailableSpace::Definite(width) => width,
                AvailableSpace::MinContent | AvailableSpace::MaxContent => px(0.),
            });
            size(width, lay(field.read(cx), width, window).height())
        });
        (id, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Prepared {
        let field = self.field.read(cx);
        if field.is_tall() && field.focus.is_focused(window) {
            window.request_autoscroll(field.scroll.bounds());
        }
        let laid = lay(field, bounds.size.width, window);
        let at = |offset| bounds.origin + laid.position(field.to_shown(offset));
        let is_cursor = field.selected.is_empty();
        let cursor = at(field.cursor());
        let color = theme::now().focus;
        let marks = if is_cursor {
            vec![fill(Bounds::new(cursor, size(px(2.), laid.line_height)), color)]
        } else {
            let (start, end) = (at(field.selected.start), at(field.selected.end));
            let shade = gpui::Rgba { a: 0.25, ..color };
            let mut marks = Vec::new();
            let mut row = start;
            while row.y < end.y {
                let right = point(bounds.right(), row.y + laid.line_height);
                marks.push(fill(Bounds::from_corners(row, right), shade));
                row = point(bounds.left(), row.y + laid.line_height);
            }
            marks.push(fill(Bounds::from_corners(row, point(end.x, row.y + laid.line_height)), shade));
            marks
        };
        if field.follows_cursor {
            let seen = field.scroll.bounds();
            if field.is_tall() && seen.size.height > px(0.) {
                let (top, bottom) = (seen.top() + px(INSET), seen.bottom() - px(INSET));
                let hidden = if cursor.y < top {
                    top - cursor.y
                } else {
                    (bottom - cursor.y - laid.line_height).min(px(0.))
                };
                if hidden != px(0.) {
                    field.scroll.set_offset(field.scroll.offset() + point(px(0.), hidden));
                    window.refresh();
                }
            }
            self.field.update(cx, |field, _| field.follows_cursor = false);
        }
        Prepared { laid, marks, is_cursor }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        (): &mut (),
        Prepared { laid, marks, is_cursor }: &mut Prepared,
        window: &mut Window,
        cx: &mut App,
    ) {
        let (focus, kind) = self.field.read_with(cx, |field, _| (field.focus.clone(), field.kind));
        if kind != Kind::Reader {
            window.handle_input(&focus, ElementInputHandler::new(bounds, self.field.clone()), cx);
        }
        let is_focused = focus.is_focused(window);
        // Pilihan di bacaan tetap terlihat saat fokus pindah ke tombol yang memakainya.
        if !*is_cursor && (is_focused || kind == Kind::Reader) {
            marks.iter().for_each(|mark| window.paint_quad(mark.clone()));
        }
        let mut top = bounds.origin;
        for line in &laid.lines {
            let _ = line.paint(top, laid.line_height, TextAlign::Left, None, window, cx);
            top.y += line.size(laid.line_height).height;
        }
        if *is_cursor && is_focused {
            marks.iter().for_each(|mark| window.paint_quad(mark.clone()));
        }
        let laid = Laid { lines: std::mem::take(&mut laid.lines), line_height: laid.line_height };
        self.field.update(cx, |field, _| {
            field.layout = Some(laid);
            field.bounds = Some(bounds);
        });
    }
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use super::*;

    /// Lewat jalur ini metode input dan layanan OS membaca isi kolom.
    #[gpui::test]
    fn the_system_cannot_read_a_pin(cx: &mut TestAppContext) {
        let shown = || Some("9182".to_owned());
        for (kind, expected) in
            [(Kind::Text, shown()), (Kind::Lines, shown()), (Kind::Pin, None), (Kind::Passphrase, None)]
        {
            let window = cx.add_window(|_, cx| TextField::new("uji", kind, "", "", 64, cx));
            let read = window.update(cx, |field, window, cx| {
                field.replace_text_in_range(None, "9182", window, cx);
                assert_eq!(field.text(), "9182");
                field.text_for_range(0..4, &mut None, window, cx)
            });
            assert_eq!(read.unwrap(), expected);
        }
    }

    fn open(kind: Kind, cx: &mut TestAppContext) -> (Entity<TextField>, &mut gpui::VisualTestContext) {
        cx.update(bind_keys);
        let (field, cx) = cx.add_window_view(|_, cx| TextField::new("uji", kind, "Uji", "", 100, cx).rows(3));
        field.update_in(cx, |field, window, cx| field.focus.focus(window, cx));
        cx.run_until_parked();
        (field, cx)
    }

    fn text(field: &Entity<TextField>, cx: &mut gpui::VisualTestContext) -> String {
        field.read_with(cx, |field, _| field.text().to_owned())
    }

    #[gpui::test]
    fn lines_grow_with_enter_and_arrows_move_between_them(cx: &mut TestAppContext) {
        let (field, cx) = open(Kind::Lines, cx);
        cx.simulate_input("satu");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("dua");
        cx.simulate_keystrokes("enter");
        cx.simulate_input("tiga");
        assert_eq!(text(&field, cx), "satu\ndua\ntiga");
        cx.simulate_keystrokes("up home");
        cx.simulate_input(">");
        cx.simulate_keystrokes("up up up home");
        cx.simulate_input("-");
        cx.simulate_keystrokes("down down down end");
        cx.simulate_input("!");
        assert_eq!(text(&field, cx), "-satu\n>dua\ntiga!");
        cx.simulate_keystrokes("shift-up");
        assert!(
            field.read_with(cx, |field, _| field.chosen().len()) >= 4,
            "satu baris ke atas ikut terpilih"
        );
    }

    /// Kursor yang berhenti di lipatan baris harus tetap bisa turun.
    #[gpui::test]
    fn arrows_pass_every_folded_row(cx: &mut TestAppContext) {
        let (field, cx) = open(Kind::Lines, cx);
        cx.simulate_resize(size(px(120.), px(300.)));
        cx.simulate_input(&"kata ".repeat(20));
        cx.run_until_parked();
        let rows = field.read_with(cx, |field, _| {
            let laid = field.layout.as_ref().unwrap();
            (f32::from(laid.height()) / f32::from(laid.line_height)).round() as usize
        });
        assert!(rows > 3, "teksnya harus terlipat, bukan {rows} baris");
        cx.simulate_keystrokes(shortcut!("up"));
        for _ in 1..rows {
            let before = field.read_with(cx, |field, _| field.cursor());
            cx.simulate_keystrokes("down");
            assert!(field.read_with(cx, |field, _| field.cursor()) > before, "macet di {before}");
        }
        let (cursor, end) = field.read_with(cx, |field, _| (field.cursor(), field.text().len()));
        assert!(end - cursor <= 20, "baris terakhir tidak tercapai: {cursor} dari {end}");
        let offset = field.read_with(cx, |field, _| field.scroll.offset());
        assert!(offset.y < px(0.), "kursor yang turun ikut menggulir");
    }

    #[gpui::test]
    fn pasted_lines_lose_control_characters_and_stop_at_the_limit(cx: &mut TestAppContext) {
        let (field, cx) = open(Kind::Lines, cx);
        cx.write_to_clipboard(ClipboardItem::new_string("a\r\nb\u{7}\tc".into()));
        cx.simulate_keystrokes(shortcut!("v"));
        assert_eq!(text(&field, cx), "a\nb\tc");
        cx.simulate_input(&"x".repeat(200));
        assert_eq!(text(&field, cx).chars().count(), 100);
    }

    #[gpui::test]
    fn a_pasted_text_never_loses_its_end_or_joins_its_words_silently(cx: &mut TestAppContext) {
        let paste = |text: &str, cx: &mut gpui::VisualTestContext| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.into()));
            cx.simulate_keystrokes(shortcut!("a"));
            cx.simulate_keystrokes(shortcut!("v"));
            cx.run_until_parked();
        };
        let note = |field: &Entity<TextField>, cx: &mut gpui::VisualTestContext| {
            field.read_with(cx, |field, _| (field.excess(), field.lost))
        };
        // Satu baris: barisnya menjadi spasi, dan yang tidak muat disebut.
        let (field, cx) = open(Kind::Text, cx);
        paste("Laporan\r\nmingguan\n", cx);
        assert_eq!(text(&field, cx), "Laporan mingguan");
        paste(&"é".repeat(130), cx);
        assert_eq!((text(&field, cx).chars().count(), note(&field, cx)), (100, (0, 30)));
        cx.simulate_keystrokes("backspace");
        assert_eq!(note(&field, cx), (0, 0), "pesannya hilang begitu muat lagi");
    }

    /// Kolom yang isinya dikirim ke aplikasi lain tidak memotong apa pun sendiri.
    #[gpui::test]
    fn a_roomy_field_keeps_what_is_too_long_until_the_person_cuts_it(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (field, cx) = cx
            .add_window_view(|_, cx| TextField::new("uji", Kind::Lines, "Uji", "", 100, cx).rows(3).roomy());
        field.update_in(cx, |field, window, cx| field.focus.focus(window, cx));
        let long = format!("{}\n👩‍👩‍👧 akhir", "x".repeat(110));
        cx.write_to_clipboard(ClipboardItem::new_string(long.clone()));
        cx.simulate_keystrokes(shortcut!("v"));
        cx.run_until_parked();
        assert_eq!(text(&field, cx), long);
        assert_eq!(field.read_with(cx, |field, _| field.excess()), long.chars().count() - 100);
        let place = cx.debug_bounds("uji-potong").expect("tombol potong").center();
        cx.simulate_click(place, gpui::Modifiers::default());
        assert_eq!(text(&field, cx), "x".repeat(100));
        assert!(cx.debug_bounds("uji-potong").is_none());
    }

    #[gpui::test]
    fn a_reader_can_be_selected_but_never_changed(cx: &mut TestAppContext) {
        let (field, cx) = open(Kind::Reader, cx);
        field.update_in(cx, |field, window, cx| field.set_text("é satu\ndua", window, cx));
        cx.run_until_parked();
        cx.write_to_clipboard(ClipboardItem::new_string("tempel".into()));
        cx.simulate_input("ketik");
        for keys in ["backspace", "delete", "enter", shortcut!("v"), shortcut!("x")] {
            cx.simulate_keystrokes(shortcut!("a"));
            cx.simulate_keystrokes(keys);
        }
        field.update_in(cx, |field, window, cx| field.replace_text_in_range(None, "OS", window, cx));
        assert_eq!(text(&field, cx), "é satu\ndua");

        cx.simulate_keystrokes(shortcut!("up"));
        cx.simulate_keystrokes("right right shift-right shift-right");
        assert_eq!(
            field.read_with(cx, |field, _| field.chosen()),
            2..4,
            "dihitung dalam karakter, bukan byte"
        );
        cx.simulate_keystrokes(shortcut!("c"));
        assert_eq!(cx.read_from_clipboard().and_then(|item| item.text()).as_deref(), Some("sa"));
    }

    /// T162: hanya kolom perintah yang bisa diisi dengan bicara. Kolom rahasia menolaknya, juga bila ditandai keliru.
    #[gpui::test]
    fn only_a_field_for_commands_is_filled_by_speech(cx: &mut TestAppContext) {
        let kinds = [Kind::Text, Kind::Lines, Kind::Pin, Kind::Passphrase, Kind::Reader];
        for (kind, is_flagged) in kinds.into_iter().flat_map(|kind| [(kind, true), (kind, false)]) {
            let window = cx.add_window(|_, cx| {
                let field = TextField::new("uji", kind, "", "", 64, cx);
                if is_flagged { field.takes_speech() } else { field }
            });
            let heard = window.update(cx, |field, window, cx| {
                let begins = field.begin_speech(cx);
                assert_eq!((field.hears("9182", window, cx), field.is_hearing()), (begins, begins));
                (begins, field.text().to_owned())
            });
            let takes = is_flagged && matches!(kind, Kind::Text | Kind::Lines);
            assert_eq!(heard.unwrap(), (takes, if takes { "9182" } else { "" }.to_owned()), "{kind:?}");
        }
    }

    /// Yang terdengar menggantikan yang terdengar sebelumnya, dan tulisan di sekitarnya tidak tersentuh.
    #[gpui::test]
    fn what_is_heard_goes_where_the_cursor_was(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (field, cx) =
            cx.add_window_view(|_, cx| TextField::new("uji", Kind::Lines, "Uji", "", 40, cx).takes_speech());
        field.update_in(cx, |field, window, cx| field.focus.focus(window, cx));
        cx.run_until_parked();
        let begin = |cx: &mut gpui::VisualTestContext| {
            assert!(field.update_in(cx, |field, _, cx| field.begin_speech(cx)));
        };
        let hears = |said: &str, cx: &mut gpui::VisualTestContext| {
            field.update_in(cx, |field, window, cx| field.hears(said, window, cx))
        };
        cx.simulate_input("awal akhir");
        for _ in 0..6 {
            cx.simulate_keystrokes("left");
        }
        begin(cx);
        for (said, whole) in [
            ("rapat", "awal rapat akhir"),
            ("rapat besok", "awal rapat besok akhir"),
            ("lapor", "awal lapor akhir"),
        ] {
            assert!(hears(said, cx));
            assert_eq!(text(&field, cx), whole);
        }

        // Yang diketik orangnya menang, dan yang terdengar sesudahnya tidak masuk lagi.
        cx.simulate_input("!");
        assert!(!field.read_with(cx, |field, _| field.is_hearing()));
        assert!(!hears("kata terlambat", cx));
        assert_eq!(text(&field, cx), "awal lapor! akhir");

        // Yang sedang dipilih digantikan, dan batas panjangnya tetap berlaku.
        cx.simulate_keystrokes(shortcut!("a"));
        begin(cx);
        assert!(hears(&"kata ".repeat(20), cx));
        assert_eq!(text(&field, cx).chars().count(), 40);
        field.update(cx, TextField::end_speech);
        assert!(!hears("lagi", cx));
    }

    /// Mengosongkan, mengganti isi, dan menghapus satu huruf semuanya mengakhiri dikte.
    #[gpui::test]
    fn any_other_change_ends_the_dictation(cx: &mut TestAppContext) {
        cx.update(bind_keys);
        let (field, cx) =
            cx.add_window_view(|_, cx| TextField::new("uji", Kind::Lines, "Uji", "", 40, cx).takes_speech());
        field.update_in(cx, |field, window, cx| field.focus.focus(window, cx));
        cx.run_until_parked();
        type Change = fn(&mut gpui::VisualTestContext, &Entity<TextField>);
        let changes: [(&str, Change); 6] = [
            ("dikosongkan", |cx, field| {
                field.update_in(cx, |field, window, cx| field.clear(window, cx));
            }),
            ("diganti", |cx, field| {
                field.update_in(cx, |field, window, cx| field.set_text("lain", window, cx));
            }),
            ("satu huruf dihapus", |cx, _| cx.simulate_keystrokes("backspace")),
            ("dipotong", |cx, _| {
                cx.simulate_keystrokes(shortcut!("a"));
                cx.simulate_keystrokes(shortcut!("x"));
            }),
            ("ditempel", |cx, _| {
                cx.write_to_clipboard(ClipboardItem::new_string("tempel".into()));
                cx.simulate_keystrokes(shortcut!("v"));
            }),
            ("baris baru", |cx, _| cx.simulate_keystrokes("enter")),
        ];
        for (name, change) in changes {
            field.update_in(cx, |field, window, cx| {
                field.set_text("", window, cx);
                assert!(field.begin_speech(cx));
                assert!(field.hears("satu dua", window, cx));
            });
            change(cx, &field);
            assert!(!field.read_with(cx, |field, _| field.is_hearing()), "{name}");
        }
    }
}
