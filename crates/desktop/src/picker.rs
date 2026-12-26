//! Pilihan yang bisa dicari: tombol dengan pilihan sekarang, dan daftar yang tersaring selama terbuka.

use gpui::{Context, Div, Entity, FocusHandle, Focusable, Role, SharedString, Window, div, prelude::*, px};

use crate::{
    shell::Shell,
    text_field::{Kind, TextField},
    theme,
    widgets::{Control, Look, button, choice_row, muted},
};

/// Baris yang tampil sekaligus. Sisanya ditemukan dengan mengetik.
const SHOWN: usize = 8;
const QUERY_CHARS: usize = 80;

pub(crate) struct Picker {
    pub query: Entity<TextField>,
    pub is_open: bool,
    focus: FocusHandle,
}

pub(crate) struct Item {
    pub id: String,
    pub label: String,
    pub detail: String,
}

/// Yang berbeda di tiap pemakaian [`Picker`].
pub(crate) struct Picking<'a> {
    pub id: &'static str,
    pub label: &'static str,
    /// Tertulis selama belum ada yang dipilih.
    pub empty: &'static str,
    pub chosen: Option<&'a str>,
    pub items: Vec<Item>,
    /// Pilihan di bawah daftar yang tidak ikut tersaring.
    pub last: Option<Control>,
    pub of: fn(&mut Shell) -> Option<&mut Picker>,
}

impl Picker {
    pub fn new(id: &'static str, label: &'static str, cx: &mut Context<Shell>) -> Self {
        Self {
            query: cx.new(|cx| TextField::new(id, Kind::Text, label, label, QUERY_CHARS, cx)),
            is_open: false,
            focus: cx.focus_handle(),
        }
    }

    /// Fokusnya kembali ke tombolnya, supaya urutan Tab tidak mulai lagi dari atas.
    pub fn close(&mut self, window: &mut Window, cx: &mut Context<Shell>) {
        if std::mem::take(&mut self.is_open) {
            self.query.update(cx, |field, cx| field.clear(window, cx));
            self.focus.focus(window, cx);
        }
    }

    fn toggle(&mut self, window: &mut Window, cx: &mut Context<Shell>) {
        if self.is_open {
            self.close(window, cx);
        } else {
            self.is_open = true;
            self.query.focus_handle(cx).focus(window, cx);
        }
    }
}

impl Shell {
    /// `true` bila ada pilihan yang tadinya terbuka.
    pub(crate) fn close_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(desk) = &mut self.desk else { return false };
        let pickers = [&mut desk.crew.role, &mut desk.crew.heir, &mut desk.history.agent];
        let open = pickers.into_iter().find(|picker| picker.is_open);
        open.map(|picker| picker.close(window, cx)).is_some()
    }

    pub(crate) fn pick(
        &self,
        picker: &Picker,
        picking: Picking<'_>,
        choose: impl Fn(&mut Shell, String, &mut Window, &mut Context<Shell>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> Div {
        let Picking { id, label, empty, chosen, items, last, of } = picking;
        let current = items.iter().find(|item| Some(item.id.as_str()) == chosen);
        let current = current.map_or(empty.to_owned(), |item| item.label.clone());
        let toggle = button(
            id,
            SharedString::from(current.clone()),
            Look::Secondary,
            true,
            cx.listener(move |shell, _, window, cx| {
                if let Some(picker) = of(shell) {
                    picker.toggle(window, cx);
                }
                cx.notify();
            }),
        )
        .focused_by(&picker.focus)
        .role(Role::ComboBox)
        .aria_label(format!("{label}: {current}"))
        .aria_expanded(picker.is_open)
        .w_full()
        .justify_between()
        .child(div().text_color(theme::now().muted_foreground).child(if picker.is_open {
            "▴"
        } else {
            "▾"
        }));
        let field = div().w_full().flex().flex_col().gap_2().child(toggle);
        if !picker.is_open {
            return field;
        }
        let wanted = picker.query.read(cx).text().trim().to_lowercase();
        let is_match = |item: &&Item| {
            item.label.to_lowercase().contains(&wanted) || item.detail.to_lowercase().contains(&wanted)
        };
        let found: Vec<_> = items.iter().filter(is_match).collect();
        let left = found.len().saturating_sub(SHOWN);
        let rows = found.iter().take(SHOWN).enumerate().map(|(index, item)| {
            let (choose, wanted) = (choose.clone(), item.id.clone());
            choice_row(
                format!("{id}-{index}"),
                format!("{}, {}", item.label, item.detail),
                Some(item.id.as_str()) == chosen,
                true,
                cx.listener(move |shell, _, window, cx| {
                    if let Some(picker) = of(shell) {
                        picker.close(window, cx);
                    }
                    choose(shell, wanted.clone(), window, cx);
                    cx.notify();
                }),
            )
            .role(Role::ListBoxOption)
            .py_2()
            .child(div().w_full().truncate().text_size(px(14.)).child(item.label.clone()))
            .when(!item.detail.is_empty(), |row| {
                let detail = muted("rincian", item.detail.clone());
                row.child(detail.text_size(px(12.)).line_height(px(16.)).truncate())
            })
        });
        let rows: Vec<_> = rows.collect();
        field.child(
            div()
                .id(SharedString::from(format!("{id}-daftar")))
                .w_full()
                .p_2()
                .flex()
                .flex_col()
                .gap_1()
                .rounded(px(theme::RADIUS_INSET))
                .border_1()
                .border_color(theme::now().border)
                .bg(theme::now().raised)
                .child(picker.query.clone())
                .when(rows.is_empty(), |list| {
                    list.child(muted("tidak-ditemukan", "Tidak ada yang cocok.").px_2().py_1())
                })
                .child(
                    div()
                        .id(SharedString::from(format!("{id}-pilihan")))
                        .role(Role::ListBox)
                        .aria_label(label)
                        .flex()
                        .flex_col()
                        .gap_1()
                        .children(rows),
                )
                .when(left > 0, |list| {
                    let text = format!("{left} lagi. Ketik untuk mempersempit.");
                    list.child(muted("sisa", text).text_size(px(12.)).px_2())
                })
                .children(last),
        )
    }
}
