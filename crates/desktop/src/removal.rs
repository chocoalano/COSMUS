//! Menghapus dokumen, tugas, proyek, dan ruang kerja, serta isi arsip. Akibatnya selalu tampil lebih dulu.

use cosmus_app_core::{
    Affected, AppService, Archive, Confirmation, Impact, Item, OpenedWorkspace, rules::Ability,
};
use cosmus_presence::{Act, Purpose};
use gpui::{Context, Div, Focusable, Role, Window, div, prelude::*, px};

use crate::{
    feed::Feed,
    safekeeping::{Said, confirm, said},
    shell::{Goal, Page, Shell},
    text::{self, Notice, Tone},
    widgets::{Look, button, heading, line, muted, notice, panel, section},
};

const COPIES: &str = "Cadangan otomatis di perangkat ini masih menyimpannya paling lama 30 hari. File cadangan yang pernah \
                      Anda ekspor tetap memuatnya.";

/// Yang akan dihapus, beserta versi yang tadi dilihat pengguna.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Target {
    Document {
        id: String,
        title: String,
        latest: i64,
    },
    Task {
        id: String,
        title: String,
        version: i64,
    },
    /// Tugas yang diarsipkan selagi ada yang menunggunya.
    Archiving {
        id: String,
        title: String,
        version: i64,
    },
    Project {
        id: String,
        name: String,
        version: i64,
    },
}

impl Target {
    fn item(&self) -> Item<'_> {
        match self {
            Self::Document { id, .. } => Item::Document(id),
            Self::Task { id, .. } | Self::Archiving { id, .. } => Item::Task(id),
            Self::Project { id, .. } => Item::Project(id),
        }
    }

    fn id(&self) -> &str {
        match self {
            Self::Document { id, .. }
            | Self::Task { id, .. }
            | Self::Archiving { id, .. }
            | Self::Project { id, .. } => id,
        }
    }
}

pub(crate) struct Removal {
    target: Target,
    impact: Impact,
}

impl Shell {
    /// Menghitung akibatnya, lalu menampilkannya di tempat tombolnya ditekan.
    pub(crate) fn ask_removal(&mut self, target: Target, window: &mut Window, cx: &mut Context<Self>) {
        let wanted = target.clone();
        let then = move |shell: &mut Self, impact: Impact, window: &mut Window, cx: &mut Context<Self>| {
            let needs_name = matches!(target, Target::Project { .. });
            let Some(desk) = &mut shell.desk else { return };
            desk.asking = None;
            desk.is_leaving = false;
            desk.removal = Some(Removal { target, impact });
            desk.typed_name.update(cx, |field, cx| field.clear(window, cx));
            if needs_name {
                desk.typed_name.focus_handle(cx).focus(window, cx);
                shell.scroll.follow_focus();
            }
        };
        let work = move |app: &AppService| app.impact(wanted.item());
        self.act("Memeriksa akibatnya…", work, then, window, cx);
    }

    pub(crate) fn keep(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        if let Some(desk) = &mut self.desk {
            (desk.removal, desk.is_leaving) = (None, false);
            desk.typed_name.update(cx, |field, cx| field.clear(window, cx));
        }
        cx.notify();
    }

    fn remove(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = &self.desk else { return };
        let Some(Removal { target, impact }) = &desk.removal else { return };
        let (target, name) = (target.clone(), desk.typed_name.read(cx).text().to_owned());
        let releasing: Vec<_> = impact.waiting.iter().map(|task| task.task_id.clone()).collect();
        let (busy, done) = match &target {
            Target::Document { .. } => ("Menghapus…", "Dokumen dihapus."),
            Target::Task { .. } => ("Menghapus…", "Tugas dihapus."),
            Target::Archiving { .. } => ("Mengarsipkan…", "Tugas diarsipkan."),
            Target::Project { .. } => ("Menghapus…", "Proyek dihapus."),
        };
        let then = move |shell: &mut Self, (): (), window: &mut Window, cx: &mut Context<Self>| {
            shell.keep(window, cx);
            shell.notice = Some(Notice::new(Tone::Good, done));
        };
        let work = move |app: &AppService| match target {
            Target::Document { id, latest, .. } => app.delete_document(&id, latest),
            Target::Task { id, version, .. } => app.delete_task(&id, version, &releasing),
            Target::Archiving { id, version, .. } => app.archive_task(&id, version, &releasing),
            Target::Project { id, version, .. } => app.delete_project(&id, version, &name),
        };
        self.act(busy, work, then, window, cx);
    }

    fn reopen_project(&mut self, id: String, version: i64, window: &mut Window, cx: &mut Context<Self>) {
        let then = |shell: &mut Self, (): (), window: &mut Window, cx: &mut Context<Self>| {
            shell.keep(window, cx);
            shell.notice = Some(Notice::new(Tone::Good, "Proyek dibuka lagi."));
        };
        let work = move |app: &AppService| app.reopen_project(&id, version);
        self.act("Membuka proyek…", work, then, window, cx);
    }

    fn delete_workspace(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.desk.as_ref().map(|desk| desk.typed_name.read(cx).text().to_owned()) else {
            return;
        };
        if self.opened().is_none_or(|opened| opened.title != name.trim()) {
            self.notice = Some(Notice::new(Tone::Attention, text::NAME_MISMATCH));
            cx.notify();
            return;
        }
        if self.needs_pin() {
            self.open_browser(Goal::DeleteWorkspace(id, name), window, cx);
            return;
        }
        let work = move |feed: &Feed| {
            let proof = confirm(feed, act(&id), "menghapus ruang kerja ini beserta isinya")?;
            delete_workspace(feed, &id, &name, proof)
        };
        let then = |shell: &mut Self, result: Said, window: &mut Window, cx: &mut Context<Self>| {
            if result.is_ok() {
                shell.turn_to(Page::Office, window, cx);
            }
            shell.notice = said(result);
        };
        self.run("Menghapus…", work, then, window, cx);
    }

    // Gambar

    /// Akibat dan keputusannya, bila `id` yang sedang akan dihapus.
    pub(crate) fn removal_of(&self, id: &str, cx: &mut Context<Self>) -> Option<Div> {
        let desk = self.desk.as_ref()?;
        let Removal { target, impact } = desk.removal.as_ref().filter(|removal| removal.target.id() == id)?;
        let (question, go) = match target {
            Target::Document { title, .. } => (format!("Hapus dokumen {title}?"), "Hapus dokumen"),
            Target::Task { title, .. } => (format!("Hapus tugas {title}?"), "Hapus tugas"),
            Target::Archiving { title, .. } => {
                (format!("Arsipkan {title} selagi ada yang menunggunya?"), "Arsipkan dan lepaskan")
            }
            Target::Project { name, .. } => (format!("Hapus proyek {name}?"), "Hapus proyek"),
        };
        let is_ready = self.busy.is_none();
        let shown = panel()
            .flex()
            .flex_col()
            .gap_3()
            .child(heading("hapus-judul", question))
            .children(
                effects(target, impact)
                    .into_iter()
                    .enumerate()
                    .map(|(index, text)| line(("hapus-akibat", index), text)),
            )
            .when(!impact.waiting.is_empty(), |shown| shown.child(waiting(&impact.waiting)));
        if impact.is_working {
            let text =
                "Ada pekerjaan yang masih berjalan di dalamnya. Tunggu sampai selesai atau hentikan dulu.";
            return Some(
                shown
                    .child(notice("hapus-berjalan", &Notice::new(Tone::Attention, text)))
                    .child(div().flex().child(self.keep_button("Tutup", cx))),
            );
        }
        let needs_name = matches!(target, Target::Project { .. });
        let is_deletion = !matches!(target, Target::Archiving { .. });
        Some(
            shown
                .when(is_deletion, |shown| shown.child(muted("hapus-salinan", COPIES)))
                .when(needs_name, |shown| shown.child(div().max_w(px(480.)).child(desk.typed_name.clone())))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_3()
                        .child(button(
                            "ya-hapus",
                            go,
                            Look::Primary,
                            is_ready,
                            cx.listener(|shell, _, window, cx| shell.remove(window, cx)),
                        ))
                        .child(self.keep_button("Batal", cx)),
                ),
        )
    }

    fn keep_button(&self, label: &'static str, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        button(
            "batal-hapus",
            label,
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.keep(window, cx)),
        )
    }

    /// Proyek dan tugas yang diarsipkan. Tidak tampil bila arsipnya kosong.
    pub(crate) fn archive_section(&self, archive: &Archive, cx: &mut Context<Self>) -> Option<Div> {
        let desk = self.desk.as_ref()?;
        let count = archive.projects.len() + archive.tasks.len();
        if count == 0 {
            return None;
        }
        let (label, more) = if desk.shows_archive {
            ("Tutup arsip".to_owned(), "")
        } else {
            ("Lihat arsip".to_owned(), if archive.has_more { "+" } else { "" })
        };
        let toggle = div().flex().child(button(
            "lihat-arsip",
            format!("{label} ({count}{more})"),
            Look::Plain,
            self.busy.is_none(),
            cx.listener(|shell, _, _, cx| {
                if let Some(desk) = &mut shell.desk {
                    desk.shows_archive = !desk.shows_archive;
                }
                cx.notify();
            }),
        ));
        if !desk.shows_archive {
            return Some(toggle);
        }
        let mut rows = Vec::new();
        for (index, project) in archive.projects.iter().enumerate() {
            let (id, version) = (project.id.clone(), project.version);
            let reopen = button(
                format!("buka-arsip-{index}"),
                "Buka lagi",
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(move |shell, _, window, cx| {
                    shell.reopen_project(id.clone(), version, window, cx);
                }),
            )
            .aria_label(format!("Buka lagi proyek {}", project.name));
            let target = Target::Project { id: project.id.clone(), name: project.name.clone(), version };
            let delete = self.delete_button(format!("hapus-arsip-proyek-{index}"), &project.name, target, cx);
            let about = "Proyek".to_owned();
            rows.push(archived(("arsip-proyek", index), &project.name, about).child(reopen).child(delete));
            rows.extend(self.removal_of(&project.id, cx));
        }
        for (index, task) in archive.tasks.iter().enumerate() {
            let end = if task.is_approved { "disetujui" } else { "belum selesai" };
            let about = format!("Tugas di {} · {end}", task.project);
            let target =
                Target::Task { id: task.id.clone(), title: task.title.clone(), version: task.version };
            let delete = self.delete_button(format!("hapus-arsip-tugas-{index}"), &task.title, target, cx);
            rows.push(archived(("arsip-tugas", index), &task.title, about).child(delete));
            rows.extend(self.removal_of(&task.id, cx));
        }
        Some(
            div().flex().flex_col().gap_3().child(toggle).child(
                panel()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(heading("arsip-judul", "Arsip"))
                    .children(rows)
                    .when(archive.has_more, |shown| {
                        shown.child(muted("arsip-lanjutan", "Hanya tugas terakhir yang tampil."))
                    }),
            ),
        )
    }

    pub(crate) fn delete_button(
        &self,
        id: String,
        name: &str,
        target: Target,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        button(
            id,
            "Hapus",
            Look::Plain,
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| shell.ask_removal(target.clone(), window, cx)),
        )
        .aria_label(format!("Hapus {name}"))
    }

    /// Di Pengaturan, untuk pemiliknya.
    pub(crate) fn leaving_section(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Option<Div> {
        let desk = self.desk.as_ref().filter(|_| self.may(Ability::Backup))?;
        let section = section("hapus-ruang-judul", "Hapus ruang kerja").child(muted(
            "hapus-ruang-bantuan",
            "Menghapus semua proyek, tugas, dokumen, kunci API, dan cadangan otomatis ruang kerja ini dari perangkat \
             ini. Hanya file cadangan yang pernah Anda ekspor yang bisa mengembalikannya.",
        ));
        let is_ready = self.busy.is_none();
        if !desk.is_leaving {
            return Some(section.child(div().flex().child(button(
                "hapus-ruang",
                "Hapus ruang kerja ini",
                Look::Plain,
                is_ready,
                cx.listener(|shell, _, window, cx| {
                    shell.keep(window, cx);
                    let Some(desk) = &mut shell.desk else { return };
                    desk.is_leaving = true;
                    desk.typed_name.focus_handle(cx).focus(window, cx);
                    shell.scroll.follow_focus();
                }),
            ))));
        }
        let id = opened.id.clone();
        Some(
            section
                .child(line("hapus-ruang-nama", format!("Ketik {} untuk menghapusnya.", opened.title)))
                .child(div().max_w(px(480.)).child(desk.typed_name.clone()))
                .child(
                    div()
                        .flex()
                        .flex_wrap()
                        .gap_3()
                        .child(button(
                            "ya-hapus-ruang",
                            self.busy.unwrap_or("Hapus ruang kerja"),
                            Look::Primary,
                            is_ready,
                            cx.listener(move |shell, _, window, cx| {
                                shell.delete_workspace(id.clone(), window, cx);
                            }),
                        ))
                        .child(self.keep_button("Batal", cx)),
                ),
        )
    }
}

pub(crate) fn act(workspace_id: &str) -> Act {
    Act::on(Purpose::DeleteWorkspace, workspace_id)
}

pub(crate) fn delete_workspace(feed: &Feed, id: &str, name: &str, proof: Confirmation) -> Said {
    feed.app.delete_workspace(id, name, proof).map_err(|error| text::app_error(&error))?;
    Ok(Notice::new(Tone::Good, "Ruang kerja dihapus dari perangkat ini."))
}

fn effects(target: &Target, impact: &Impact) -> Vec<String> {
    let mut said = Vec::new();
    match target {
        Target::Document { .. } => {
            said.push("Semua versinya hilang dari ruang kerja ini.".to_owned());
            if impact.results > 0 {
                said.push(format!(
                    "{} hasil pernah memakainya. Hasil itu tetap ada, tetapi cuplikannya tidak bisa dibaca lagi.",
                    impact.results
                ));
            }
        }
        Target::Task { .. } => {
            said.push(format!("Isinya dan {} hasilnya hilang dari ruang kerja ini.", impact.results));
            if impact.documents > 0 {
                said.push("Pengetahuan dari hasilnya juga ikut hilang.".to_owned());
            }
            said.push("Catatan pemakaian token dan XP tetap ada tanpa judulnya.".to_owned());
        }
        Target::Archiving { .. } => {
            said.push("Tugas ini belum disetujui, jadi yang menunggunya harus dilepas.".to_owned());
        }
        Target::Project { .. } => {
            said.push(format!(
                "{} tugas ({} belum selesai), {} hasil, {} dokumen, dan {} workflow di dalamnya ikut hilang.",
                impact.tasks, impact.unfinished, impact.results, impact.documents, impact.workflows
            ));
            said.push("Semua jadwal di dalamnya berhenti.".to_owned());
            said.push("Ketik nama proyeknya untuk menghapusnya.".to_owned());
        }
    }
    said
}

fn waiting(tasks: &[Affected]) -> Div {
    let rows = tasks.iter().enumerate().map(|(index, task)| {
        div()
            .id(("menunggu", index))
            .role(Role::ListItem)
            .child(line("nama", format!("{} · {}", task.title, text::task_status(task.status).text)))
    });
    let rows: Vec<_> = rows.collect();
    div()
        .flex()
        .flex_col()
        .gap_2()
        .child(line("menunggu-label", "Tugas berikut menunggunya dan tidak akan menunggunya lagi:"))
        .child(
            div()
                .id("daftar-menunggu")
                .role(Role::List)
                .aria_label("Tugas yang menunggu")
                .flex()
                .flex_col()
                .gap_1()
                .children(rows),
        )
}

fn archived(id: (&'static str, usize), name: &str, about: String) -> Div {
    div().flex().items_center().gap_3().child(
        div()
            .id(id)
            .role(Role::Group)
            .aria_label(format!("{name}, {about}"))
            .flex_1()
            .min_w_0()
            .child(div().truncate().child(name.to_owned()))
            .child(muted("tentang", about)),
    )
}
