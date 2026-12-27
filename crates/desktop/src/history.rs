//! Halaman Riwayat: semua aktivitas ruang kerja, dengan saringan, halaman, dan laporan yang disanitasi.

use std::path::PathBuf;

use chrono::{DateTime, Datelike, Days, Local, NaiveDate, NaiveTime, TimeZone};
use cosmus_app_core::{
    ActivityFilter, ActivityKind, AppError, OpenedWorkspace, Outcome, Part, StoreError, rules::Ability,
};
use gpui::{AnyElement, Context, Div, Entity, Role, SharedString, Window, div, prelude::*, px};

use crate::{
    feed::Feed,
    picker::{Item, Picker, Picking},
    shell::Shell,
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    widgets::{Control, Look, button, group, heading, muted, panel, title},
};

const DATE_CHARS: usize = 10;

/// Bagian Riwayat dari meja kerja.
pub(crate) struct HistoryDesk {
    span: Span,
    from: Entity<TextField>,
    to: Entity<TextField>,
    pub agent: Picker,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Span {
    Always,
    /// Sekian hari kalender, termasuk hari ini.
    Days(u64),
    /// Dua tanggal yang diketik.
    Dates,
}

const SPANS: [(&str, &str, Span); 5] = [
    ("rentang-1", "Hari ini", Span::Days(1)),
    ("rentang-7", "7 hari", Span::Days(7)),
    ("rentang-30", "30 hari", Span::Days(30)),
    ("rentang-semua", "Semua", Span::Always),
    ("rentang-tanggal", "Pilih tanggal", Span::Dates),
];

impl HistoryDesk {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let mut date =
            |id, label| cx.new(|cx| TextField::new(id, Kind::Text, label, "HH/BB/TTTT", DATE_CHARS, cx));
        Self {
            span: Span::Always,
            from: date("dari-tanggal", "Dari tanggal"),
            to: date("sampai-tanggal", "Sampai tanggal"),
            agent: Picker::new("cari-agen-riwayat", "Cari agen", cx),
        }
    }
}

fn agent_picker(shell: &mut Shell) -> Option<&mut Picker> {
    shell.desk.as_mut().map(|desk| &mut desk.history.agent)
}

/// `26/12/2026`, juga dengan titik atau tanda hubung.
fn date(text: &str) -> Option<NaiveDate> {
    let text = text.trim().replace(['.', '-'], "/");
    NaiveDate::parse_from_str(&text, "%d/%m/%Y").ok().filter(|day| (2000..2200).contains(&day.year()))
}

/// Awal hari di zona waktu perangkat.
fn start_of(day: NaiveDate) -> Option<i64> {
    let midnight = day.and_time(NaiveTime::MIN);
    Local.from_local_datetime(&midnight).earliest().map(|at| at.timestamp_millis())
}

fn today(now_ms: i64) -> NaiveDate {
    DateTime::from_timestamp_millis(now_ms).unwrap_or_default().with_timezone(&Local).date_naive()
}

impl Shell {
    pub(crate) fn change_history(
        &mut self,
        span: Span,
        change: impl FnOnce(&mut ActivityFilter),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(desk) = &mut self.desk {
            desk.history.span = span;
        }
        self.look(
            |view| {
                change(&mut view.history);
                view.history.page = 0;
            },
            window,
            cx,
        );
    }

    fn filter_history(
        &mut self,
        change: impl FnOnce(&mut ActivityFilter),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(span) = self.desk.as_ref().map(|desk| desk.history.span) else { return };
        self.change_history(span, change, window, cx);
    }

    fn show_span(&mut self, span: Span, window: &mut Window, cx: &mut Context<Self>) {
        let from = match span {
            Span::Always => None,
            Span::Days(days) => {
                let first = today(self.feed.app.now_ms()).checked_sub_days(Days::new(days - 1));
                first.and_then(start_of)
            }
            // Berlaku sesudah kedua tanggalnya diketik.
            Span::Dates => {
                if let Some(desk) = &mut self.desk {
                    desk.history.span = span;
                }
                cx.notify();
                return;
            }
        };
        self.change_history(span, |filter| (filter.from_ms, filter.to_ms) = (from, None), window, cx);
    }

    fn apply_dates(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = &self.desk else { return };
        let read = |field: &Entity<TextField>| {
            let text = field.read(cx).text().trim().to_owned();
            if text.is_empty() { Ok(None) } else { date(&text).map(Some).ok_or(()) }
        };
        let (from, to) = match (read(&desk.history.from), read(&desk.history.to)) {
            (Ok(from), Ok(to)) => (from, to),
            _ => return self.refuse_dates("Tulis tanggalnya seperti 26/12/2026.", cx),
        };
        if from.zip(to).is_some_and(|(from, to)| from > to) {
            return self.refuse_dates("Tanggal awalnya sesudah tanggal akhirnya.", cx);
        }
        self.notice = None;
        let from = from.and_then(start_of);
        // Sampai akhir hari yang dipilih.
        let to = to.and_then(|day| day.checked_add_days(Days::new(1))).and_then(start_of);
        self.change_history(Span::Dates, |filter| (filter.from_ms, filter.to_ms) = (from, to), window, cx);
    }

    fn refuse_dates(&mut self, text: &str, cx: &mut Context<Self>) {
        self.notice = Some(Notice::new(Tone::Attention, text));
        cx.notify();
    }

    fn turn_history(&mut self, page: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.scroll.to_top();
        self.look(|view| view.history.page = page, window, cx);
    }

    fn save_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let today = Local::now().format("%Y-%m-%d");
        let folder = std::env::home_dir().unwrap_or_default();
        let answer = cx.prompt_for_new_path(&folder, Some(&format!("riwayat-cosmus-{today}.csv")));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |shell, window, cx| match answer {
                Ok(Ok(Some(path))) => shell.write_history(path, window, cx),
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(_)) => shell.no_dialog(cx),
            });
        })
        .detach();
    }

    fn write_history(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Some(filter) = self.board().map(|board| board.view.history.clone()) else { return };
        let work = move |feed: &Feed| {
            let csv = feed.app.history_report(&filter, |entry| {
                (text::audit_action(&entry.action).to_owned(), text::activity_end(entry).text)
            })?;
            std::fs::write(path, csv).map_err(|error| AppError::from(StoreError::from(error)))
        };
        let then = |shell: &mut Self, result: Result<(), AppError>, _: &mut Window, _: &mut Context<Self>| {
            shell.notice = Some(match result {
                Ok(()) => Notice::new(Tone::Good, "Laporan riwayat tersimpan."),
                Err(error) => text::app_error(&error),
            });
        };
        self.run("Menyimpan laporan…", work, then, window, cx);
    }

    // Gambar

    pub(crate) fn history_page(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> AnyElement {
        let history = &opened.board.history;
        let rows = history.entries.iter().map(|entry| self.activity_row("riwayat", entry, cx));
        let rows: Vec<_> = rows.collect();
        let is_filtered = opened.board.view.history != ActivityFilter::default();
        let empty = if is_filtered {
            "Tidak ada aktivitas yang cocok dengan saringan ini."
        } else {
            "Belum ada aktivitas di ruang kerja ini."
        };
        let count = if history.total == 0 {
            "Tidak ada aktivitas".to_owned()
        } else {
            let (page, pages) = (history.page + 1, history.pages);
            format!("{} aktivitas · halaman {page} dari {pages}", text::count(history.total))
        };
        let (page, is_ready) = (history.page, !self.is_busy());
        let turn = |id: &'static str, label: &'static str, to: Option<usize>, cx: &mut Context<Self>| {
            let target = to.unwrap_or_default();
            button(
                id,
                label,
                Look::Secondary,
                to.is_some() && is_ready,
                cx.listener(move |shell, _, window, cx| shell.turn_history(target, window, cx)),
            )
            .h(px(36.))
        };
        let next = (page + 1 < history.pages).then_some(page + 1);
        self.scroll
            .body()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(title("judul", "Riwayat").flex_1())
                    .when(self.may(Ability::ExportHistory), |head| {
                        head.child(button(
                            "ekspor-riwayat",
                            "Simpan laporan CSV",
                            Look::Secondary,
                            is_ready && history.total > 0,
                            cx.listener(|shell, _, window, cx| shell.save_history(window, cx)),
                        ))
                    }),
            )
            .child(muted(
                "tentang",
                "Disimpan 90 hari di perangkat ini. Laporan CSV tidak memuat judul tugas, nama anggota, atau isi \
                 pekerjaan.",
            ))
            .child(self.history_filters(opened, cx))
            .child(
                panel()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(heading("riwayat-jumlah", count).text_size(px(14.)))
                    .when(rows.is_empty(), |panel| panel.child(muted("riwayat-kosong", empty)))
                    .child(
                        div()
                            .id("riwayat-daftar")
                            .role(Role::List)
                            .aria_label("Riwayat aktivitas")
                            .flex()
                            .flex_col()
                            .children(rows),
                    )
                    .when(history.pages > 1, |panel| {
                        panel.child(
                            div()
                                .pt_2()
                                .flex()
                                .justify_between()
                                .gap_3()
                                .child(turn("halaman-baru", "Lebih baru", page.checked_sub(1), cx))
                                .child(turn("halaman-lama", "Lebih lama", next, cx)),
                        )
                    }),
            )
            .into_any_element()
    }

    fn history_filters(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Div {
        let filter = &opened.board.view.history;
        let Some(desk) = self.desk.as_ref().map(|desk| &desk.history) else { return div() };
        let spans = SPANS.map(|(id, label, span)| {
            let show = cx.listener(move |shell, _, window, cx| shell.show_span(span, window, cx));
            option(id.into(), label, desk.span == span, show)
        });
        let is_offered = |kind: &ActivityKind| *kind != ActivityKind::Automation || self.offers(Part::Apps);
        let label = |kind| match kind {
            ActivityKind::Messages if !self.offers(Part::Telegram) => "Kotak masuk",
            kind => text::activity_kind(kind),
        };
        let kinds = ActivityKind::ALL.into_iter().filter(is_offered).map(Some);
        let kinds = [None].into_iter().chain(kinds).enumerate().map(|(index, kind)| {
            option(
                format!("jenis-{index}"),
                kind.map_or("Semua jenis", label),
                filter.kind == kind,
                cx.listener(move |shell, _, window, cx| {
                    shell.filter_history(|filter| filter.kind = kind, window, cx);
                }),
            )
        });
        let kinds: Vec<_> = kinds.collect();
        let outcomes = [
            ("hasil-semua", "Semua hasil", None),
            ("hasil-berhasil", "Berhasil", Some(Outcome::Allowed)),
            ("hasil-ditolak", "Ditolak", Some(Outcome::Denied)),
            ("hasil-gagal", "Gagal", Some(Outcome::Failed)),
        ];
        let outcomes = outcomes.map(|(id, label, outcome)| {
            option(
                id.into(),
                label,
                filter.outcome == outcome,
                cx.listener(move |shell, _, window, cx| {
                    shell.filter_history(|filter| filter.outcome = outcome, window, cx);
                }),
            )
        });
        const EVERYONE: &str = "";
        let everyone = Item { id: EVERYONE.into(), label: "Semua agen".into(), detail: String::new() };
        let agents = opened.office.agents.iter().map(|agent| Item {
            id: agent.id.clone(),
            label: agent.name.clone(),
            detail: agent.role_name.clone(),
        });
        let picking = Picking {
            id: "agen-riwayat",
            label: "Agen",
            empty: "Agen yang sudah keluar",
            chosen: Some(filter.agent_id.as_deref().unwrap_or(EVERYONE)),
            items: [everyone].into_iter().chain(agents).collect(),
            last: None,
            of: agent_picker,
        };
        let choose = |shell: &mut Self, id: String, window: &mut Window, cx: &mut Context<Self>| {
            let wanted = (id != EVERYONE).then_some(id);
            shell.filter_history(|filter| filter.agent_id = wanted, window, cx);
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(group("rentang", "Rentang tanggal").children(spans))
            .when(desk.span == Span::Dates, |filters| {
                filters.child(
                    div()
                        .flex()
                        .flex_wrap()
                        .items_center()
                        .gap_2()
                        .child(div().w(px(160.)).child(desk.from.clone()))
                        .child(muted("sampai", "sampai"))
                        .child(div().w(px(160.)).child(desk.to.clone()))
                        .child(button(
                            "pakai-tanggal",
                            "Terapkan",
                            Look::Secondary,
                            true,
                            cx.listener(|shell, _, window, cx| shell.apply_dates(window, cx)),
                        )),
                )
            })
            .child(group("jenis-aktivitas", "Jenis aktivitas").children(kinds))
            .child(group("hasil-aktivitas", "Status").children(outcomes))
            .child(div().max_w(px(360.)).child(self.pick(&desk.agent, picking, choose, cx)))
    }
}

fn option(
    id: String,
    label: impl Into<SharedString>,
    is_chosen: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Control {
    button(id, label, if is_chosen { Look::Chosen } else { Look::Secondary }, true, on_click)
        .h(px(36.))
        .role(Role::RadioButton)
        .aria_toggled(is_chosen.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_are_read_the_way_they_are_written_here() {
        let expected = NaiveDate::from_ymd_opt(2026, 12, 26);
        for text in ["26/12/2026", " 26-12-2026 ", "26.12.2026"] {
            assert_eq!(date(text), expected, "{text}");
        }
        for text in ["12/26/2026", "26/12/26", "31/02/2027", "besok", ""] {
            assert_eq!(date(text), None, "{text}");
        }
        let day = expected.unwrap();
        let next = day.checked_add_days(Days::new(1)).unwrap();
        assert_eq!(start_of(next).unwrap() - start_of(day).unwrap(), 86_400_000);
    }
}
