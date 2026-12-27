//! Halaman Pemakaian: token tiap panggilan model, dipisahkan dari aturan lokal.

use cosmus_app_core::{Board, LedgerEntry, LedgerFilter, Part, cost::about, rules::Route};
use gpui::{AnyElement, Context, Div, FontWeight, Role, Stateful, div, prelude::*, px};

use crate::{
    costs::cost_of,
    shell::Shell,
    text, theme,
    widgets::{Control, Look, button, fact, group, line, mono, muted, panel, title},
};

const PERIODS: [(&str, &str, Option<i64>); 4] = [
    ("waktu-1", "24 jam", Some(1)),
    ("waktu-7", "7 hari", Some(7)),
    ("waktu-30", "30 hari", Some(30)),
    ("waktu-semua", "Semua waktu", None),
];

impl Shell {
    pub(crate) fn usage_page(&self, board: &Board, cx: &mut Context<Self>) -> AnyElement {
        self.scroll
            .body()
            .flex()
            .flex_col()
            .gap_4()
            .child(title("judul", "Pemakaian"))
            .child(muted(
                "tentang",
                "Token hanya dihitung dari laporan model. Biayanya dihitung dari harga yang Anda isi di Pengaturan, \
                 jadi yang menentukan tetap tagihan provider. Aturan lokal dan model lokal tidak berbiaya.",
            ))
            .child(self.usage_filters(board, cx))
            .child(totals(board))
            .child(entries(board))
            .into_any_element()
    }

    fn usage_filters(&self, board: &Board, cx: &mut Context<Self>) -> Div {
        let filter = &board.view.usage;
        let days = self.desk.as_ref().and_then(|desk| desk.days);
        let periods = PERIODS.map(|(id, label, period)| {
            option(
                id.into(),
                label.into(),
                days == period,
                cx.listener(move |shell, _, window, cx| shell.show_days(period, window, cx)),
            )
        });
        let routes = [
            ("rute-semua", "Semua rute", None),
            ("rute-rules", "Aturan lokal", Some(Route::Rules)),
            ("rute-gguf", "Model lokal", Some(Route::Gguf)),
            ("rute-cloud", "Model cloud", Some(Route::Cloud)),
        ];
        let is_known = |route| route != Some(Route::Cloud) || self.offers(Part::Cloud);
        let routes = routes.into_iter().filter(|(_, _, route)| is_known(*route)).map(|(id, label, route)| {
            option(
                id.into(),
                label.into(),
                filter.route == route && filter.model_ref.is_none(),
                cx.listener(move |shell, _, window, cx| shell.show_route(route, window, cx)),
            )
        });
        let models = board.models.iter().enumerate().map(|(index, model)| {
            let wanted = model.model_ref.clone();
            option(
                format!("model-{index}"),
                text::connection(model),
                filter.model_ref.as_ref() == Some(&model.model_ref),
                cx.listener(move |shell, _, window, cx| {
                    let wanted = wanted.clone();
                    shell.look(
                        |view| {
                            view.usage.route = None;
                            view.usage.model_ref = Some(wanted);
                        },
                        window,
                        cx,
                    );
                }),
            )
        });
        let models: Vec<_> = models.collect();
        let project =
            board.projects.iter().find(|project| Some(&project.id) == board.view.project_id.as_ref());
        let project = project.map(|project| {
            let id = project.id.clone();
            let is_chosen = filter.project_id.as_ref() == Some(&project.id);
            option(
                "hanya-proyek".into(),
                format!("Hanya {}", project.name),
                is_chosen,
                cx.listener(move |shell, _, window, cx| {
                    let wanted = (!is_chosen).then(|| id.clone());
                    shell.look(|view| view.usage.project_id = wanted, window, cx);
                }),
            )
            .role(Role::CheckBox)
        });
        let task = filter.task_id.as_ref().map(|id| {
            let known = board.tasks.iter().find(|task| task.id == *id).map(|task| task.title.as_str());
            option(
                "hanya-tugas".into(),
                format!("Hanya tugas {}", known.unwrap_or("yang dipilih")),
                true,
                cx.listener(|shell, _, window, cx| shell.look(|view| view.usage.task_id = None, window, cx)),
            )
            .role(Role::CheckBox)
        });
        let is_filtered = *filter != LedgerFilter::default();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(group("waktu", "Rentang waktu").children(periods))
            .child(group("rute", "Rute dan model").children(routes).children(models))
            .child(group("lingkup", "Lingkup").role(Role::Group).children(project).children(task).when(
                is_filtered,
                |group| {
                    group.child(button(
                        "tanpa-saringan",
                        "Hapus semua saringan",
                        Look::Plain,
                        true,
                        cx.listener(|shell, _, window, cx| {
                            if let Some(desk) = &mut shell.desk {
                                desk.days = None;
                            }
                            shell.look(|view| view.usage = LedgerFilter::default(), window, cx);
                        }),
                    ))
                },
            ))
    }
}

fn option(
    id: String,
    label: String,
    is_chosen: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Control {
    button(id, label, if is_chosen { Look::Chosen } else { Look::Secondary }, true, on_click)
        .h(px(36.))
        .role(Role::RadioButton)
        .aria_toggled(is_chosen.into())
}

fn totals(board: &Board) -> Div {
    let ledger = &board.ledger;
    let shown = |id: &'static str, label: &'static str, value: String| {
        div()
            .flex_1()
            .min_w(px(130.))
            .child(muted(id, label))
            .child(mono("nilai", &value).text_size(px(22.)).line_height(px(30.)))
    };
    let total = |id, label, value: i64| shown(id, label, text::number(value));
    panel()
        .flex()
        .flex_wrap()
        .gap_4()
        .child(div().id("total-masuk").flex_1().child(total("label", "Token masuk", ledger.input)))
        .child(div().id("total-keluar").flex_1().child(total("label", "Token keluar", ledger.output)))
        .child(div().id("total-semua").flex_1().child(total("label", "Jumlah token", ledger.total)))
        .child(div().id("total-biaya").flex_1().child(shown("label", "Biaya cloud", about(ledger.cost))))
        .child(div().id("total-lapor").flex_1().child(total(
            "label",
            "Panggilan dilaporkan",
            ledger.reported,
        )))
        .child(div().id("total-tanpa").flex_1().child(total("label", "Tanpa laporan", ledger.unknown)))
        .child(div().id("total-aturan").flex_1().child(total("label", "Aturan lokal", ledger.local_runs)))
}

fn entries(board: &Board) -> Div {
    let palette = theme::now();
    let cell = |content: String| div().flex_1().min_w_0().truncate().child(content);
    let row = |entry: Stateful<Div>| entry.w_full().py_2().flex().items_center().gap_3();
    let head = ["Waktu", "Tugas", "Agen", "Dikerjakan", "Token", "Biaya"].map(|name| cell(name.to_owned()));
    let rows = board.ledger.entries.iter().enumerate().map(|(index, entry)| {
        let cells = [
            text::when(entry.at_ms),
            if entry.task_title.is_empty() {
                "Tugas yang dihapus".to_owned()
            } else {
                entry.task_title.clone()
            },
            entry.agent_name.clone(),
            made_by(entry, board),
            text::usage(entry.call.as_ref()),
            cost_of(entry.call.as_ref()),
        ];
        row(div().id(("pemakaian", index)))
            .role(Role::ListItem)
            .aria_label(cells.join(", "))
            .border_t_1()
            .border_color(palette.border)
            .text_size(px(14.))
            .children(cells.map(cell))
    });
    let rows: Vec<_> = rows.collect();
    let is_empty = rows.is_empty();
    panel()
        .flex()
        .flex_col()
        .child(
            row(div().id("pemakaian-kolom"))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(palette.muted_foreground)
                .children(head),
        )
        .child(div().id("pemakaian-daftar").role(Role::List).aria_label("Rincian pemakaian").children(rows))
        .when(is_empty, |panel| panel.child(line("tanpa-pemakaian", "Belum ada pemakaian yang cocok.")))
        .when(board.ledger.has_more, |panel| {
            let text = format!(
                "Hanya {} yang terbaru yang ditampilkan. Persempit saringannya.",
                board.view.usage.limit
            );
            panel.child(fact("lebih", "Masih ada yang lain", muted("lebih-bantuan", text)))
        })
}

fn made_by(entry: &LedgerEntry, board: &Board) -> String {
    entry.call.as_ref().map_or_else(|| "Aturan lokal".into(), |call| text::model_of(call, &board.models))
}
