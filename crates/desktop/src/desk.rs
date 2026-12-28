//! Meja kerja ruang kerja yang terbuka: isian, pilihan, dan command-nya. Gambarnya ada di `tasks.rs`, `knowledge.rs`,
//! `usage.rs`, dan `safekeeping.rs`. Bagian Workflow ada di `flows.rs`, dan bagian Inbox di `inbox.rs`.

use std::{collections::HashMap, path::PathBuf, sync::Arc};

use cosmus_app_core::{
    AppError, AppGrant, AppService, Board, Continued, Errand, HandedOut, Hit, Imported, Model, ModelProfile,
    NewReview, OpenedWorkspace, PAGE_CHARS, Part, ResultForm, Run, Source, StoreError, SuggestError, Task,
    TaskDraft, Terms, UsedSource, View, app_to_read, is_date, new_id,
    rules::{
        Ability, Decision, INSTRUCTION_CHARS, NOTE_CHARS, Priority, Role, Route, TITLE_CHARS, TaskStatus,
        Template,
    },
    shown,
};
use gpui::{
    App, Context, Entity, FocusHandle, Focusable, PathPromptOptions, Subscription, Window, prelude::*,
};

use crate::{
    connections::Link,
    crew::CrewDesk,
    feed::Feed,
    flows::FlowDesk,
    guests::GuestsDesk,
    history::HistoryDesk,
    inbox::InboxDesk,
    models::ModelsDesk,
    phrases::PhraseDesk,
    removal::{Removal, Target},
    sending::Sending,
    services::ServicesDesk,
    shell::{Page, Shell},
    telegram::BotDesk,
    text::{self, Notice, Tone},
    text_field::{Kind, Submitted, TextField},
};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Sebanyak ini teks sebelum temuan ikut tampil.
const BEFORE_HIT: usize = 200;
const QUERY_CHARS: usize = 200;

/// Ada selama ruang kerjanya terbuka, juga saat layar terkunci, supaya yang sedang ditulis tidak hilang. Dibuang saat
/// ruang kerja ditutup atau akunnya berganti.
pub(crate) struct Desk {
    pub workspace_id: String,
    pub project_name: Entity<TextField>,
    pub title: Entity<TextField>,
    pub instructions: Entity<TextField>,
    /// Tenggat tugas yang ditulis, atau kosong.
    pub due: Entity<TextField>,
    /// Kata yang menyaring daftar tugas.
    pub find: Entity<TextField>,
    pub note: Entity<TextField>,
    pub query: Entity<TextField>,
    pub reader: Entity<TextField>,
    /// Versi dan awal bagian yang sedang ada di `reader`.
    read: Option<(String, usize)>,
    pub is_naming_project: bool,
    pub form: Option<Form>,
    /// Cuplikan yang dipilih untuk tugas, menurut ID tugasnya.
    picked: HashMap<String, Vec<UsedSource>>,
    /// Pengerjaan yang hasilnya ditampilkan. `None` berarti yang terbaru.
    pub shown_run: Option<String>,
    /// Yang akan diarsipkan, dibatalkan, atau dihapus bila tombolnya ditekan sekali lagi.
    pub asking: Option<String>,
    /// Yang akan dihapus sesudah akibatnya dibaca.
    pub removal: Option<Removal>,
    /// Nama yang diketik ulang untuk penghapusan yang besar.
    pub typed_name: Entity<TextField>,
    /// Penghapusan ruang kerja sedang ditanyakan.
    pub is_leaving: bool,
    pub shows_archive: bool,
    /// Rentang hari di halaman Pemakaian.
    pub days: Option<i64>,
    pub link: Link,
    pub models: ModelsDesk,
    pub services: ServicesDesk,
    pub guests: GuestsDesk,
    pub phrases: PhraseDesk,
    /// Model yang dipilih untuk mengerjakan tugas. `None` berarti model lokal yang pertama.
    pub model: Option<Choice>,
    /// Pilihan model cloud yang pertama di rincian tugas.
    pub first_model: FocusHandle,
    /// Tugas yang pratinjaunya dibuka begitu halamannya terbaca.
    pub previews: Option<String>,
    pub sending: Option<Sending>,
    pub flows: FlowDesk,
    pub inbox: InboxDesk,
    pub bot: BotDesk,
    pub crew: CrewDesk,
    pub history: HistoryDesk,
    /// Contoh yang terhenti di tengah dilanjutkan, bukan digandakan.
    example_key: String,
    _subscriptions: Vec<Subscription>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Choice {
    /// `model_ref` model di perangkat ini.
    Local(String),
    /// ID koneksi cloud.
    Cloud(String),
}

/// Tugas yang sedang ditulis.
#[derive(Clone)]
pub(crate) struct Form {
    /// ID dan versi tugas yang diubah. `None` untuk tugas baru.
    pub task: Option<(String, i64)>,
    pub template: Template,
    pub agent_id: Option<String>,
    pub waits_for: Vec<String>,
    /// Hanya berarti selama ada yang ditunggu.
    pub starts_itself: bool,
    pub priority: Priority,
    /// Aplikasi yang disebut tugasnya dibaca dulu.
    pub reads_first: bool,
}

/// Kolom perintah untuk agen, yang juga boleh diisi dengan bicara.
fn commanding(
    id: &'static str,
    label: &'static str,
    placeholder: &'static str,
    chars: usize,
    rows: usize,
    cx: &mut Context<Shell>,
) -> Entity<TextField> {
    cx.new(|cx| TextField::new(id, Kind::Lines, label, placeholder, chars, cx).rows(rows).takes_speech())
}

impl Desk {
    fn new(workspace_id: String, window: &mut Window, cx: &mut Context<Shell>) -> Self {
        let field = |id, kind, label, placeholder, chars, rows, cx: &mut Context<Shell>| {
            cx.new(|cx| TextField::new(id, kind, label, placeholder, chars, cx).rows(rows))
        };
        let project_name =
            field("nama-proyek", Kind::Text, "Nama proyek", "Nama proyek baru", TITLE_CHARS, 1, cx);
        let title = field("judul-tugas", Kind::Text, "Judul tugas", "Judul tugas", TITLE_CHARS, 1, cx);
        let instructions = commanding(
            "instruksi",
            "Instruksi",
            "Apa yang harus dikerjakan, dan seperti apa hasil yang baik?",
            INSTRUCTION_CHARS,
            8,
            cx,
        );
        let due = field("tenggat", Kind::Text, "Tenggat", "2026-12-31, atau kosongkan", 10, 1, cx);
        let find = field("cari-tugas", Kind::Text, "Cari tugas", "Cari tugas", QUERY_CHARS, 1, cx);
        let note = commanding(
            "catatan",
            "Catatan untuk hasil ini",
            "Catatan untuk agennya. Wajib diisi bila minta dikerjakan lagi.",
            NOTE_CHARS,
            3,
            cx,
        );
        let query = field("cari", Kind::Text, "Cari di dokumen", "Cari di dokumen", QUERY_CHARS, 1, cx);
        let typed_name =
            field("nama-hapus", Kind::Text, "Nama yang akan dihapus", "Ketik namanya", TITLE_CHARS, 1, cx);
        let reader = field("bacaan", Kind::Reader, "Isi dokumen", "Dokumen ini kosong.", PAGE_CHARS, 18, cx);
        let subscriptions = vec![
            cx.subscribe_in(&project_name, window, |shell, _, _: &Submitted, window, cx| {
                shell.create_project(window, cx);
            }),
            cx.subscribe_in(&query, window, |shell, _, _: &Submitted, window, cx| shell.search(window, cx)),
            cx.observe(&find, |_, _, cx| cx.notify()),
        ];
        Self {
            workspace_id,
            project_name,
            title,
            instructions,
            due,
            find,
            note,
            query,
            reader,
            read: None,
            is_naming_project: false,
            form: None,
            picked: HashMap::new(),
            shown_run: None,
            asking: None,
            removal: None,
            typed_name,
            is_leaving: false,
            shows_archive: false,
            days: None,
            link: Link::new(cx),
            models: ModelsDesk::default(),
            services: ServicesDesk::new(cx),
            guests: GuestsDesk::new(cx),
            phrases: PhraseDesk::new(cx),
            model: None,
            first_model: cx.focus_handle(),
            previews: None,
            sending: None,
            flows: FlowDesk::new(cx),
            inbox: InboxDesk::new(cx),
            bot: BotDesk::new(cx),
            crew: CrewDesk::new(cx),
            history: HistoryDesk::new(cx),
            example_key: new_id(),
            _subscriptions: subscriptions,
        }
    }
}

impl Shell {
    pub(crate) fn opened(&self) -> Option<&OpenedWorkspace> {
        self.snapshot()?.opened.as_ref()
    }

    pub(crate) fn board(&self) -> Option<&Arc<Board>> {
        self.opened().map(|opened| &opened.board)
    }

    pub(crate) fn may(&self, ability: Ability) -> bool {
        self.opened().and_then(|opened| Role::parse(&opened.role)).is_some_and(|role| role.can(ability))
    }

    /// Tugas yang dipilih di halaman Tugas.
    pub(crate) fn chosen_task(&self) -> Option<&Task> {
        let board = self.board()?;
        board.tasks.iter().find(|task| Some(&task.id) == board.view.task_id.as_ref())
    }

    /// Menyamakan meja dengan ruang kerja yang terbuka.
    pub(crate) fn sync_desk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(snapshot) = self.reading.as_ref().ok() else {
            self.desk = None;
            return;
        };
        if snapshot.status.state.is_live() && snapshot.status.lock.is_some() {
            return;
        }
        let Some(opened) = &snapshot.opened else {
            self.desk = None;
            return;
        };
        let board = opened.board.clone();
        if self.desk.as_ref().is_none_or(|desk| desk.workspace_id != opened.id) {
            self.desk = Some(Desk::new(opened.id.clone(), window, cx));
        }
        let Some(desk) = &mut self.desk else { return };
        let read = board.view.reading.clone();
        if desk.read != read {
            let text = board.reading.as_ref().map(|reading| shown(&reading.text)).unwrap_or_default();
            desk.reader.update(cx, |field, cx| field.set_text(&text, window, cx));
            desk.read = read;
        }
    }

    // Yang sedang dilihat

    /// Mengubah yang dilihat. Bila pembacaan sebelumnya belum selesai, yang terakhir yang berlaku.
    pub(crate) fn look(
        &mut self,
        change: impl FnOnce(&mut View),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self.next_view.clone().or_else(|| self.board().map(|board| board.view.clone()));
        let Some(mut view) = current else { return };
        change(&mut view);
        self.next_view = Some(view);
        if !self.is_looking {
            self.look_next(window, cx);
        }
    }

    fn look_next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.next_view.clone() else { return };
        self.is_looking = true;
        let (feed, wanted) = (self.feed.clone(), view.clone());
        let job = self.runtime.spawn_blocking(move || {
            let result = feed.app.look(wanted);
            feed.refresh();
            result
        });
        cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |shell, window, cx| {
                shell.is_looking = false;
                let latest = shell.feed.latest();
                shell.show(latest, window, cx);
                if let Ok(Err(error)) = &result {
                    shell.note(error);
                }
                if matches!(result, Ok(Ok(()))) && shell.next_view.as_ref() != Some(&view) {
                    shell.look_next(window, cx);
                } else {
                    shell.next_view = None;
                    shell.resume_preview(window, cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Menjalankan command dan menjelaskan kegagalannya.
    pub(crate) fn act<T: Send + 'static>(
        &mut self,
        busy: &'static str,
        work: impl FnOnce(&AppService) -> Result<T, AppError> + Send + 'static,
        then: impl FnOnce(&mut Self, T, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work = move |feed: &crate::feed::Feed| work(&feed.app);
        let then = move |shell: &mut Self, result, window: &mut Window, cx: &mut Context<Self>| match result {
            Ok(value) => then(shell, value, window, cx),
            Err(error) => shell.note(&error),
        };
        self.run(busy, work, then, window, cx);
    }

    // Proyek

    pub(crate) fn choose_project(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_choices(window, cx);
        self.look(
            |view| {
                view.project_id = Some(id);
                view.task_id = None;
                view.reading = None;
            },
            window,
            cx,
        );
    }

    pub(crate) fn name_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = &mut self.desk else { return };
        desk.is_naming_project = true;
        desk.project_name.focus_handle(cx).focus(window, cx);
        self.scroll.follow_focus();
        cx.notify();
    }

    pub(crate) fn create_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(desk) = &self.desk else { return };
        let (name, key) = (desk.project_name.read(cx).text().to_owned(), new_id());
        let then = |shell: &mut Self, id, window: &mut Window, cx: &mut Context<Self>| {
            if let Some(desk) = &mut shell.desk {
                desk.is_naming_project = false;
                desk.project_name.update(cx, |field, cx| field.clear(window, cx));
            }
            shell.choose_project(id, window, cx);
        };
        self.act("Membuat proyek…", move |app| app.create_project(&name, &key), then, window, cx);
    }

    pub(crate) fn create_example(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(key) = self.desk.as_ref().map(|desk| desk.example_key.clone()) else { return };
        let then = |shell: &mut Self, _: String, window: &mut Window, cx: &mut Context<Self>| {
            shell.forget_choices(window, cx);
            if let Some(desk) = &mut shell.desk {
                desk.example_key = new_id();
            }
        };
        self.act("Membuat contoh…", move |app| app.create_example(&key), then, window, cx);
    }

    /// Klik pertama bertanya, klik kedua melakukannya. Dipakai untuk yang tidak bisa dikembalikan.
    pub(crate) fn is_sure(&mut self, id: &str, cx: &mut Context<Self>) -> bool {
        let Some(desk) = &mut self.desk else { return false };
        if desk.asking.as_deref() == Some(id) {
            desk.asking = None;
            return true;
        }
        desk.asking = Some(id.to_owned());
        cx.notify();
        false
    }

    pub(crate) fn archive_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(board) = self.board() else { return };
        let chosen =
            board.projects.iter().find(|project| Some(&project.id) == board.view.project_id.as_ref());
        let Some((id, version)) = chosen.map(|project| (project.id.clone(), project.version)) else { return };
        if self.is_sure(&id, cx) {
            let work = move |app: &AppService| app.archive_project(&id, version);
            self.act("Mengarsipkan…", work, |_, (), _, _| {}, window, cx);
        }
    }

    // Tugas

    /// Melepas yang hanya berarti untuk tugas atau proyek sebelumnya.
    fn forget_choices(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        if let Some(desk) = &mut self.desk {
            desk.shown_run = None;
            desk.asking = None;
            desk.removal = None;
            desk.note.update(cx, |field, cx| field.clear(window, cx));
        }
        cx.notify();
    }

    pub(crate) fn choose_task(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_choices(window, cx);
        self.look(|view| view.task_id = Some(id), window, cx);
    }

    /// Berpindah tugas akan menyimpan yang sedang ditulis ke proyek yang salah, jadi isiannya didahulukan.
    pub(crate) fn warn_open_form(&mut self, cx: &mut Context<Self>) -> bool {
        let is_writing = self.desk.as_ref().is_some_and(|desk| desk.form.is_some());
        if is_writing {
            let text = "Simpan atau tutup dulu tugas yang sedang ditulis ini.";
            self.notice = Some(Notice::new(Tone::Attention, text));
            cx.notify();
        }
        is_writing
    }

    /// Dari kantor atau Inbox ke sebuah tugas.
    pub(crate) fn open_task(
        &mut self,
        project_id: String,
        task_id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.turn_to(Page::Tasks, window, cx);
        if self.warn_open_form(cx) {
            return;
        }
        self.forget_choices(window, cx);
        self.look(
            |view| {
                view.project_id = Some(project_id);
                view.task_id = Some(task_id);
            },
            window,
            cx,
        );
    }

    /// Dari kantor ke tugas baru untuk seorang agen.
    pub(crate) fn give_task(&mut self, agent_id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.turn_to(Page::Tasks, window, cx);
        let has_project = self.board().is_some_and(|board| !board.projects.is_empty());
        if has_project && self.desk.as_ref().is_some_and(|desk| desk.form.is_none()) {
            self.write_task(None, window, cx);
            self.change_form(|form| form.agent_id = Some(agent_id), cx);
        }
    }

    /// Membuka isian untuk tugas baru, atau untuk mengubah `task`.
    pub(crate) fn write_task(&mut self, task: Option<Task>, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        let Some(desk) = &mut self.desk else { return };
        let (title, instructions) =
            task.as_ref().map(|task| (task.title.as_str(), task.instructions.as_str())).unwrap_or_default();
        let due = task.as_ref().and_then(|task| task.due_on.as_deref()).unwrap_or_default();
        desk.due.update(cx, |field, cx| field.set_text(due, window, cx));
        desk.title.update(cx, |field, cx| field.set_text(title, window, cx));
        desk.instructions.update(cx, |field, cx| field.set_text(instructions, window, cx));
        desk.asking = None;
        desk.form = Some(match task {
            Some(task) => Form {
                task: Some((task.id, task.version)),
                template: task.template,
                agent_id: task.agent_id,
                waits_for: task.waits_for.into_iter().map(|needed| needed.task_id).collect(),
                starts_itself: task.starts_itself,
                priority: task.priority,
                reads_first: false,
            },
            None => Form {
                task: None,
                template: Template::General,
                agent_id: None,
                waits_for: Vec::new(),
                starts_itself: false,
                priority: Priority::Normal,
                reads_first: true,
            },
        });
        desk.title.focus_handle(cx).focus(window, cx);
        self.scroll.follow_focus();
        cx.notify();
    }

    pub(crate) fn change_form(&mut self, change: impl FnOnce(&mut Form), cx: &mut Context<Self>) {
        if let Some(form) = self.desk.as_mut().and_then(|desk| desk.form.as_mut()) {
            change(form);
            cx.notify();
        }
    }

    pub(crate) fn leave_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.notice = None;
        self.forget_dictation();
        if let Some(desk) = &mut self.desk {
            desk.form = None;
            desk.title.update(cx, |field, cx| field.clear(window, cx));
            desk.instructions.update(cx, |field, cx| field.clear(window, cx));
            desk.due.update(cx, |field, cx| field.clear(window, cx));
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Aplikasi terdaftar yang akan dibaca sebelum tugas yang sedang ditulis ini dikerjakan.
    pub(crate) fn source_of(&self, form: &Form, cx: &App) -> Option<&AppGrant> {
        let is_meant = form.task.is_none()
            && form.template == Template::General
            && form.waits_for.is_empty()
            && self.may(Ability::Automate)
            && self.offers(Part::Apps);
        app_to_read(&self.written(cx)?, &self.board()?.targets).filter(|_| is_meant)
    }

    /// Judul dan instruksi yang sedang ditulis.
    pub(crate) fn written(&self, cx: &App) -> Option<String> {
        let desk = self.desk.as_ref()?;
        Some(format!("{}\n{}", desk.title.read(cx).text(), desk.instructions.read(cx).text()))
    }

    /// Melihat aplikasinya, lalu langsung menanyakan persetujuan untuk membacanya.
    fn read_first(&mut self, errand: Errand, window: &mut Window, cx: &mut Context<Self>) {
        let key = new_id();
        let work = async move |feed: Arc<Feed>| feed.app.read_for_task(&errand, &key).await;
        let then = |shell: &mut Self, asked, window: &mut Window, cx: &mut Context<Self>| match asked {
            Ok(run) => {
                shell.leave_form(window, cx);
                shell.open_consent(run, window, cx);
            }
            Err(error) => shell.notice = Some(text::app_error(&error)),
        };
        self.run_async("Melihat aplikasinya…", work, then, window, cx);
    }

    pub(crate) fn save_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project_id) = self.board().and_then(|board| board.view.project_id.clone()) else { return };
        let Some(desk) = &self.desk else { return };
        let Some(form) = desk.form.clone() else { return };
        let source = self.source_of(&form, cx).filter(|_| form.reads_first).map(|grant| grant.id.clone());
        if let (Some(target_id), Some(text)) = (source, self.written(cx)) {
            match form.agent_id {
                Some(agent_id) => {
                    let errand = Errand { project_id, target_id, agent_id, text, task_id: None };
                    self.read_first(errand, window, cx);
                }
                None => {
                    let text = "Pilih agen yang menulis laporannya.";
                    self.notice = Some(Notice::new(Tone::Attention, text));
                    self.scroll.follow_focus();
                    cx.notify();
                }
            }
            return;
        }
        let title = desk.title.read(cx).text().to_owned();
        let instructions = desk.instructions.read(cx).text().to_owned();
        let due = Some(desk.due.read(cx).text().trim().to_owned()).filter(|due| !due.is_empty());
        if due.as_ref().is_some_and(|due| !is_date(due)) {
            desk.due.focus_handle(cx).focus(window, cx);
            let text = "Tulis tenggatnya seperti 2026-12-31, atau kosongkan.";
            self.notice = Some(Notice::new(Tone::Attention, text));
            self.scroll.follow_focus();
            cx.notify();
            return;
        }
        let key = new_id();
        let work = move |app: &AppService| {
            let draft = TaskDraft {
                title: &title,
                instructions: &instructions,
                agent_id: form.agent_id.as_deref(),
                template: form.template,
                waits_for: &form.waits_for,
                terms: Terms {
                    starts_itself: form.starts_itself && !form.waits_for.is_empty(),
                    due_on: due.as_deref(),
                    priority: form.priority,
                },
            };
            match form.task {
                Some((id, version)) => app.update_task(&id, version, &draft).map(|()| id),
                None => app.create_task(&project_id, &draft, &key),
            }
        };
        let then = |shell: &mut Self, id: String, window: &mut Window, cx: &mut Context<Self>| {
            shell.dictated_task(&id);
            shell.leave_form(window, cx);
            shell.choose_task(id, window, cx);
        };
        self.act("Menyimpan tugas…", work, then, window, cx);
    }

    pub(crate) fn archive_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, title, version)) =
            self.chosen_task().map(|task| (task.id.clone(), task.title.clone(), task.version))
        else {
            return;
        };
        let is_needed = self.board().is_some_and(|board| {
            board.tasks.iter().flat_map(|task| &task.waits_for).any(|needed| needed.task_id == id)
        });
        if is_needed && self.chosen_task().is_some_and(|task| task.status != TaskStatus::Approved) {
            self.ask_removal(Target::Archiving { id, title, version }, window, cx);
        } else if self.is_sure(&id, cx) {
            let work = move |app: &AppService| app.archive_task(&id, version, &[]);
            self.act("Mengarsipkan…", work, |_, (), _, _| {}, window, cx);
        }
    }

    pub(crate) fn start_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((id, version)) = self.chosen_task().map(|task| (task.id.clone(), task.version)) else {
            return;
        };
        let sources: Vec<Source> = self.excerpts().into_iter().map(|excerpt| excerpt.source).collect();
        let model_ref = self.chosen_local().map(|model| model.model_ref.clone());
        let (key, task) = (new_id(), id.clone());
        let then = move |shell: &mut Self, _: String, window: &mut Window, cx: &mut Context<Self>| {
            shell.was_started(&task, window, cx);
        };
        let work = move |app: &AppService| app.start_task(&id, version, model_ref.as_deref(), &sources, &key);
        self.act("Memulai…", work, then, window, cx);
    }

    /// Cuplikan yang dipilih sudah menjadi milik run-nya.
    pub(crate) fn was_started(&mut self, task: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.forget_choices(window, cx);
        self.drop_picked(task);
    }

    /// Cuplikan yang dipilih untuk tugas ini dan belum dipakai.
    pub(crate) fn picked_for(&self, task: &str) -> Option<Vec<Source>> {
        let picked = self.desk.as_ref()?.picked.get(task)?;
        Some(picked.iter().map(|excerpt| excerpt.source.clone()).collect())
    }

    pub(crate) fn drop_picked(&mut self, task: &str) {
        if let Some(desk) = &mut self.desk {
            desk.picked.remove(task);
        }
    }

    /// Koneksi yang dipilih, selama masih terhubung.
    pub(crate) fn chosen_cloud(&self) -> Option<&ModelProfile> {
        let Some(Choice::Cloud(wanted)) = &self.desk.as_ref()?.model else { return None };
        self.board()?.models.iter().find(|model| model.id == *wanted && model.cloud.is_some())
    }

    /// Model di perangkat ini yang akan mengerjakan tugas. Bila yang dipilih sudah tidak ada, yang pertama yang dipakai
    /// dan namanya tampil di panel tugas.
    pub(crate) fn chosen_local(&self) -> Option<&Model> {
        if self.chosen_cloud().is_some() {
            return None;
        }
        let local = &self.board()?.local;
        let wanted = self.desk.as_ref().and_then(|desk| desk.model.as_ref());
        let known = local.iter().find(|model| wanted == Some(&Choice::Local(model.model_ref.clone())));
        known.or_else(|| local.first())
    }

    pub(crate) fn choose_model(&mut self, model: Choice, cx: &mut Context<Self>) {
        if let Some(desk) = &mut self.desk {
            desk.model = Some(model);
            cx.notify();
        }
    }

    pub(crate) fn cancel_run(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.act("Membatalkan…", move |app| app.cancel_run(&id), |_, (), _, _| {}, window, cx);
    }

    pub(crate) fn review(
        &mut self,
        run_id: String,
        decision: Decision,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(desk) = &self.desk else { return };
        let note = desk.note.read(cx).text().to_owned();
        if decision == Decision::RevisionRequested && note.trim().is_empty() {
            let text = "Tulis dulu apa yang perlu diperbaiki di kolom catatan.";
            self.notice = Some(Notice::new(Tone::Attention, text));
            desk.note.focus_handle(cx).focus(window, cx);
            self.scroll.follow_focus();
            cx.notify();
            return;
        }
        self.decide_result(run_id, (decision, true), note, window, cx);
    }

    /// Mengembalikan usulan langkah yang tidak bisa dipakai, dengan sebabnya sebagai catatan. Tidak memanggil model.
    pub(crate) fn repair_plan(
        &mut self,
        run_id: String,
        wrong: SuggestError,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.decide_result(run_id, (Decision::RevisionRequested, false), wrong.repair(), window, cx);
    }

    /// Revisi langsung dikerjakan lagi di perangkat ini bila `starts_again`.
    fn decide_result(
        &mut self,
        run_id: String,
        (decision, starts_again): (Decision, bool),
        note: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((task_id, expected_version)) =
            self.chosen_task().map(|task| (task.id.clone(), task.version))
        else {
            return;
        };
        let work = move |app: &AppService| {
            let review = NewReview { run_id: &run_id, expected_version, decision, note: &note };
            if decision == Decision::RevisionRequested && starts_again {
                return app.revise(&task_id, &review).map(|_| 0);
            }
            app.review(&review)
        };
        let then = |shell: &mut Self, xp: i64, window: &mut Window, cx: &mut Context<Self>| {
            shell.forget_choices(window, cx);
            let shows_xp = shell.opened().is_some_and(|opened| opened.office.preferences.show_xp);
            if xp > 0 && shows_xp {
                shell.notice = Some(Notice::new(Tone::Good, format!("Disetujui. Agennya mendapat {xp} XP.")));
            }
        };
        self.act("Menyimpan keputusan…", work, then, window, cx);
    }

    /// Menyetujui hasilnya dan memberikan tugas yang diusulkannya kepada agen lain.
    pub(crate) fn delegate(&mut self, run_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(expected_version) = self.chosen_task().map(|task| task.version) else { return };
        let Some(note) = self.desk.as_ref().map(|desk| desk.note.read(cx).text().to_owned()) else { return };
        let work = move |app: &AppService| {
            let decision = Decision::Approved;
            app.accept_and_delegate(&NewReview { run_id: &run_id, expected_version, decision, note: &note })
        };
        let then = |shell: &mut Self, made: HandedOut, window: &mut Window, cx: &mut Context<Self>| {
            shell.forget_choices(window, cx);
            let text = format!("Disetujui. {} tugas baru diberikan kepada agen lain.", made.count);
            shell.notice = Some(Notice::new(Tone::Good, text));
            if let Some(id) = made.reads_first
                && shell.may(Ability::Automate)
                && shell.offers(Part::Apps)
            {
                shell.choose_task(id.clone(), window, cx);
                shell.read_into(id, window, cx);
            }
        };
        self.act("Menyimpan keputusan…", work, then, window, cx);
    }

    /// Menyetujui hasilnya, lalu mengerjakan isinya sebagai tugas baru.
    pub(crate) fn accept_and_go_on(&mut self, run_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(expected_version) = self.chosen_task().map(|task| task.version) else { return };
        let Some(note) = self.desk.as_ref().map(|desk| desk.note.read(cx).text().to_owned()) else { return };
        let work = move |app: &AppService| {
            let decision = Decision::Approved;
            app.accept_and_go_on(&NewReview { run_id: &run_id, expected_version, decision, note: &note })
        };
        self.act("Menyimpan keputusan…", work, Self::continue_with, window, cx);
    }

    /// Mengerjakan isi hasil yang sudah disetujui sebelumnya.
    pub(crate) fn go_on(&mut self, run_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let work = move |app: &AppService| app.go_on(&run_id);
        self.act("Membuat tugas lanjutan…", work, Self::continue_with, window, cx);
    }

    /// Membuka tugas lanjutannya, dan langsung menyiapkan pembacaan aplikasinya bila bahannya belum ada.
    fn continue_with(&mut self, next: Continued, window: &mut Window, cx: &mut Context<Self>) {
        self.choose_task(next.task_id.clone(), window, cx);
        let text = "Disetujui. Ini tugas lanjutannya, dengan hasil tadi sebagai bahannya.";
        self.notice = Some(Notice::new(Tone::Good, text));
        if next.reads_first && self.may(Ability::Automate) && self.offers(Part::Apps) {
            self.read_into(next.task_id, window, cx);
        }
    }

    /// Melihat aplikasi yang belum dibaca untuk sebuah tugas, lalu langsung menanyakan persetujuannya.
    pub(crate) fn read_into(&mut self, task_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let note = self.desk.as_ref().map(|desk| desk.note.read(cx).text().to_owned()).unwrap_or_default();
        let key = new_id();
        let work = async move |feed: Arc<Feed>| feed.app.read_into_task(&task_id, &note, &key).await;
        let then = |shell: &mut Self, asked, window: &mut Window, cx: &mut Context<Self>| match asked {
            Ok(run) => {
                shell.forget_choices(window, cx);
                shell.open_consent(run, window, cx);
            }
            Err(error) => shell.notice = Some(text::app_error(&error)),
        };
        self.run_async("Melihat aplikasinya…", work, then, window, cx);
    }

    pub(crate) fn show_run(&mut self, id: String, cx: &mut Context<Self>) {
        if let Some(desk) = &mut self.desk {
            desk.shown_run = Some(id);
            cx.notify();
        }
    }

    // Cuplikan

    /// Cuplikan untuk pengerjaan berikutnya. Sebelum diubah, isinya sama dengan pengerjaan terakhir.
    pub(crate) fn excerpts(&self) -> Vec<UsedSource> {
        let Some(task) = self.chosen_task() else { return Vec::new() };
        let picked = self.desk.as_ref().and_then(|desk| desk.picked.get(&task.id)).cloned();
        picked.unwrap_or_else(|| {
            let last =
                self.board().and_then(|board| board.detail.as_ref()?.runs.iter().find(|run| !run.is_check));
            let last = last.map(|run| run.sources.clone()).unwrap_or_default();
            last.into_iter().filter(|source| !source.is_gone).collect()
        })
    }

    fn change_excerpts(&mut self, change: impl FnOnce(&mut Vec<UsedSource>), cx: &mut Context<Self>) {
        let Some(task) = self.chosen_task().map(|task| task.id.clone()) else { return };
        let mut excerpts = self.excerpts();
        change(&mut excerpts);
        if let Some(desk) = &mut self.desk {
            desk.picked.insert(task, excerpts);
        }
        cx.notify();
    }

    pub(crate) fn drop_excerpt(&mut self, index: usize, cx: &mut Context<Self>) {
        self.change_excerpts(
            |excerpts| {
                excerpts.remove(index);
            },
            cx,
        );
    }

    /// Tugas yang bisa menerima cuplikan sekarang.
    pub(crate) fn excerpt_target(&self) -> Option<&Task> {
        self.chosen_task().filter(|task| task.status.is_editable())
    }

    pub(crate) fn use_excerpt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reading) = self.board().and_then(|board| board.reading.clone()) else { return };
        let Some(desk) = self.desk.as_ref().filter(|_| self.excerpt_target().is_some()) else { return };
        // Teks di layar dan teks aslinya punya nomor karakter yang sama.
        let chosen = desk.reader.read(cx).chosen();
        if chosen.is_empty() {
            self.notice = Some(Notice::new(
                Tone::Attention,
                "Pilih teksnya dulu dengan menyeret tetikus, atau dengan Shift dan panah.",
            ));
            cx.notify();
            return;
        }
        let excerpt = UsedSource {
            source: Source {
                version_id: reading.version.id,
                start: reading.start + chosen.start,
                end: reading.start + chosen.end,
            },
            title: reading.title,
            number: reading.version.number,
            text: reading.text.chars().skip(chosen.start).take(chosen.len()).collect(),
            is_gone: false,
        };
        self.change_excerpts(
            |excerpts| {
                if excerpts.iter().all(|known| known.source != excerpt.source) {
                    excerpts.push(excerpt);
                }
            },
            cx,
        );
        self.turn_to(Page::Tasks, window, cx);
    }

    // Dokumen

    pub(crate) fn pick_file(
        &mut self,
        prompt: &'static str,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        cx.notify();
        let options = PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        };
        let answer = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |shell, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        then(shell, path, window, cx);
                    }
                }
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(_)) => shell.no_dialog(cx),
            });
        })
        .detach();
    }

    /// Tempat yang dipilih orangnya untuk berkas baru. Dialognya milik OS, yang juga bertanya sebelum menimpa.
    pub(crate) fn pick_new_file(
        &mut self,
        name: &str,
        then: impl FnOnce(&mut Self, PathBuf, &mut Window, &mut Context<Self>) + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.busy.is_some() {
            return;
        }
        let folder = std::env::home_dir().unwrap_or_default();
        let answer = cx.prompt_for_new_path(&folder, Some(name));
        cx.spawn_in(window, async move |this, cx| {
            let answer = answer.await;
            let _ = this.update_in(cx, |shell, window, cx| match answer {
                Ok(Ok(Some(path))) => then(shell, path, window, cx),
                Ok(Ok(None)) | Err(_) => {}
                Ok(Err(_)) => shell.no_dialog(cx),
            });
        })
        .detach();
    }

    /// Menulis isi yang sudah dicatat keluar ke berkas pilihan orangnya.
    pub(crate) fn save_file(
        &mut self,
        path: PathBuf,
        content: impl FnOnce(&AppService) -> Result<String, AppError> + Send + 'static,
        saved: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let work = move |app: &AppService| {
            std::fs::write(path, content(app)?).map_err(|error| AppError::from(StoreError::from(error)))
        };
        let then = move |shell: &mut Self, (), _: &mut Window, _: &mut Context<Self>| {
            shell.notice = Some(Notice::new(Tone::Good, saved));
        };
        self.act("Menyimpan…", work, then, window, cx);
    }

    /// Menyimpan satu hasil sebagai Markdown, atau salah satu tabelnya sebagai CSV.
    pub(crate) fn save_result(
        &mut self,
        title: &str,
        run_id: String,
        form: ResultForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let title = text::file_name(title);
        let name = match form {
            ResultForm::Text => format!("{title}.md"),
            ResultForm::Table(at) => format!("{title} - tabel {}.csv", at + 1),
        };
        let then = move |shell: &mut Self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>| {
            let content = move |app: &AppService| app.export_result(&run_id, form);
            shell.save_file(path, content, "Hasil tersimpan ke file.", window, cx);
        };
        self.pick_new_file(&name, then, window, cx);
    }

    pub(crate) fn no_dialog(&mut self, cx: &mut Context<Self>) {
        self.notice = Some(Notice::new(Tone::Danger, "Dialog berkas tidak bisa dibuka di perangkat ini."));
        cx.notify();
    }

    pub(crate) fn import(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project_id) = self.board().and_then(|board| board.view.project_id.clone()) else { return };
        let import = move |shell: &mut Self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>| {
            let key = new_id();
            let then = |shell: &mut Self, new: Imported, window: &mut Window, cx: &mut Context<Self>| {
                shell.read_document(&new.id, window, cx);
                shell.notice = text::imported(&new.notes);
            };
            let work = move |app: &AppService| app.import_file(&project_id, &path, &key);
            shell.act("Mengimpor…", work, then, window, cx);
        };
        self.pick_file("Impor", import, window, cx);
    }

    pub(crate) fn import_version(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(reading) = self.board().and_then(|board| board.reading.as_ref()) else { return };
        let id = reading.document_id.clone();
        let latest = reading.versions.iter().map(|version| version.number).max().unwrap_or_default();
        let import = move |shell: &mut Self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>| {
            let document = id.clone();
            let then = move |shell: &mut Self, new: Imported, window: &mut Window, cx: &mut Context<Self>| {
                shell.read_document(&document, window, cx);
                shell.notice = text::imported(&new.notes);
            };
            let work = move |app: &AppService| app.import_version(&id, latest, &path);
            shell.act("Mengimpor…", work, then, window, cx);
        };
        self.pick_file("Impor", import, window, cx);
    }

    /// Membuka versi terbaru sebuah dokumen.
    pub(crate) fn read_document(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let documents = self.board().map(|board| board.documents.as_slice()).unwrap_or_default();
        let latest = documents.iter().find(|document| document.id == id).map(|found| found.latest.id.clone());
        if let Some(version) = latest {
            self.read(version, 0, window, cx);
        }
    }

    pub(crate) fn read(
        &mut self,
        version_id: String,
        start: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.notice = None;
        self.look(|view| view.reading = Some((version_id, start)), window, cx);
    }

    pub(crate) fn read_hit(&mut self, hit: &Hit, window: &mut Window, cx: &mut Context<Self>) {
        self.read(hit.version_id.clone(), hit.start.saturating_sub(BEFORE_HIT), window, cx);
    }

    pub(crate) fn search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(query) = self.desk.as_ref().map(|desk| desk.query.read(cx).text().to_owned()) else {
            return;
        };
        self.look(|view| view.query = query, window, cx);
    }

    pub(crate) fn clear_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(desk) = &self.desk {
            desk.query.update(cx, |field, cx| field.clear(window, cx));
        }
        self.search(window, cx);
    }

    // Pemakaian

    pub(crate) fn show_days(&mut self, days: Option<i64>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(desk) = &mut self.desk {
            desk.days = days;
        }
        let from = days.map(|days| self.feed.app.now_ms() - days * DAY_MS);
        self.look(|view| view.usage.from_ms = from, window, cx);
    }

    pub(crate) fn show_route(&mut self, route: Option<Route>, window: &mut Window, cx: &mut Context<Self>) {
        self.look(
            |view| {
                view.usage.route = route;
                view.usage.model_ref = None;
            },
            window,
            cx,
        );
    }

    pub(crate) fn show_usage_of(&mut self, task_id: String, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(desk) = &mut self.desk {
            desk.days = None;
        }
        let usage = cosmus_app_core::LedgerFilter {
            task_id: Some(task_id),
            ..cosmus_app_core::LedgerFilter::default()
        };
        self.look(|view| view.usage = usage, window, cx);
        self.turn_to(Page::Usage, window, cx);
    }
}

/// Hasil bisa ditinjau hanya untuk pengerjaan terbaru yang berhasil. Pemeriksaan QA bukan hasil.
pub(crate) fn is_reviewable(task: &Task, runs: &[Run], index: usize) -> bool {
    task.status == TaskStatus::Review && latest_work(runs) == Some(index)
}

/// Pengerjaan terbaru yang berhasil, tanpa pemeriksaannya.
fn latest_work(runs: &[Run]) -> Option<usize> {
    runs.iter().position(|run| run.result.is_some() && !run.is_check)
}
