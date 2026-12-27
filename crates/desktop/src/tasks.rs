//! Halaman Tugas: proyek, daftar tugas, isian, hasil, dan riwayatnya.

use cosmus_app_core::{
    Agent, AppError, AppSight, Board, EgressRefusal, Lack, OpenedWorkspace, Part, ResultForm, Run,
    SIMULATION, StoreError, Task, UsedSource, Verdict, app_to_read, local_zone, proposed_orders,
    rules::{Ability, Decision, ExecutionKind, Priority, Route, RunStatus, TaskStatus, Template},
    shown, spelled, stuck, tables, talk_app, today, verdict, wants_reading,
};
use gpui::{AnyElement, Context, Div, Role, Stateful, div, prelude::*, px};

use crate::{
    desk::{Choice, Desk, Form, is_reviewable},
    flows::{is_short_of_reading, outside},
    removal::Target,
    schedules::is_schedulable,
    shell::{Page, Shell},
    start::{Next, next, no_price},
    text::{self, Notice, Tone},
    theme,
    widgets::{
        self, Control, Look, button, chip, choice_row, columns, fact, group, heading, line, muted, notice,
        panel, passage, title,
    },
};

const ORDER_ROWS: [&str; 3] = ["usulan-tugas-1", "usulan-tugas-2", "usulan-tugas-3"];
/// Yang menghalangi sebuah aplikasi dibaca, dan bisa dibereskan dari tugasnya.
enum Obstacle {
    /// ID aplikasinya. Izinnya di COSMUS belum cukup untuk membaca isinya.
    Grant(String),
    Controls,
    Screen,
    Stopped,
}

const STARTS_ITSELF: &str = "Mulai sendiri setelah prasyaratnya disetujui";

impl Shell {
    pub(crate) fn tasks_page(&self, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> AnyElement {
        let (Some(desk), board) = (&self.desk, &*opened.board) else {
            return self.scroll.body().into_any_element();
        };
        if let Some(sending) = &desk.sending {
            return theme::solidly(|| self.sending_page(sending, cx));
        }
        let head =
            div().flex().items_center().gap_4().child(div().flex_1().child(title("judul", "Tugas"))).child(
                button(
                    "ke-workflow",
                    if self.offers(Part::Apps) { "Workflow dan jadwal" } else { "Jadwal" },
                    Look::Secondary,
                    true,
                    cx.listener(|shell, _, window, cx| shell.turn_to(Page::Workflows, window, cx)),
                ),
            );
        let page = self.scroll.body().flex().flex_col().gap_4().child(head);
        if board.projects.is_empty() {
            return page
                .child(self.first_project(desk, cx))
                .children(self.archive_section(&board.archive, cx))
                .into_any_element();
        }
        let side = div().flex().flex_col().gap_3().child(self.task_list(desk, board, cx));
        let main = match (&desk.form, self.chosen_task()) {
            (Some(form), _) => self.task_form(desk, form, opened, cx),
            (None, Some(task)) => self.task_detail(desk, opened, task, cx),
            (None, None) => panel().child(muted("tanpa-pilihan", "Pilih tugas untuk melihat rinciannya.")),
        };
        page.child(self.projects(desk, board, cx))
            .child(columns(self.width, side, main))
            .children(self.archive_section(&board.archive, cx))
            .into_any_element()
    }

    fn first_project(&self, desk: &Desk, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        panel()
            .max_w(px(760.))
            .flex()
            .flex_col()
            .gap_4()
            .child(heading("proyek-judul", "Mulai dari sebuah proyek"))
            .child(muted(
                "proyek-bantuan",
                "Proyek mengumpulkan tugas dan dokumen yang saling terkait. Contohnya berisi brief, naskah, dan \
                 checklist promosi kopi.",
            ))
            .child(self.project_name(desk, cx))
            .child(
                div().flex().child(button(
                    "proyek-contoh",
                    "Buat proyek contoh",
                    Look::Secondary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.create_example(window, cx)),
                )),
            )
    }

    fn project_name(&self, desk: &Desk, cx: &mut Context<Self>) -> Div {
        div().flex().gap_3().w_full().max_w(px(480.)).child(desk.project_name.clone()).child(button(
            "buat-proyek",
            "Buat proyek",
            Look::Primary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.create_project(window, cx)),
        ))
    }

    fn projects(&self, desk: &Desk, board: &Board, cx: &mut Context<Self>) -> Div {
        // Selama ada isian terbuka, pindah proyek akan membuang yang sudah ditulis.
        let is_ready = self.busy.is_none() && desk.form.is_none();
        let current = board.view.project_id.as_ref();
        let options = board.projects.iter().enumerate().map(|(index, project)| {
            let (id, is_chosen) = (project.id.clone(), Some(&project.id) == current);
            button(
                format!("proyek-{index}"),
                project.name.clone(),
                if is_chosen { Look::Chosen } else { Look::Plain },
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.choose_project(id.clone(), window, cx)),
            )
            .role(Role::RadioButton)
            .aria_toggled(is_chosen.into())
        });
        let options: Vec<_> = options.collect();
        let is_asking = desk.asking.as_ref().is_some_and(|id| Some(id) == current);
        let archive = if is_asking { "Ya, arsipkan proyek" } else { "Arsipkan proyek" };
        let row = div()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_2()
            .child(group("proyek", "Proyek").children(options));
        if desk.is_naming_project {
            return row.child(self.project_name(desk, cx));
        }
        row.child(button(
            "proyek-baru",
            "Proyek baru",
            Look::Secondary,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.name_project(window, cx)),
        ))
        .child(button(
            "arsip-proyek",
            archive,
            Look::Plain,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.archive_project(window, cx)),
        ))
    }

    fn task_list(&self, desk: &Desk, board: &Board, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none() && desk.form.is_none();
        let today = self.today();
        let query = desk.find.read(cx).text().to_owned();
        let found = found(&board.tasks, &query);
        let count = format!("{} dari {} tugas", found.len(), board.tasks.len());
        let (is_empty, is_missing) = (board.tasks.is_empty(), !board.tasks.is_empty() && found.is_empty());
        let rows = found.into_iter().enumerate().map(|(index, task)| {
            let id = task.id.clone();
            let status = status_of(task);
            let terms = terms_of(task, &today);
            let said = terms.as_ref().map(|terms| format!(", {}", terms.text)).unwrap_or_default();
            choice_row(
                format!("tugas-{index}"),
                format!("{}, {}, {}{said}", task.title, text::template(task.template), status.text),
                Some(&task.id) == board.view.task_id.as_ref(),
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.choose_task(id.clone(), window, cx)),
            )
            .child(div().truncate().child(task.title.clone()))
            .child(chip("status", &status))
            .children(terms.map(|terms| chip("syarat", &terms)))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                button(
                    "tugas-baru",
                    "Tugas baru",
                    Look::Primary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.write_task(None, window, cx)),
                )
                .w_full(),
            )
            .when(is_empty, |list| list.child(muted("tanpa-tugas", "Belum ada tugas di proyek ini.")))
            .when(!is_empty, |list| list.child(desk.find.clone()))
            .when(!query.trim().is_empty(), |list| list.child(muted("jumlah-tugas", count)))
            .when(is_missing, |list| list.child(line("tugas-tidak-ada", "Tidak ada tugas yang cocok.")))
            .children(rows)
    }

    // Isian

    fn task_form(&self, desk: &Desk, form: &Form, opened: &OpenedWorkspace, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let heading_text = if form.task.is_some() { "Ubah tugas" } else { "Tugas baru" };
        let kinds = [Template::General, Template::Brief, Template::Script, Template::Checklist].map(|kind| {
            radio(
                format!("jenis-{}", kind.as_str()),
                text::template(kind),
                form.template == kind,
                cx.listener(move |shell, _, _, cx| shell.change_form(|form| form.template = kind, cx)),
            )
        });
        // Agen nonaktif hanya tampil bila tugas ini memang sudah miliknya.
        let offered = |agent: &&Agent| agent.is_active || form.agent_id.as_ref() == Some(&agent.id);
        let agents = opened.office.agents.iter().filter(offered).enumerate().map(|(index, agent)| {
            let id = agent.id.clone();
            radio(
                format!("agen-{index}"),
                text::agent(agent),
                form.agent_id.as_ref() == Some(&agent.id),
                cx.listener(move |shell, _, _, cx| {
                    shell.change_form(|form| form.agent_id = Some(id.clone()), cx);
                }),
            )
        });
        let agents: Vec<_> = agents.collect();
        let own = form.task.as_ref().map(|(id, _)| id);
        let others = opened.board.tasks.iter().filter(|task| Some(&task.id) != own);
        let others = others.map(|task| (task.id.clone(), task.title.clone()));
        // Prasyarat yang sudah diarsipkan tidak ada di daftar, tetapi tetap milik tugas ini sampai dilepas.
        let kept = self.chosen_task().filter(|task| Some(&task.id) == own).map(|task| &task.waits_for);
        let kept = kept.into_iter().flatten();
        let kept = kept.filter(|needed| opened.board.tasks.iter().all(|task| task.id != needed.task_id));
        let kept = kept.map(|needed| (needed.task_id.clone(), format!("{} (diarsipkan)", needed.title)));
        let others = others.chain(kept).enumerate().map(|(index, (id, title))| {
            check_box(
                format!("prasyarat-{index}"),
                title,
                form.waits_for.contains(&id),
                cx.listener(move |shell, _, _, cx| {
                    shell.change_form(
                        |form| match form.waits_for.iter().position(|known| *known == id) {
                            Some(at) => {
                                form.waits_for.remove(at);
                            }
                            None => form.waits_for.push(id.clone()),
                        },
                        cx,
                    );
                }),
            )
        });
        let others: Vec<_> = others.collect();
        let priorities = [Priority::High, Priority::Normal, Priority::Low].map(|priority| {
            radio(
                format!("prioritas-{}", priority.as_str()),
                text::task_priority(priority),
                form.priority == priority,
                cx.listener(move |shell, _, _, cx| shell.change_form(|form| form.priority = priority, cx)),
            )
        });
        let help = match form.template.kind() {
            ExecutionKind::Rules => {
                "Tulis satu hal per baris. Baris \"cari: teks\" dicocokkan dengan bahan tugas, dan baris lain \
                 diperiksa orang. Tidak memakai model."
            }
            ExecutionKind::Model if opened.board.recalls => {
                "Instruksi ini dikirim ke model bersama cuplikan yang Anda pilih, atau pengetahuan yang membahas hal \
                 yang sama."
            }
            ExecutionKind::Model => "Instruksi ini dikirim ke model bersama cuplikan yang Anda pilih.",
        };
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(heading("isian-judul", heading_text))
            .child(desk.title.clone())
            .child(labelled("jenis-label", "Jenis", group("jenis", "Jenis").children(kinds)))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(desk.instructions.clone())
                    .children(self.talk_button("bicara-instruksi", &desk.instructions, cx))
                    .children(self.phrase_button("frasa-instruksi", &desk.instructions, cx))
                    .child(muted("instruksi-bantuan", help)),
            )
            .children(self.source_choice(form, cx))
            .child(labelled(
                "agen-label",
                "Dikerjakan oleh",
                group("agen", "Dikerjakan oleh").children(agents),
            ))
            .when(!others.is_empty(), |form| {
                form.child(labelled(
                    "prasyarat-label",
                    "Menunggu tugas ini disetujui",
                    group("prasyarat", "Prasyarat").role(Role::Group).children(others),
                ))
            })
            .when(!form.waits_for.is_empty(), |panel| {
                panel.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(div().flex().child(check_box(
                            "mulai-sendiri".into(),
                            STARTS_ITSELF,
                            form.starts_itself,
                            cx.listener(|shell, _, _, cx| {
                                shell.change_form(|form| form.starts_itself = !form.starts_itself, cx);
                            }),
                        )))
                        .child(muted(
                            "mulai-sendiri-bantuan",
                            "Hanya di perangkat ini, dengan aturan atau model lokal. Tidak ada yang dikirim ke cloud, \
                             dan hasilnya tetap menunggu tinjauan.",
                        )),
                )
            })
            .child(labelled(
                "prioritas-label",
                "Prioritas",
                group("prioritas", "Prioritas").children(priorities),
            ))
            .child(labelled("tenggat-label", "Tenggat", desk.due.clone()))
            .child(
                div()
                    .flex()
                    .gap_3()
                    .child(button(
                        "simpan-tugas",
                        "Simpan tugas",
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.save_task(window, cx)),
                    ))
                    .child(button(
                        "batal-tugas",
                        "Batal",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.leave_form(window, cx)),
                    )),
            )
    }

    /// Agen tidak bisa membuka aplikasi. Bahannya dibaca COSMUS lebih dulu, sesudah orangnya menyetujui.
    fn source_choice(&self, form: &Form, cx: &mut Context<Self>) -> Option<Div> {
        if let Some(grant) = self.source_of(form, cx) {
            let label = format!("Baca {} dulu", spelled(&grant.name));
            return Some(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(div().flex().child(check_box(
                        "baca-dulu".into(),
                        label,
                        form.reads_first,
                        cx.listener(|shell, _, _, cx| {
                            shell.change_form(|form| form.reads_first = !form.reads_first, cx);
                        }),
                    )))
                    .child(muted(
                        "baca-dulu-bantuan",
                        "COSMUS melihat jendelanya, lalu menanyakan persetujuan Anda sebelum membuka apa pun. \
                         Percakapan yang dibuka bisa tertandai sudah dibaca. Laporannya ditulis agen yang Anda pilih.",
                    )),
            );
        }
        let text = self.written(cx)?;
        let is_blind = form.task.is_none()
            && self.offers(Part::Apps)
            && wants_reading(&text)
            && talk_app(&text).is_some()
            && app_to_read(&text, &self.board()?.targets).is_none();
        let told = "Agen tidak bisa melihat isi aplikasi itu, karena aplikasinya belum diizinkan. Tambahkan dulu \
                    aplikasinya di halaman Workflow.";
        is_blind.then(|| div().child(notice("belum-diizinkan", &Notice::new(Tone::Attention, told))))
    }

    // Rincian

    fn task_detail(&self, desk: &Desk, opened: &OpenedWorkspace, task: &Task, cx: &mut Context<Self>) -> Div {
        let runs = opened.board.detail.as_ref().map(|detail| detail.runs.as_slice()).unwrap_or_default();
        let shown_run = match &desk.shown_run {
            Some(id) => runs.iter().position(|run| run.id == *id),
            None => {
                let has_words = |run: &Run| !run.is_check && (run.result.is_some() || run.partial.is_some());
                runs.iter().position(has_words)
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_4()
            .child(self.task_summary(desk, opened, task, runs.first(), cx))
            .children(shown_run.map(|index| self.result(desk, task, runs, index, cx)))
            .when(!runs.is_empty(), |detail| detail.child(self.runs(runs, cx)))
            .child(self.history(&opened.board))
    }

    fn task_summary(
        &self,
        desk: &Desk,
        opened: &OpenedWorkspace,
        task: &Task,
        last: Option<&Run>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let agent = opened.office.agents.iter().find(|agent| Some(&agent.id) == task.agent_id.as_ref());
        let agent = agent.map_or("Belum dipilih".to_owned(), text::agent);
        let open: Vec<_> = task
            .waits_for
            .iter()
            .filter(|needed| !needed.is_approved)
            .map(|needed| needed.title.as_str())
            .collect();
        let board = &*opened.board;
        let is_startable = is_startable(task);
        let terms = terms_of(task, &self.today());
        let hint = match task.status {
            TaskStatus::Draft => {
                let text = "Lengkapi instruksi dan agennya supaya tugas ini bisa dijalankan.";
                Some(Notice::new(Tone::Info, text))
            }
            _ if is_startable && !open.is_empty() => {
                Some(Notice::new(Tone::Attention, format!("Menunggu disetujui: {}", open.join(", "))))
            }
            _ if is_startable && task.template.kind() == ExecutionKind::Model => {
                self.model_hint(board, task).or_else(|| stage_of(board))
            }
            _ => None,
        };
        let has_choice = is_startable
            && task.template.kind() == ExecutionKind::Model
            && (board.local.len() > 1 || board.models.iter().any(|model| model.cloud.is_some()));
        panel()
            .id("rincian")
            .role(Role::Group)
            .aria_label(format!("Tugas terpilih: {}", task.title))
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .child(heading("tugas-judul", task.title.clone()).flex_1())
                    .child(chip("tugas-status", &status_of(task))),
            )
            .children(terms.map(|terms| chip("tugas-syarat", &terms)))
            .when(task.starts_itself, |detail| detail.child(muted("tugas-mulai", format!("{STARTS_ITSELF}."))))
            .children(hint.as_ref().map(|hint| notice("petunjuk", hint)))
            .children(self.lack(board).map(|lack| self.lack_notice(lack, task, cx)))
            .when(!task.instructions.is_empty(), |detail| {
                detail.child(passage("tugas-instruksi", shown(&task.instructions)))
            })
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(fact(
                        "tugas-jenis",
                        "Jenis",
                        widgets::text("jenis", text::template(task.template)),
                    ))
                    .child(fact("tugas-agen", "Agen", widgets::text("agen", agent)))
                    .child(fact(
                        "tugas-dikerjakan",
                        "Dikerjakan",
                        widgets::text("dikerjakan", self.runner(board, task, last)),
                    )),
            )
            .when(has_choice, |detail| detail.child(self.model_choice(board, cx)))
            .children(board.detail.as_ref().and_then(|detail| detail.report.as_ref()).map(|report| {
                let shown = report.readings.iter().map(|reading| match &reading.text {
                    Some(text) => outside(&spelled(&reading.label), text, reading.is_cut),
                    None => {
                        let text = "Yang terbaca sudah dihapus karena masa simpannya tujuh hari. Untuk melaporkannya \
                                    lagi, jalankan workflow-nya lagi.";
                        div().child(line("bacaan-terhapus", text))
                    }
                });
                let shown: Vec<_> = shown.collect();
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(muted("bacaan-label", format!("Yang dibaca oleh {}", spelled(&report.workflow))))
                    .children(shown)
            }))
            .children(sight_of(board).map(|sight| {
                let app = spelled(&sight.app);
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(muted("terlihat-label", format!("Yang terlihat di {app}")))
                    .children(sight.material.as_ref().map(|material| {
                        passage("terlihat", spelled(material))
                            .p_4()
                            .rounded(px(theme::RADIUS_INSET))
                            .bg(theme::now().muted)
                    }))
                    .when(sight.material.is_none(), |shown| {
                        let text = "Daftarnya sudah dihapus karena masa simpannya tujuh hari. Untuk menjalankan \
                                    tugas ini lagi, minta usulan baru di halaman Workflow.";
                        shown.child(line("terhapus", text))
                    })
                    .child(muted(
                        "terlihat-bantuan",
                        "Hanya daftar ini yang diterima model, tanpa gambar. Isinya berasal dari aplikasi itu, bukan \
                         dari COSMUS.",
                    ))
            }))
            .when(task.status.is_editable() || last.is_some_and(|run| !run.sources.is_empty()), |detail| {
                detail.child(self.excerpt_list(task, cx))
            })
            .child(self.task_actions(desk, opened, task, last, cx))
            .children(self.removal_of(&task.id, cx))
    }

    /// Bahan yang diminta tugas yang dipilih dan belum dibaca.
    pub(crate) fn lack<'a>(&self, board: &'a Board) -> Option<&'a Lack> {
        board.detail.as_ref()?.lack.as_ref().filter(|_| self.offers(Part::Apps))
    }

    /// Yang harus dibereskan sebelum aplikasinya bisa dibaca. Izin berjalan paling akhir, karena dicabut lagi setiap kali
    /// COSMUS terkunci.
    fn obstacle(&self, lack: &Lack) -> Option<Obstacle> {
        let automation = &self.snapshot()?.automation;
        let target =
            self.board()?.targets.iter().find(|target| Some(&target.id) == lack.target_id.as_ref())?;
        if lack.run_id.is_none() && is_short_of_reading(target) {
            return Some(Obstacle::Grant(target.id.clone()));
        }
        if !automation.readiness.controls {
            return Some(Obstacle::Controls);
        }
        if !automation.readiness.screen {
            return Some(Obstacle::Screen);
        }
        automation.is_stopped.then_some(Obstacle::Stopped)
    }

    fn obstacle_notice(
        &self,
        obstacle: Obstacle,
        app: &str,
        cx: &mut Context<Self>,
    ) -> (String, Control, &'static str) {
        let is_ready = self.busy.is_none();
        match obstacle {
            Obstacle::Grant(id) => (
                format!("Bahan belum ada. Izin {app} belum cukup untuk membaca isinya."),
                button(
                    "lengkapi-izin",
                    format!("Lengkapi izin {app}"),
                    Look::Primary,
                    is_ready && self.may(Ability::Automate),
                    cx.listener(move |shell, _, window, cx| {
                        shell.complete_app(id.clone(), false, window, cx)
                    }),
                ),
                "Yang kurang sudah dipilihkan di sana. Simpan izinnya, lalu kembali ke tugas ini.",
            ),
            Obstacle::Controls => (
                format!("Bahan belum ada. macOS belum mengizinkan COSMUS membuka isi {app}."),
                button(
                    "minta-aksesibilitas",
                    "Minta izin Aksesibilitas",
                    Look::Primary,
                    is_ready && self.may(Ability::Automate),
                    cx.listener(|shell, _, window, cx| shell.request_permission(window, cx)),
                ),
                "Nyalakan COSMUS di Pengaturan Sistem, bagian Privasi & Keamanan, lalu Aksesibilitas.",
            ),
            Obstacle::Screen => (
                format!("Bahan belum ada. macOS belum mengizinkan COSMUS melihat jendela {app}."),
                button(
                    "minta-perekaman",
                    "Minta izin Perekaman Layar",
                    Look::Primary,
                    is_ready && self.may(Ability::Automate),
                    cx.listener(|shell, _, window, cx| shell.request_screen_permission(window, cx)),
                ),
                "Nyalakan COSMUS di Pengaturan Sistem, bagian Privasi & Keamanan, lalu Perekaman Layar. macOS bisa \
                 meminta COSMUS dibuka ulang sesudahnya.",
            ),
            Obstacle::Stopped => (
                format!("Bahan belum ada. {app} belum bisa dibaca karena otomasi sedang berhenti."),
                button(
                    "izinkan-dulu-berjalan",
                    "Aktifkan otomasi",
                    Look::Primary,
                    is_ready && self.may(Ability::ReleaseStop),
                    cx.listener(|shell, _, window, cx| shell.release_automation(window, cx)),
                ),
                "Otomasi selalu berhenti saat COSMUS baru dibuka atau terkunci. Sesudah diizinkan, tombol untuk membaca \
                 aplikasinya muncul di sini.",
            ),
        }
    }

    /// Bahan belum ada, dan satu tombol untuk langkah berikutnya.
    fn lack_notice(&self, lack: &Lack, task: &Task, cx: &mut Context<Self>) -> Div {
        let app = &lack.app;
        let is_ready = self.busy.is_none();
        let id = task.id.clone();
        let (told, next, help) = match (&lack.run_id, &lack.target_id) {
            _ if let Some(obstacle) = self.obstacle(lack) => self.obstacle_notice(obstacle, app, cx),
            (Some(run_id), _) => {
                let run_id = run_id.clone();
                let asked = button(
                    "lihat-pembacaan",
                    "Lihat pembacaannya",
                    Look::Primary,
                    is_ready,
                    cx.listener(move |shell, _, window, cx| shell.open_consent(run_id.clone(), window, cx)),
                );
                let told = format!("Bahan belum ada. Pembacaan {app} untuk tugas ini sudah diajukan.");
                (told, asked, "Sesudah selesai dibaca, tugas ini dikerjakan lagi dengan isinya.")
            }
            (None, Some(_)) => {
                let read = button(
                    "baca-lanjutkan",
                    format!("Baca {app} dan lanjutkan"),
                    Look::Primary,
                    is_ready && self.may(Ability::Automate),
                    cx.listener(move |shell, _, window, cx| shell.read_into(id.clone(), window, cx)),
                );
                let told = format!("Bahan belum ada. {app} belum dibaca untuk tugas ini.");
                let help = if task.status == TaskStatus::Review {
                    "Hasil yang sekarang dikembalikan sebagai revisi. COSMUS melihat jendelanya, menanyakan \
                     persetujuan Anda sebelum membuka apa pun, lalu mengerjakan tugas ini lagi dengan isinya."
                } else {
                    "COSMUS melihat jendelanya, menanyakan persetujuan Anda sebelum membuka apa pun, lalu \
                     mengerjakan tugas ini dengan isinya."
                };
                (told, read, help)
            }
            (None, None) => {
                let allow = button(
                    "izinkan-dulu",
                    format!("Izinkan {app}"),
                    Look::Primary,
                    is_ready && self.may(Ability::Automate),
                    cx.listener(|shell, _, window, cx| shell.choose_apps(window, cx)),
                );
                let told = format!("Bahan belum ada. {app} belum diizinkan, jadi isinya tidak bisa dibaca.");
                (
                    told,
                    allow,
                    "Buka dulu aplikasinya, pilih di daftar yang muncul, tekan Izinkan, lalu kembali ke tugas ini.",
                )
            }
        };
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(notice("bahan-belum-ada", &Notice::new(Tone::Attention, told)))
            .child(div().flex().child(next))
            .child(muted("bahan-bantuan", help))
    }

    /// Yang perlu diketahui sebelum tugas model bisa dijalankan.
    fn model_hint(&self, board: &Board, task: &Task) -> Option<Notice> {
        let has_cloud = board.models.iter().any(|model| model.cloud.is_some());
        match (self.chosen_cloud(), self.chosen_local()) {
            (Some(_), _) if !board.is_cloud_allowed => Some(cloud_off()),
            (None, None) if has_cloud && !board.is_cloud_allowed => Some(cloud_off()),
            _ if let Next::Price(model) = next(task.template.kind(), self.chosen_cloud(), board) => {
                Some(Notice::new(Tone::Attention, no_price(model)))
            }
            (None, None) if has_cloud => {
                Some(Notice::new(Tone::Info, "Pilih model yang mengerjakan tugas ini."))
            }
            (None, None) => Some(text::app_error(&AppError::NoModel)),
            _ if task.status == TaskStatus::RevisionRequested => {
                let text = "Catatan peninjau dan hasil sebelumnya ikut dikirim ke model saat tugas ini dijalankan lagi.";
                Some(Notice::new(Tone::Info, text))
            }
            _ => None,
        }
    }

    /// Yang akan mengerjakan tugas ini, atau yang sudah mengerjakannya.
    fn runner(&self, board: &Board, task: &Task, last: Option<&Run>) -> String {
        if task.template.kind() == ExecutionKind::Rules {
            return "Aturan lokal · 0 token".into();
        }
        let is_waiting = task.status == TaskStatus::Draft || is_startable(task);
        if let Some(run) = last.filter(|run| !is_waiting && run.route != Route::Rules) {
            let unnamed = if run.route == Route::Cloud { "Model cloud" } else { "Model lokal" };
            let made_by = run.calls.last().map(|call| text::model_of(call, &board.models));
            return made_by.unwrap_or_else(|| unnamed.into());
        }
        match (self.chosen_cloud(), self.chosen_local()) {
            (Some(model), _) => text::connection(model),
            (None, Some(model)) if model.scope == SIMULATION => {
                format!("{} · bukan model sungguhan", model.title)
            }
            (None, Some(model)) => format!("{} · di perangkat ini", model.title),
            (None, None) if board.models.iter().any(|model| model.cloud.is_some()) => "Belum dipilih".into(),
            (None, None) => "Belum ada model".into(),
        }
    }

    pub(crate) fn model_choice(&self, board: &Board, cx: &mut Context<Self>) -> Div {
        let chosen = self.chosen_cloud().map(|model| &model.id);
        let chosen_local = self.chosen_local().map(|model| &model.model_ref);
        let local = board.local.iter().enumerate().map(|(index, model)| {
            let choice = Choice::Local(model.model_ref.clone());
            radio(
                format!("model-lokal-{index}"),
                model.title.clone(),
                chosen_local == Some(&model.model_ref),
                cx.listener(move |shell, _, _, cx| shell.choose_model(choice.clone(), cx)),
            )
        });
        let local: Vec<_> = local.collect();
        let clouds = board.models.iter().filter(|model| model.cloud.is_some()).enumerate();
        let clouds = clouds.map(|(index, model)| {
            let choice = Choice::Cloud(model.id.clone());
            let option = radio(
                format!("model-cloud-{index}"),
                text::connection(model),
                chosen == Some(&model.id),
                cx.listener(move |shell, _, _, cx| shell.choose_model(choice.clone(), cx)),
            );
            match &self.desk {
                Some(desk) if index == 0 => option.focused_by(&desk.first_model),
                _ => option,
            }
        });
        let clouds: Vec<_> = clouds.collect();
        labelled("model-label", "Pilih model", group("model", "Pilih model").children(local).children(clouds))
    }

    fn task_actions(
        &self,
        desk: &Desk,
        opened: &OpenedWorkspace,
        task: &Task,
        last: Option<&Run>,
        cx: &mut Context<Self>,
    ) -> Div {
        let is_ready = self.busy.is_none();
        // Selama bahannya belum ada, membacanya yang didahulukan.
        let is_lacking = self.lack(&opened.board).is_some_and(|lack| lack.target_id.is_some());
        let look = if is_lacking { Look::Secondary } else { Look::Primary };
        let actions = div().flex().flex_wrap().gap_3();
        let actions = match task.status {
            _ if is_startable(task) => {
                actions.children(self.start_buttons(task, &opened.board, last.is_some(), look, cx))
            }
            TaskStatus::Queued | TaskStatus::Running => {
                let id = last.map(|run| run.id.clone()).unwrap_or_default();
                actions.child(button(
                    "batalkan-run",
                    "Hentikan pengerjaan",
                    Look::Secondary,
                    is_ready,
                    cx.listener(move |shell, _, window, cx| shell.cancel_run(id.clone(), window, cx)),
                ))
            }
            _ => actions,
        };
        let editable = task.clone();
        let is_asking = desk.asking.as_ref() == Some(&task.id);
        actions
            .when(is_schedulable(&opened.board), |actions| {
                actions.child(button(
                    "jadwalkan-tugas",
                    "Jadwalkan",
                    Look::Secondary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.schedule_task(window, cx)),
                ))
            })
            .when(task.status.is_editable(), |actions| {
                actions.child(button(
                    "ubah-tugas",
                    "Ubah",
                    Look::Secondary,
                    is_ready,
                    cx.listener(move |shell, _, window, cx| {
                        shell.write_task(Some(editable.clone()), window, cx);
                    }),
                ))
            })
            .when(task.status.can_become(TaskStatus::Archived), |actions| {
                actions.child(button(
                    "arsip-tugas",
                    if is_asking { "Ya, arsipkan" } else { "Arsipkan" },
                    Look::Plain,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.archive_task(window, cx)),
                ))
            })
            .when(!matches!(task.status, TaskStatus::Queued | TaskStatus::Running), |actions| {
                let target =
                    Target::Task { id: task.id.clone(), title: task.title.clone(), version: task.version };
                actions.child(self.delete_button("hapus-tugas".into(), &task.title, target, cx))
            })
    }

    /// Cuplikan yang akan dikirim, atau yang sudah dikirim bila tugasnya tidak bisa diubah lagi.
    fn excerpt_list(&self, task: &Task, cx: &mut Context<Self>) -> Div {
        let is_editable = task.status.is_editable();
        let excerpts = self.excerpts();
        let rows = excerpts.iter().enumerate().map(|(index, excerpt)| {
            source_row(index, excerpt).when(is_editable, |row| {
                row.child(
                    button(
                        format!("lepas-{index}"),
                        "Lepas",
                        Look::Plain,
                        self.busy.is_none(),
                        cx.listener(move |shell, _, _, cx| shell.drop_excerpt(index, cx)),
                    )
                    .aria_label(format!("Lepas {}", name_of(excerpt))),
                )
            })
        });
        let rows: Vec<_> = rows.collect();
        div()
            .flex()
            .flex_col()
            .gap_2()
            .child(muted("sumber-label", "Bahan dari dokumen"))
            .when(rows.is_empty(), |list| list.child(line("tanpa-sumber", "Belum ada cuplikan.")))
            .children(rows)
            .when(is_editable, |list| {
                list.child(div().flex().child(button(
                    "tambah-cuplikan",
                    "Tambah cuplikan",
                    Look::Secondary,
                    self.busy.is_none(),
                    cx.listener(|shell, _, window, cx| {
                        shell.turn_to(crate::shell::Page::Knowledge, window, cx);
                    }),
                )))
            })
    }

    fn result(&self, desk: &Desk, task: &Task, runs: &[Run], index: usize, cx: &mut Context<Self>) -> Div {
        let run = &runs[index];
        let number = runs.len() - index;
        let agents = self.opened().map(|opened| opened.office.agents.as_slice()).unwrap_or_default();
        let lack = self.board().and_then(|board| self.lack(board));
        // Usulan yang ditulis tanpa isi aplikasinya hanya melahirkan tugas lain yang juga tanpa bahan.
        let orders = run.result.as_ref().filter(|_| lack.is_none());
        let orders = orders.map(|text| proposed_orders(text, agents)).unwrap_or_default();
        let delegated = run.id.clone();
        let is_reviewing = is_reviewable(task, runs, index);
        let checked = check_of(runs, index);
        let detail = self.board().and_then(|board| board.detail.as_ref());
        let is_stuck = run.result.as_deref().is_some_and(|text| stuck(text).is_some());
        let is_plain = !is_stuck
            && task.template == Template::General
            && detail.is_some_and(|detail| detail.report.is_none() && detail.sight.is_none());
        let can_go_on = is_plain && !lack.is_some_and(|lack| lack.target_id.is_none());
        // Selama aplikasinya masih bisa dibaca, itulah langkah berikutnya.
        let accepting =
            if lack.is_some_and(|lack| lack.target_id.is_some()) { Look::Secondary } else { Look::Primary };
        let is_settled = detail.is_some_and(|detail| detail.can_go_on)
            && run.review.as_ref().is_some_and(|review| review.decision == Decision::Approved)
            && self.may(Ability::ChangeWork);
        let (going, settled) = (run.id.clone(), run.id.clone());
        let copied = run.result.clone().or_else(|| run.partial.clone()).unwrap_or_default();
        let save = |id_text: String, label: String, form, cx: &mut Context<Self>| {
            let (title, run_id) = (task.title.clone(), run.id.clone());
            let save = cx.listener(move |shell, _, window, cx| {
                shell.save_result(&title, run_id.clone(), form, window, cx);
            });
            button(id_text, label, Look::Plain, self.busy.is_none(), save)
        };
        // Lebih dari ini tombolnya menutupi hasilnya. Seluruh hasilnya tetap bisa disimpan.
        const TABLES: usize = 6;
        let count = run.result.as_deref().map_or(0, |text| tables(text).len()).min(TABLES);
        let saves = (0..count).map(|at| {
            let label = if count == 1 {
                "Simpan tabel (CSV)".into()
            } else {
                format!("Simpan tabel {} (CSV)", at + 1)
            };
            save(format!("simpan-tabel-{at}"), label, ResultForm::Table(at), cx)
        });
        let saves: Vec<_> = saves.collect();
        let id = run.id.clone();
        let review = |id_text: &'static str, label, look, decision, cx: &mut Context<Self>| {
            let id = id.clone();
            button(
                id_text,
                label,
                look,
                self.busy.is_none(),
                cx.listener(move |shell, _, window, cx| shell.review(id.clone(), decision, window, cx)),
            )
        };
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(
                        heading(
                            "hasil-judul",
                            if run.is_check {
                                "Catatan QA".to_owned()
                            } else {
                                format!("Hasil pengerjaan {number}")
                            },
                        )
                        .flex_1(),
                    )
                    .when(run.result.is_some() || run.partial.is_some(), |row| {
                        row.child(button(
                            "salin-hasil",
                            "Salin",
                            Look::Plain,
                            true,
                            cx.listener(move |_, _, _, cx| {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied.clone()));
                            }),
                        ))
                    })
                    .when(run.result.is_some() && self.can_read_aloud(), |row| {
                        let run_id = run.id.clone();
                        row.child(button(
                            "bacakan-hasil",
                            "Bacakan",
                            Look::Plain,
                            true,
                            cx.listener(move |shell, _, window, cx| {
                                shell.read_aloud(run_id.clone(), window, cx);
                            }),
                        ))
                    })
                    .when(run.result.is_some(), |row| {
                        row.child(save(
                            "simpan-hasil".into(),
                            "Simpan ke file".into(),
                            ResultForm::Text,
                            cx,
                        ))
                    }),
            )
            .when(run.partial.is_some(), |result| {
                let text = "Terpotong. Bagian ini sempat diterima sebelum modelnya berhenti, jadi tidak bisa \
                            disetujui atau dijadikan workflow.";
                result.child(notice("terpotong", &Notice::new(Tone::Attention, text)))
            })
            .when(is_stuck, |result| {
                let text = "Agennya belum bisa menyelesaikan tugas ini. Penjelasannya di bawah, dan belum ada hasil yang \
                            perlu disetujui.";
                result.child(notice("belum-bisa", &Notice::new(Tone::Attention, text)))
            })
            .children(checked.as_ref().map(|checked| notice("diperiksa-qa", checked)))
            .child(match run.result.as_ref().or(run.partial.as_ref()) {
                Some(result) => passage("hasil", shown(result))
                    .p_4()
                    .rounded(px(theme::RADIUS_INSET))
                    .bg(theme::now().muted),
                None => muted("tanpa-hasil", "Pengerjaan ini tidak menghasilkan apa pun."),
            })
            .when(!saves.is_empty(), |result| {
                result.child(div().flex().flex_wrap().gap_3().children(saves))
            })
            .when(!run.sources.is_empty(), |result| {
                let rows = run.sources.iter().enumerate().map(|(index, source)| source_row(index, source));
                let rows: Vec<_> = rows.collect();
                result.child(
                    div()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child(muted("hasil-sumber", "Dibuat dari cuplikan ini"))
                        .children(rows),
                )
            })
            .children(self.plan_offer(run, is_reviewing, cx))
            .when(is_reviewing, |result| {
                result
                    .when(!orders.is_empty(), |result| {
                        let rows = ORDER_ROWS.into_iter().zip(&orders).map(|(id, (agent, text))| {
                            passage(id, format!("{}: {}", spelled(agent), shown(text)).into())
                        });
                        let rows: Vec<_> = rows.collect();
                        result.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_2()
                                .child(muted("usulan-tugas", "Diusulkan untuk agen lain"))
                                .children(rows)
                                .child(div().flex().child(button(
                                    "setujui-tugaskan",
                                    "Setujui dan tugaskan",
                                    Look::Secondary,
                                    self.busy.is_none(),
                                    cx.listener(move |shell, _, window, cx| {
                                        shell.delegate(delegated.clone(), window, cx);
                                    }),
                                ))),
                        )
                    })
                    .child(desk.note.clone())
                    .children(self.talk_button("bicara-catatan", &desk.note, cx))
                    .children(self.phrase_button("frasa-catatan", &desk.note, cx))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_3()
                            .when(!is_stuck, |row| {
                                row.child(review("setujui", "Setujui hasil", accepting, Decision::Approved, cx))
                            })
                            .when(can_go_on, |row| {
                                row.child(button(
                                    "setujui-kerjakan",
                                    "Setujui dan kerjakan",
                                    Look::Secondary,
                                    self.busy.is_none(),
                                    cx.listener(move |shell, _, window, cx| {
                                        shell.accept_and_go_on(going.clone(), window, cx);
                                    }),
                                ))
                            })
                            .child(review(
                                "minta-revisi",
                                if is_stuck { "Kirim dan kerjakan lagi" } else { "Minta revisi" },
                                // Bila aplikasinya masih bisa dibaca, itulah langkah berikutnya.
                                if is_stuck && lack.is_none() { Look::Primary } else { Look::Secondary },
                                Decision::RevisionRequested,
                                cx,
                            )),
                    )
                    .child(muted(
                        "setujui-bantuan",
                        if is_stuck {
                            "Tulis yang dibutuhkan agennya di catatan. Tugas ini langsung dikerjakan lagi dengan catatan \
                             itu."
                        } else if can_go_on {
                            "Setujui hasil menutup tugas ini. Setujui dan kerjakan juga membuat tugas lanjutan yang \
                             mengerjakan isinya. COSMUS tidak menerbitkan atau mengirim apa pun."
                        } else {
                            "Persetujuan hanya menandai hasil ini selesai. COSMUS tidak menerbitkan atau mengirim apa \
                             pun."
                        },
                    ))
            })
            .when(is_settled, |result| {
                result
                    .child(div().flex().child(button(
                        "kerjakan-isi",
                        "Kerjakan isinya",
                        Look::Secondary,
                        self.busy.is_none(),
                        cx.listener(move |shell, _, window, cx| shell.go_on(settled.clone(), window, cx)),
                    )))
                    .child(muted(
                        "kerjakan-bantuan",
                        "Tugas ini sudah selesai. Bila hasilnya masih berupa rencana, tombol ini membuat tugas lanjutan \
                         yang mengerjakan isinya.",
                    ))
            })
    }

    /// Jawaban model baru menjadi workflow lewat tombol ini, dan tetap harus ditinjau sesudahnya. Yang tidak bisa dipakai
    /// tetap berupa hasil tugas, dengan sebabnya.
    fn plan_offer(&self, run: &Run, is_reviewing: bool, cx: &mut Context<Self>) -> Option<Div> {
        let board = self.board()?;
        let sight = sight_of(board)?;
        run.result.as_ref().filter(|_| self.may(Ability::Automate) && self.offers(Part::Apps))?;
        if let Some(id) = run.workflow_id.clone() {
            return Some(div().flex().child(button(
                "lihat-workflow",
                "Lihat workflow-nya",
                Look::Secondary,
                true,
                cx.listener(move |shell, _, window, cx| shell.open_workflow(id.clone(), window, cx)),
            )));
        }
        let id = run.id.clone();
        let steps = match board.plans.iter().find(|(known, _)| *known == run.id).map(|(_, plan)| *plan) {
            Some(Ok(steps)) => steps,
            Some(Err(wrong)) => {
                let repair = button(
                    "perbaiki-usulan",
                    "Minta diperbaiki",
                    Look::Primary,
                    self.busy.is_none(),
                    cx.listener(move |shell, _, window, cx| shell.repair_plan(id.clone(), wrong, window, cx)),
                );
                let broken = div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(notice("usulan-rusak", &text::app_error(&AppError::Suggestion(wrong))));
                return Some(broken.when(is_reviewing, |broken| {
                    broken
                        .child(muted(
                            "perbaiki-bantuan",
                            "Sebabnya dikirim sebagai catatan revisi. Modelnya baru dipanggil saat tugas ini Anda \
                             jalankan lagi.",
                        ))
                        .child(div().flex().child(repair))
                }));
            }
            None => {
                let text = "Daftar yang dipakai usulan ini sudah tidak disimpan, jadi tidak bisa dijadikan workflow \
                            lagi. Minta usulan baru dari halaman Workflow.";
                return Some(div().child(muted("usulan-hilang", text)));
            }
        };
        let text = format!(
            "Usulan {steps} langkah untuk {}. Sebagai workflow, setiap langkahnya bisa Anda baca dan ubah dulu. Belum ada \
             yang dijalankan.",
            spelled(&sight.app)
        );
        Some(div().flex().flex_col().gap_3().child(line("usulan-bantuan", text)).child(div().flex().child(
            button(
                "jadikan-workflow",
                "Jadikan workflow",
                Look::Primary,
                self.busy.is_none(),
                cx.listener(move |shell, _, window, cx| shell.accept_plan(id.clone(), window, cx)),
            ),
        )))
    }

    fn runs(&self, runs: &[Run], cx: &mut Context<Self>) -> Div {
        let rows = runs.iter().enumerate().map(|(index, run)| {
            let number = runs.len() - index;
            let kind = if run.is_check { "Pemeriksaan QA" } else { "Pengerjaan" };
            let id = run.id.clone();
            let when = text::when(run.finished_at_ms.unwrap_or(run.queued_at_ms));
            let reviewed = run.review.as_ref().map(|review| {
                let verb = match review.decision {
                    Decision::Approved => "Disetujui",
                    Decision::RevisionRequested => "Diminta revisi",
                };
                let note = if review.note.is_empty() { String::new() } else { format!(": {}", review.note) };
                format!("{verb} oleh {}{note}", review.reviewer)
            });
            div()
                .id(("pengerjaan", index))
                .role(Role::Group)
                .aria_label(format!("{kind} {number}"))
                .flex()
                .items_center()
                .gap_3()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap_3()
                                .child(line("nomor", format!("{kind} {number}")))
                                .child(chip("status", &text::run_status(run.status)))
                                .child(muted("waktu", when))
                                .child(muted("pemakaian", usage_of(run))),
                        )
                        .children(text::run_failure(run).map(|text| line("galat", text)))
                        .children(reviewed.map(|text| muted("tinjauan", shown(&text).into_owned()))),
                )
                .when(run.result.is_some() || run.partial.is_some(), |row| {
                    row.child(
                        button(
                            format!("hasil-{number}"),
                            match (run.is_check, run.result.is_some()) {
                                (true, _) => "Lihat catatan",
                                (false, true) => "Lihat hasil",
                                (false, false) => "Lihat yang diterima",
                            },
                            Look::Plain,
                            true,
                            cx.listener(move |shell, _, _, cx| shell.show_run(id.clone(), cx)),
                        )
                        .aria_label(format!("Lihat hasil pengerjaan {number}")),
                    )
                })
        });
        let rows: Vec<_> = rows.collect();
        let task = self.chosen_task().map(|task| task.id.clone()).unwrap_or_default();
        panel()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div().flex().items_center().child(heading("pengerjaan-judul", "Pengerjaan").flex_1()).child(
                    button(
                        "lihat-pemakaian",
                        "Lihat pemakaian token",
                        Look::Plain,
                        true,
                        cx.listener(move |shell, _, window, cx| {
                            shell.show_usage_of(task.clone(), window, cx)
                        }),
                    ),
                ),
            )
            .children(rows)
    }

    fn history(&self, board: &Board) -> Div {
        let changes = board.detail.as_ref().map(|detail| detail.history.as_slice()).unwrap_or_default();
        let rows = changes.iter().enumerate().map(|(index, change)| {
            div()
                .id(("riwayat", index))
                .flex()
                .gap_3()
                .child(muted("waktu", text::when(change.at_ms)).flex_none().w(px(160.)))
                .child(line("alasan", text::change_reason(&change.reason)))
        });
        panel()
            .flex()
            .flex_col()
            .gap_2()
            .child(heading("riwayat-judul", "Riwayat status"))
            .children(rows.collect::<Vec<_>>())
    }
}

impl Shell {
    /// Tanggal hari ini di perangkat ini.
    fn today(&self) -> String {
        today(self.feed.app.now_ms(), &local_zone()).unwrap_or_default()
    }
}

/// Yang semua katanya ada di judul atau instruksi. Yang belum selesai diurutkan menurut prioritas lalu tenggat, dan
/// sisanya tetap menurut kapan dibuat.
/// Hasilnya sudah ada, tetapi belum sampai ke tinjauan.
fn stage_of(board: &Board) -> Option<Notice> {
    let text = match board.detail.as_ref()?.history.first()?.reason.as_str() {
        "work.handed" => "Hasilnya sudah ada dan menunggu diperiksa QA.",
        "check.returned" => "QA meminta perbaikan, jadi tugas ini dikerjakan sekali lagi.",
        _ => return None,
    };
    Some(Notice::new(Tone::Info, text))
}

/// Kata QA tentang hasil pengerjaan ini. Yang diperiksa selalu hasil terakhir sebelum pemeriksaannya.
fn check_of(runs: &[Run], index: usize) -> Option<Notice> {
    let is_work = |run: &&Run| !run.is_check && run.result.is_some();
    if !is_work(&runs.get(index)?) {
        return None;
    }
    let after = runs[..index].iter().rev().take_while(|run| !is_work(run));
    let words = after.filter(|run| run.is_check).find_map(|run| run.result.as_deref())?;
    Some(match verdict(words) {
        Verdict::Good => Notice::new(Tone::Good, "Sudah diperiksa QA: layak."),
        Verdict::Fix(notes) | Verdict::Unclear(notes) => {
            Notice::new(Tone::Attention, format!("Catatan QA: {}", shown(notes)))
        }
    })
}

fn found<'a>(tasks: &'a [Task], query: &str) -> Vec<&'a Task> {
    let words: Vec<_> = query.split_whitespace().map(str::to_lowercase).collect();
    let is_meant = |task: &&Task| {
        words.is_empty() || {
            let text = format!("{}\n{}", task.title, task.instructions).to_lowercase();
            words.iter().all(|word| text.contains(word))
        }
    };
    let mut found: Vec<_> = tasks.iter().filter(is_meant).collect();
    found.sort_by_key(|task| {
        let is_open = task.status != TaskStatus::Approved;
        let rank = match task.priority {
            Priority::High if is_open => 0,
            Priority::Low if is_open => 2,
            _ => 1,
        };
        let due = task.due_on.as_deref().filter(|_| is_open);
        (rank, due.is_none(), due)
    });
    found
}

/// Tenggat dan prioritas yang bukan bawaan.
fn terms_of(task: &Task, today: &str) -> Option<Notice> {
    let is_late = |due: &str| due < today && task.status != TaskStatus::Approved;
    let due = task.due_on.as_deref();
    let mut said = Vec::new();
    if let Some(due) = due {
        said.push(format!("{} {}", if is_late(due) { "Lewat tenggat" } else { "Tenggat" }, text::day(due)));
    }
    if task.priority != Priority::Normal {
        said.push(format!("Prioritas {}", text::task_priority(task.priority).to_lowercase()));
    }
    let tone = if due.is_some_and(is_late) { Tone::Attention } else { Tone::Info };
    (!said.is_empty()).then(|| Notice::new(tone, said.join(" · ")))
}

fn cloud_off() -> Notice {
    let refused = AppError::Store(StoreError::Egress(EgressRefusal::CloudOff));
    Notice::new(Tone::Attention, text::app_error(&refused).text)
}

const fn is_startable(task: &Task) -> bool {
    matches!(task.status, TaskStatus::Ready | TaskStatus::RevisionRequested)
}

fn status_of(task: &Task) -> Notice {
    if task.is_blocked() && is_startable(task) {
        return Notice::new(Tone::Attention, "Menunggu tugas lain");
    }
    text::standing_of(task)
}

fn usage_of(run: &Run) -> String {
    let is_waiting = run.calls.is_empty() && matches!(run.status, RunStatus::Queued | RunStatus::Running);
    if is_waiting {
        return String::new();
    }
    let calls: Vec<_> = run.calls.iter().map(|call| text::usage(Some(call))).collect();
    if calls.is_empty() { text::usage(None) } else { calls.join(", ") }
}

/// `catatan, versi 1, karakter 1 sampai 20`
fn name_of(source: &UsedSource) -> String {
    if source.is_gone {
        return "Dokumen yang sudah dihapus".into();
    }
    let (start, end) = (source.source.start + 1, source.source.end);
    format!(
        "{}, versi {}, karakter {} sampai {}",
        source.title,
        source.number,
        text::number(start as i64),
        text::number(end as i64)
    )
}

fn source_row(index: usize, source: &UsedSource) -> Stateful<Div> {
    let preview: String = source.text.split_whitespace().collect::<Vec<_>>().join(" ");
    div()
        .id(("sumber", index))
        .role(Role::Group)
        .aria_label(name_of(source))
        .flex()
        .items_center()
        .gap_3()
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(line("nama", name_of(source)))
                .child(muted("isi", shown(&preview).into_owned()).truncate()),
        )
}

pub(crate) fn labelled(id: &'static str, label: &'static str, content: impl IntoElement) -> Div {
    div().flex().flex_col().gap_2().child(muted(id, label)).child(content)
}

/// Pilihan yang berdiri sendiri, bisa lebih dari satu.
pub(crate) fn check_box(
    id: String,
    label: impl Into<gpui::SharedString>,
    is_on: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Control {
    button(id, label, if is_on { Look::Chosen } else { Look::Secondary }, true, on_click)
        .role(Role::CheckBox)
        .aria_toggled(is_on.into())
}

pub(crate) fn radio(
    id: String,
    label: impl Into<gpui::SharedString>,
    is_chosen: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut gpui::Window, &mut gpui::App) + 'static,
) -> Control {
    button(id, label, if is_chosen { Look::Chosen } else { Look::Secondary }, true, on_click)
        .role(Role::RadioButton)
        .aria_toggled(is_chosen.into())
}

/// Yang terlihat di aplikasinya, bila tugas yang dipilih menyusun langkah.
pub(crate) fn sight_of(board: &Board) -> Option<&AppSight> {
    board.detail.as_ref()?.sight.as_ref()
}
