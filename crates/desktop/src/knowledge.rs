//! Halaman Pengetahuan: dokumen proyek, pencarian, dan pemilihan cuplikan.

use cosmus_app_core::{AppService, Board, Reading, rules::Ability, shown};
use gpui::{AnyElement, Context, Div, Role, div, prelude::*};

use crate::{
    desk::Desk,
    preferences::switch,
    removal::Target,
    shell::{Page, Shell},
    text,
    widgets::{Look, button, choice_row, columns, group, heading, line, muted, panel, title},
};

impl Shell {
    pub(crate) fn knowledge_page(&self, board: &Board, cx: &mut Context<Self>) -> AnyElement {
        let Some(desk) = &self.desk else {
            return self.scroll.body().into_any_element();
        };
        let page = self.scroll.body().flex().flex_col().gap_4().child(title("judul", "Pengetahuan"));
        let project =
            board.projects.iter().find(|project| Some(&project.id) == board.view.project_id.as_ref());
        let Some(project) = project else {
            return page
                .child(
                    panel()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child(muted(
                            "tanpa-proyek",
                            "Dokumen tersimpan di dalam proyek. Buat proyeknya dulu.",
                        ))
                        .child(div().flex().child(button(
                            "ke-tugas",
                            "Buka halaman Tugas",
                            Look::Primary,
                            true,
                            cx.listener(|shell, _, window, cx| shell.turn_to(Page::Tasks, window, cx)),
                        ))),
                )
                .into_any_element();
        };
        let recalls = if board.recalls {
            "Tugas yang dimulai tanpa cuplikan merujuknya sendiri."
        } else {
            "Model hanya menerima cuplikan yang Anda pilih."
        };
        let about = format!(
            "Dokumen di proyek {}. Isinya hanya data. Hasil yang Anda setujui tersimpan di sini. {recalls}",
            project.name
        );
        let (is_on, may) = (board.recalls, self.busy.is_none() && self.may(Ability::ChangeWork));
        let recalling = switch(
            "rujuk-hasil",
            "Rujuk hasil yang sudah disetujui",
            "Paling banyak tiga cuplikan yang membahas hal yang sama. Yang disertakan tampil di tugasnya dan di pratinjau \
             cloud. Berlaku untuk semua proyek di ruang kerja ini.",
            is_on,
            may,
            cx.listener(move |shell, _, window, cx| {
                let work = move |app: &AppService| app.set_recalls(!is_on);
                shell.act("Menyimpan…", work, |_, (), _, _| {}, window, cx);
            }),
        );
        let main = match &board.reading {
            Some(reading) => self.reader(desk, reading, cx),
            None => panel().child(muted("tanpa-bacaan", "Pilih dokumen untuk membacanya.")),
        };
        page.child(muted("tentang", about))
            .child(panel().child(recalling))
            .child(columns(self.width, self.shelf(desk, board, cx), main))
            .into_any_element()
    }

    fn shelf(&self, desk: &Desk, board: &Board, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let current = board.reading.as_ref();
        let shelf = div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                button(
                    "impor",
                    "Impor dokumen",
                    Look::Primary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.import(window, cx)),
                )
                .w_full(),
            )
            .child(muted("impor-bantuan", "PDF, Word, Excel, Markdown, atau teks. Dibaca di perangkat ini."))
            .child(desk.query.clone());
        if !board.view.query.trim().is_empty() {
            let hits = board.hits.iter().enumerate().map(|(index, hit)| {
                let wanted = hit.clone();
                let snippet = shown(&hit.snippet).split_whitespace().collect::<Vec<_>>().join(" ");
                choice_row(
                    format!("temuan-{index}"),
                    format!("{}: {snippet}", hit.title),
                    false,
                    true,
                    cx.listener(move |shell, _, window, cx| shell.read_hit(&wanted, window, cx)),
                )
                .child(div().truncate().child(hit.title.clone()))
                .child(muted("isi", snippet))
            });
            let hits: Vec<_> = hits.collect();
            return shelf
                .child(
                    div()
                        .flex()
                        .items_center()
                        .child(div().flex_1().child(muted("jumlah", format!("{} temuan", hits.len()))))
                        .child(button(
                            "hapus-cari",
                            "Hapus pencarian",
                            Look::Plain,
                            true,
                            cx.listener(|shell, _, window, cx| shell.clear_search(window, cx)),
                        )),
                )
                .when(hits.is_empty(), |shelf| {
                    shelf.child(muted(
                        "tanpa-temuan",
                        "Pencarian mencocokkan awal kata di versi terbaru, misalnya \"Rp20\" untuk Rp20.000.",
                    ))
                })
                .children(hits);
        }
        let documents = board.documents.iter().enumerate().map(|(index, document)| {
            let id = document.id.clone();
            let about = format!(
                "{}Versi {} · {} karakter",
                if document.is_learned { "Dari hasil tugas · " } else { "" },
                document.latest.number,
                text::number(document.latest.chars as i64)
            );
            choice_row(
                format!("dokumen-{index}"),
                format!("{}, {about}", document.title),
                current.is_some_and(|reading| reading.document_id == document.id),
                true,
                cx.listener(move |shell, _, window, cx| {
                    shell.read_document(&id, window, cx);
                }),
            )
            .child(div().truncate().child(document.title.clone()))
            .child(muted("tentang", about))
        });
        let documents: Vec<_> = documents.collect();
        shelf
            .when(documents.is_empty(), |shelf| {
                shelf.child(muted("tanpa-dokumen", "Belum ada dokumen di proyek ini."))
            })
            .children(documents)
    }

    fn reader(&self, desk: &Desk, reading: &Reading, cx: &mut Context<Self>) -> Div {
        let versions = reading.versions.iter().map(|version| {
            let id = version.id.clone();
            let is_chosen = version.id == reading.version.id;
            button(
                format!("versi-{}", version.number),
                format!("Versi {}", version.number),
                if is_chosen { Look::Chosen } else { Look::Secondary },
                true,
                cx.listener(move |shell, _, window, cx| shell.read(id.clone(), 0, window, cx)),
            )
            .role(Role::RadioButton)
            .aria_toggled(is_chosen.into())
        });
        let versions: Vec<_> = versions.collect();
        let shown_chars = reading.text.chars().count();
        let (start, end) = (reading.start, reading.start + shown_chars);
        let turn = |id: &'static str, label, to: Option<usize>, cx: &mut Context<Self>| {
            let version = reading.version.id.clone();
            button(
                id,
                label,
                Look::Secondary,
                to.is_some(),
                cx.listener(move |shell, _, window, cx| {
                    shell.read(version.clone(), to.unwrap_or_default(), window, cx);
                }),
            )
        };
        let back = (start > 0).then(|| start.saturating_sub(cosmus_app_core::PAGE_CHARS));
        let next = (end < reading.version.chars).then_some(end);
        let target = self.excerpt_target();
        let (use_label, use_help) = match target {
            Some(task) => (
                format!("Pakai untuk {}", task.title),
                "Pilih teks di atas, lalu pakai sebagai bahan tugas ini.".to_owned(),
            ),
            None => (
                "Pakai cuplikan".to_owned(),
                "Pilih dulu tugas yang belum berjalan di halaman Tugas untuk memakai cuplikan.".to_owned(),
            ),
        };
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(heading("bacaan-judul", reading.title.clone()))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(group("versi", "Versi").children(versions))
                    .child(button(
                        "impor-versi",
                        "Impor versi baru",
                        Look::Plain,
                        self.busy.is_none(),
                        cx.listener(|shell, _, window, cx| shell.import_version(window, cx)),
                    ))
                    .child(self.delete_button(
                        "hapus-dokumen".into(),
                        &reading.title,
                        target_of(reading),
                        cx,
                    )),
            )
            .children(self.removal_of(&reading.document_id, cx))
            .child(desk.reader.clone())
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(div().flex_1().child(line(
                        "posisi",
                        format!(
                            "Karakter {} sampai {} dari {}",
                            text::number((start + usize::from(shown_chars > 0)) as i64),
                            text::number(end as i64),
                            text::number(reading.version.chars as i64)
                        ),
                    )))
                    .when(back.is_some() || next.is_some(), |row| {
                        row.child(turn("mundur", "Sebelumnya", back, cx)).child(turn(
                            "maju",
                            "Berikutnya",
                            next,
                            cx,
                        ))
                    }),
            )
            .child(
                div().flex().child(
                    button(
                        "pakai-cuplikan",
                        use_label,
                        Look::Primary,
                        target.is_some(),
                        cx.listener(|shell, _, window, cx| shell.use_excerpt(window, cx)),
                    )
                    .max_w_full()
                    .overflow_hidden(),
                ),
            )
            .child(muted("pakai-bantuan", use_help))
    }
}

fn target_of(reading: &Reading) -> Target {
    let latest = reading.versions.iter().map(|version| version.number).max().unwrap_or_default();
    Target::Document { id: reading.document_id.clone(), title: reading.title.clone(), latest }
}
