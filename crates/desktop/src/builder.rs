//! Penyusun langkah workflow. Kontrolnya dipilih dari hasil pemeriksaan aplikasi, bukan diketik, sehingga penunjuknya
//! tepat sama dengan yang nanti dicari. Yang disusun belum tersimpan dan tidak punya efek.

use std::{path::PathBuf, sync::Arc};

use cosmus_app_core::{
    Action, AppError, AppService, Board, Control, ControlKind, Definition, Expect, FlowReport, Look as Seen,
    Mark, Pane, PickedFile, RejectedPlan, Shortcut, Side, Standing, StepDraft, Stroke, Way, WorkflowError,
    automation::{
        ADDRESS_CHARS, ActionKey, LABEL_CHARS, SCROLL_PAGES, STEPS_PER_RUN, TOUR_NAMES, TOUR_PAGES,
        TYPED_CHARS, VALUE_CHARS,
    },
    page_of,
    rules::NOTE_CHARS,
    spelled, standing,
};
use gpui::{Context, Div, Entity, Role, Window, div, prelude::*, px};

use crate::{
    feed::Feed,
    flows::{Shown, step_list, step_row},
    shell::Shell,
    stages::{Source, Stages},
    tasks::labelled,
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    widgets::{self, Control as Pressable, Look, button, chip, group, line, muted, notice, panel},
};

/// Isi percakapan biasanya di sebelah kanan, dan yang lebih lama ada di atasnya.
const GLIDE: (Pane, Way, u8) = (Pane::Right, Way::Up, 5);
/// Isian langkah, tempat halamannya digulir saat sebuah langkah diubah.
const FORM: &str = "isian-langkah";

/// Yang ditanyakan sebelum isian yang belum tersimpan ditinggalkan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Doubt {
    /// Versinya akan disimpan, padahal satu langkah masih diisi.
    Unfinished,
    /// Susunannya akan ditutup.
    Leaving,
}

pub(crate) struct Builder {
    workflow_id: String,
    version: i64,
    /// Isi versi terbaru, untuk mengetahui apakah ada yang belum disimpan.
    base: Definition,
    steps: Vec<StepDraft>,
    /// Letak langkah yang sedang diubah. Kosong berarti langkah baru di akhir daftar.
    editing: Option<usize>,
    pub stages: Stages,
    doubt: Option<Doubt>,
    /// Yang akan dibuka sesudah susunannya disimpan atau dibuang.
    wanted: Option<Shown>,
    /// Yang terlihat saat aplikasinya terakhir diperiksa, dengan ID aplikasinya.
    seen: Option<(String, Seen)>,
    target: Option<String>,
    action: Option<ActionKey>,
    control: Option<Control>,
    mark: Option<Mark>,
    /// Tempat tarikannya dilepas.
    goal: Option<Mark>,
    side: Side,
    /// Bagian jendela yang digulir, arahnya, dan berapa layar yang dibaca.
    glide: (Pane, Way, u8),
    /// Percakapan yang dipilih dari yang terlihat. Yang diketik di `names` ditambahkan.
    talks: Vec<String>,
    stroke: Stroke,
    shortcut: Shortcut,
    file: Option<PickedFile>,
    /// Kontrol yang menjadi tanda bahwa tombolnya berhasil.
    sign: Option<Control>,
    value: Entity<TextField>,
    question: Entity<TextField>,
    window: Entity<TextField>,
    sign_text: Entity<TextField>,
    typed: Entity<TextField>,
    sign_on_screen: Entity<TextField>,
    names: Entity<TextField>,
    choice: Entity<TextField>,
    /// Nama menu di tiap tingkatnya, dipisah [`LEVEL`].
    path: Entity<TextField>,
    address: Entity<TextField>,
    /// Yang diminta dari agen sesudah semua langkahnya selesai membaca. Kosong berarti tanpa laporan.
    report: Entity<TextField>,
    reporter: Option<String>,
    /// Tugas yang dilanjutkan laporannya.
    continued: Option<String>,
}

impl Builder {
    /// `reporter` dipakai bila definisinya belum memilih agen untuk laporannya.
    pub fn new(
        workflow_id: String,
        version: i64,
        definition: Option<Definition>,
        reporter: Option<String>,
        cx: &mut Context<Shell>,
    ) -> Self {
        let base = definition.unwrap_or_else(|| Definition::new(Vec::new()));
        let Definition { steps, again, report, .. } = base.clone();
        let stages = Stages::new(again, cx);
        let (asked, reporter, continued) = match report {
            Some(FlowReport { instructions, agent_id, task_id }) => (instructions, Some(agent_id), task_id),
            None => (String::new(), reporter, None),
        };
        let mut field = |id, kind, label, rows, chars| {
            cx.new(|cx| {
                let field = TextField::new(id, kind, label, label, chars, cx).rows(rows).titled();
                if kind == Kind::Lines { field.roomy() } else { field }
            })
        };
        Self {
            workflow_id,
            version,
            base,
            steps,
            editing: None,
            stages,
            doubt: None,
            wanted: None,
            seen: None,
            target: None,
            action: None,
            control: None,
            mark: None,
            goal: None,
            side: Side::On,
            glide: GLIDE,
            talks: Vec::new(),
            stroke: Stroke::Tab,
            shortcut: Shortcut::Save,
            file: None,
            sign: None,
            value: field("isi-langkah", Kind::Lines, "Nilai yang ditulis", 4, VALUE_CHARS),
            question: field("pertanyaan", Kind::Text, "Pertanyaan untuk pengguna", 1, LABEL_CHARS),
            window: field("judul-jendela", Kind::Text, "Judul jendela, boleh kosong", 1, LABEL_CHARS),
            sign_text: field("teks-tanda", Kind::Text, "Teks yang harus muncul", 1, LABEL_CHARS),
            typed: field("isi-ketikan", Kind::Lines, "Teks yang diketik", 3, TYPED_CHARS),
            sign_on_screen: field(
                "tanda-layar",
                Kind::Text,
                "Tulisan yang baru muncul bila berhasil",
                1,
                LABEL_CHARS,
            ),
            names: field(
                "nama-percakapan",
                Kind::Lines,
                "Nama percakapan lain, satu di tiap baris",
                3,
                TOUR_NAMES * LABEL_CHARS,
            ),
            choice: field("pilihan", Kind::Text, "Pilihan, persis seperti di daftarnya", 1, LABEL_CHARS),
            address: field("alamat-web", Kind::Text, "Alamat web", 1, ADDRESS_CHARS),
            path: field("jalur-menu", Kind::Text, "Menu, misalnya Berkas > Ekspor > PDF", 1, 4 * LABEL_CHARS),
            report: cx.new(|cx| {
                let label = "Laporan yang diminta dari agen, boleh kosong";
                TextField::new("laporan-diminta", Kind::Lines, label, label, NOTE_CHARS, cx)
                    .rows(3)
                    .holding(&asked)
                    .roomy()
                    .titled()
            }),
            reporter,
            continued,
        }
    }

    fn reads(&self) -> bool {
        self.steps.iter().any(|step| step.action.is_reading())
    }

    fn definition(&self, cx: &gpui::App) -> Result<Definition, Notice> {
        let instructions = self.report.read(cx).text().trim().to_owned();
        let report = match &self.reporter {
            _ if instructions.is_empty() || !self.reads() => None,
            Some(agent_id) => {
                let task_id = self.continued.clone();
                Some(FlowReport { instructions, agent_id: agent_id.clone(), task_id })
            }
            None => return Err(Notice::new(Tone::Attention, "Pilih agen yang menulis laporannya.")),
        };
        if self.report.read(cx).excess() > 0 {
            return Err(too_long(&self.report, cx));
        }
        let mut definition = Definition::new(self.steps.clone()).reporting(report);
        definition.again = self.stages.again(cx)?;
        Ok(definition)
    }

    pub const fn chosen_action(&self) -> Option<ActionKey> {
        self.action
    }

    fn at(&self) -> usize {
        self.editing.unwrap_or(self.steps.len())
    }

    /// Langkah yang selesai sebelum langkah yang sedang diisi.
    pub fn steps_before(&self) -> &[StepDraft] {
        &self.steps[..self.at()]
    }

    /// Ada langkah yang sedang diisi dan belum masuk ke daftar.
    fn is_filling(&self, cx: &gpui::App) -> bool {
        let is_same = |at: usize| self.draft(cx).is_ok_and(|step| step == self.steps[at]);
        self.action.is_some() && !self.editing.is_some_and(is_same)
    }

    /// Ada yang hilang bila susunannya ditutup sekarang.
    pub fn is_unsaved(&self, cx: &gpui::App) -> bool {
        self.is_filling(cx) || self.definition(cx).ok().as_ref() != Some(&self.base)
    }

    /// Menahan perpindahan ke `shown` sampai orangnya memilih nasib susunan ini.
    pub fn hold(&mut self, shown: Shown) {
        (self.doubt, self.wanted) = (Some(Doubt::Leaving), Some(shown));
    }

    /// Langkah pertama yang tidak bisa disimpan, dan alasannya. Memindahkan atau menghapus langkah bisa membuat langkah
    /// lain kehilangan nilai yang dipakainya.
    fn first_problem(&self) -> Option<(usize, WorkflowError)> {
        (1..=self.steps.len()).find_map(|end| {
            let part = Definition::new(self.steps[..end].to_vec());
            part.check().err().map(|error| (end, error))
        })
    }

    /// Kolom yang isinya berisi baris baru, padahal langkahnya tidak bisa menulisnya.
    fn stray_lines(&self, cx: &gpui::App) -> Option<&Entity<TextField>> {
        let field = match self.action? {
            ActionKey::ScreenType => &self.typed,
            ActionKey::SetText if self.control.as_ref().is_some_and(|c| !c.kind.is_multiline()) => {
                &self.value
            }
            _ => return None,
        };
        let has_lines = field.read(cx).text().contains(['\n', '\t']);
        (self.stages.source == Source::Written && has_lines).then_some(field)
    }

    /// Kolom teks milik satu langkah.
    fn step_fields(&self) -> Vec<&Entity<TextField>> {
        let own = [
            &self.value,
            &self.question,
            &self.window,
            &self.sign_text,
            &self.typed,
            &self.sign_on_screen,
            &self.names,
            &self.choice,
            &self.path,
            &self.address,
        ];
        own.into_iter().chain(self.stages.fields()).collect()
    }

    /// Isi semua kolom teks untuk mengubah `step`.
    fn texts_of(&self, step: &StepDraft) -> Vec<(Entity<TextField>, String)> {
        let mut texts = self.stages.texts_of(step);
        let mut put = |field: &Entity<TextField>, text: &str| texts.push((field.clone(), text.to_owned()));
        put(&self.question, step.ask.as_deref().unwrap_or_default());
        match &step.action {
            Action::SetText { value, .. } => put(&self.value, value),
            Action::ScreenType { value, .. } => put(&self.typed, value),
            Action::Select { choice, .. } => put(&self.choice, choice),
            Action::Menu { window, path, expect } => {
                put(&self.window, window.as_deref().unwrap_or_default());
                put(&self.path, &path.join(&format!(" {LEVEL} ")));
                put(&self.sign_text, expect.as_ref().map_or("", |expect| &expect.text));
            }
            Action::Shortcut { window, expect, .. } => {
                put(&self.window, window.as_deref().unwrap_or_default());
                put(&self.sign_text, expect.as_ref().map_or("", |expect| &expect.text));
            }
            Action::Invoke { expect: Some(expect), .. } | Action::Key { expect: Some(expect), .. } => {
                put(&self.sign_text, &expect.text);
            }
            Action::ScreenPress { expect, .. } | Action::ScreenDrag { expect, .. } => {
                put(&self.sign_on_screen, expect.as_deref().unwrap_or_default());
            }
            Action::ScreenTour { window, names, .. } => {
                put(&self.window, window.as_deref().unwrap_or_default());
                put(&self.names, &names.join("\n"));
            }
            Action::OpenUrl { address } => put(&self.address, address),
            Action::Focus { window }
            | Action::ScreenRead { window }
            | Action::ScreenScroll { window, .. } => {
                put(&self.window, window.as_deref().unwrap_or_default());
            }
            Action::Launch
            | Action::Read { .. }
            | Action::Invoke { expect: None, .. }
            | Action::Key { expect: None, .. }
            | Action::OpenFile { .. }
            | Action::ScreenReply { .. } => {}
        }
        texts
    }

    /// Memilih ulang semua yang dipilih langkah nomor `at`.
    fn load(&mut self, at: usize) {
        let step = self.steps[at].clone();
        self.forget_choices();
        self.stages.load(&step);
        (self.editing, self.target, self.action) = (Some(at), Some(step.target_id), Some(step.action.key()));
        match step.action {
            Action::Read { control } | Action::SetText { control, .. } | Action::Select { control, .. } => {
                self.control = Some(control);
            }
            Action::Menu { expect, .. } => self.sign = expect.map(|expect| expect.control),
            Action::Shortcut { shortcut, expect, .. } => {
                (self.shortcut, self.sign) = (shortcut, expect.map(|expect| expect.control));
            }
            Action::Key { control, stroke, expect } => {
                (self.control, self.stroke) = (Some(control), stroke);
                self.sign = expect.map(|expect| expect.control);
            }
            Action::OpenFile { file } => self.file = Some(file),
            Action::Invoke { control, expect } => {
                (self.control, self.sign) = (Some(control), expect.map(|expect| expect.control));
            }
            Action::ScreenType { mark, place, .. } => (self.mark, self.side) = (Some(mark), place),
            Action::ScreenPress { mark, .. } => self.mark = Some(mark),
            Action::ScreenDrag { from, to, .. } => (self.mark, self.goal) = (Some(from), Some(to)),
            Action::ScreenScroll { pane, way, pages, .. } => self.glide = (pane, way, pages),
            Action::ScreenTour { way, pages, .. } => (self.glide.1, self.glide.2) = (way, pages),
            Action::Launch
            | Action::Focus { .. }
            | Action::ScreenRead { .. }
            | Action::OpenUrl { .. }
            | Action::ScreenReply { .. } => {}
        }
    }

    /// Kontrol yang bisa dipakai aksi yang dipilih. Yang tidak cocok tidak ditawarkan. Di browser, yang bisa diubah
    /// hanya yang berada di sebuah situs.
    fn fitting(&self, is_browser: bool) -> impl Iterator<Item = &Control> {
        let action = self.action;
        self.controls().filter(move |control| {
            let is_right_kind = match action {
                Some(ActionKey::Read) => return !control.kind.is_pressable(),
                Some(ActionKey::SetText | ActionKey::Key) => control.kind.is_field(),
                Some(ActionKey::Invoke) => control.kind.is_pressable(),
                Some(ActionKey::Select) => control.kind == ControlKind::PopUp,
                _ => false,
            };
            is_right_kind && (!is_browser || control.origin.is_some())
        })
    }

    /// Yang bisa menjadi tanda selesai. Halaman lain tidak membuktikan apa pun tentang halaman yang disentuh.
    fn signs(&self) -> impl Iterator<Item = &Control> {
        let origin = self.control.as_ref().map(|control| &control.origin);
        let is_there = move |control: &&Control| origin.is_none_or(|origin| control.origin == *origin);
        self.controls().filter(|control| !control.kind.is_pressable()).filter(is_there)
    }

    fn choose_control(&mut self, control: Control) {
        if self.sign.as_ref().is_some_and(|sign| sign.origin != control.origin) {
            self.sign = None;
        }
        self.control = Some(control);
    }

    fn seen(&self) -> Option<&Seen> {
        let seen = self.seen.as_ref().filter(|(target, _)| Some(target) == self.target.as_ref());
        seen.map(|(_, seen)| seen)
    }

    fn controls(&self) -> impl Iterator<Item = &Control> {
        self.seen().into_iter().flat_map(|seen| &seen.controls)
    }

    fn forget_choices(&mut self) {
        (self.control, self.mark, self.goal, self.sign, self.file) = (None, None, None, None, None);
        (self.stroke, self.shortcut) = (Stroke::Tab, Shortcut::Save);
        (self.side, self.glide) = (Side::On, GLIDE);
        self.talks.clear();
        self.stages.forget();
    }

    /// Langkah dari isian sekarang.
    fn draft(&self, cx: &gpui::App) -> Result<StepDraft, Notice> {
        let missing = |text: &str| Notice::new(Tone::Attention, text);
        let (Some(target_id), Some(key)) = (self.target.clone(), self.action) else {
            return Err(missing("Pilih aplikasi dan aksinya dulu."));
        };
        let control = || self.control.clone().ok_or_else(|| missing("Pilih kontrolnya dulu."));
        let mark = || self.mark.clone().ok_or_else(|| missing("Pilih tulisannya dulu."));
        let read = |field: &Entity<TextField>| field.read(cx).text().to_owned();
        let filled = |field: &Entity<TextField>| Some(read(field)).filter(|text| !text.is_empty());
        if let Some(field) = [&self.value, &self.typed].into_iter().find(|field| field.read(cx).excess() > 0)
        {
            return Err(too_long(field, cx));
        }
        if self.stray_lines(cx).is_some() {
            return Err(missing(if key == ActionKey::ScreenType { TYPED_LINES } else { SINGLE_LINE }));
        }
        let source = &self.stages.source;
        let written = |field| if *source == Source::Written { read(field) } else { String::new() };
        let sign = || self.sign.clone().map(|control| Expect { control, text: read(&self.sign_text) });
        let action = match key {
            ActionKey::Launch => Action::Launch,
            ActionKey::Select => {
                Action::Select { control: control()?, choice: read(&self.choice).trim().to_owned() }
            }
            ActionKey::Menu => {
                let path = read(&self.path).split(LEVEL).map(|name| name.trim().to_owned()).collect();
                Action::Menu { window: filled(&self.window), path, expect: sign() }
            }
            ActionKey::Key => {
                let proven = matches!(self.stroke, Stroke::Enter | Stroke::Escape);
                let expect = sign().filter(|_| proven);
                Action::Key { control: control()?, stroke: self.stroke, expect }
            }
            ActionKey::Shortcut => {
                Action::Shortcut { window: filled(&self.window), shortcut: self.shortcut, expect: sign() }
            }
            ActionKey::OpenFile => {
                let file = self.file.clone().ok_or_else(|| missing("Pilih berkasnya dulu."))?;
                Action::OpenFile { file }
            }
            ActionKey::OpenUrl => {
                let typed = read(&self.address).trim().to_owned();
                let whole = if typed.contains("://") { typed } else { format!("https://{typed}") };
                let refused = || missing(text::plan_error(RejectedPlan::BadAddress));
                Action::OpenUrl { address: page_of(&whole).ok_or_else(refused)? }
            }
            ActionKey::Focus => Action::Focus { window: filled(&self.window) },
            ActionKey::ScreenRead => Action::ScreenRead { window: filled(&self.window) },
            ActionKey::ScreenScroll => {
                let (pane, way, pages) = self.glide;
                Action::ScreenScroll { window: filled(&self.window), pane, way, pages }
            }
            ActionKey::ScreenTour => {
                let typed = read(&self.names);
                let typed = typed.lines().map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned);
                let names = self.talks.iter().cloned().chain(typed).collect();
                let (_, way, pages) = self.glide;
                Action::ScreenTour { window: filled(&self.window), names, way, pages }
            }
            ActionKey::ScreenType => {
                Action::ScreenType { mark: mark()?, place: self.side, value: written(&self.typed) }
            }
            ActionKey::ScreenDrag => {
                let to = self.goal.clone().ok_or_else(|| missing("Pilih tempat melepasnya dulu."))?;
                Action::ScreenDrag { from: mark()?, to, expect: filled(&self.sign_on_screen) }
            }
            ActionKey::ScreenPress => {
                Action::ScreenPress { mark: mark()?, expect: filled(&self.sign_on_screen) }
            }
            ActionKey::Read => Action::Read { control: control()? },
            ActionKey::SetText => Action::SetText { control: control()?, value: written(&self.value) },
            ActionKey::Invoke => Action::Invoke { control: control()?, expect: sign() },
            ActionKey::ScreenReply | ActionKey::RunModel => {
                return Err(missing("Pilih aplikasi dan aksinya dulu."));
            }
        };
        let (ask, fill) = match source {
            _ if action.value().is_none() => (None, None),
            Source::Written => (None, None),
            Source::Asked => (Some(read(&self.question)), None),
            Source::Taken(name) => (None, Some(name.clone())),
        };
        let step = self.stages.complete(StepDraft { ask, fill, ..StepDraft::new(target_id, action) }, cx)?;
        // Bersama langkah sebelumnya, karena nilai yang dipakainya berasal dari sana.
        let steps = self.steps_before().iter().chain([&step]).cloned().collect();
        let check = Definition::new(steps).check();
        check.map(|()| step).map_err(|error| text::app_error(&AppError::Flow(error)))
    }
}

/// Pemisah tingkat menu di isiannya.
const LEVEL: char = '>';
const TYPED_LINES: &str = "Teksnya berisi baris baru atau tab. Lewat layar keduanya tidak diketik, karena Enter bisa \
                           mengirim dan Tab memindahkan kolomnya.";
const SINGLE_LINE: &str = "Teksnya berisi baris baru atau tab, sedangkan kolom ini hanya satu baris.";

fn too_long(field: &Entity<TextField>, cx: &gpui::App) -> Notice {
    let excess = text::count(field.read(cx).excess());
    Notice::new(
        Tone::Attention,
        format!("Teksnya {excess} karakter lebih panjang dari batasnya. Persingkat dulu."),
    )
}

impl Shell {
    pub(crate) fn change_builder(&mut self, change: impl FnOnce(&mut Builder), cx: &mut Context<Self>) {
        self.notice = None;
        self.change_flows(
            |flows| {
                if let Some(builder) = &mut flows.builder {
                    change(builder);
                }
            },
            cx,
        );
    }

    pub(crate) fn builder(&self) -> Option<&Builder> {
        self.desk.as_ref()?.flows.builder.as_ref()
    }

    fn choose_action(&mut self, key: ActionKey, cx: &mut Context<Self>) {
        self.change_builder(
            |builder| {
                builder.action = Some(key);
                builder.forget_choices();
                if key == ActionKey::ScreenTour {
                    builder.glide.2 = *TOUR_PAGES.end();
                }
            },
            cx,
        );
    }

    /// Membaca yang terlihat di aplikasinya, hanya karena tombol ini ditekan.
    fn inspect(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = self.builder().and_then(|builder| builder.target.clone()) else { return };
        let id = target.clone();
        let work = async move |feed: Arc<Feed>| feed.app.inspect_app(&id).await;
        let then =
            move |shell: &mut Self, seen: Result<Seen, _>, _: &mut Window, cx: &mut Context<Self>| match seen
            {
                Ok(seen) => {
                    let is_empty = seen.controls.is_empty() && seen.marks.is_empty();
                    shell.change_builder(|builder| builder.seen = Some((target, seen)), cx);
                    if is_empty {
                        shell.note(&AppError::NothingToPoint);
                    }
                }
                Err(error) => shell.note(&error),
            };
        self.run_async("Memeriksa aplikasi…", work, then, window, cx);
    }

    /// Memilih berkas lewat dialog milik OS. Yang disimpan jalurnya dan sidik isinya, bukan isinya.
    fn choose_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let then = |shell: &mut Self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>| {
            let work = async move |feed: Arc<Feed>| feed.app.pick_file(path).await;
            let then = |shell: &mut Self, picked, _: &mut Window, cx: &mut Context<Self>| match picked {
                Ok(file) => shell.change_builder(|builder| builder.file = Some(file), cx),
                Err(error) => shell.note(&error),
            };
            shell.run_async("Memeriksa berkas…", work, then, window, cx);
        };
        self.pick_file("Pilih", then, window, cx);
    }

    /// Memasukkan langkah yang sedang diisi ke daftar, di tempatnya bila langkah itu sedang diubah.
    fn add_step(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(builder) = self.builder() else { return false };
        let step = match builder.draft(cx) {
            Ok(_) if builder.editing.is_none() && builder.steps.len() >= STEPS_PER_RUN => {
                Err(Notice::new(Tone::Attention, "Workflow berisi 1 sampai 20 langkah."))
            }
            step => step,
        };
        let step = match step {
            Ok(step) => step,
            Err(notice) => {
                self.notice = Some(notice);
                cx.notify();
                return false;
            }
        };
        self.change_builder(
            |builder| match builder.editing {
                Some(at) => builder.steps[at] = step,
                None => builder.steps.push(step),
            },
            cx,
        );
        self.drop_step(window, cx);
        true
    }

    /// Mengosongkan isian langkah tanpa mengubah daftarnya.
    fn drop_step(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(builder) = self.builder() else { return };
        let fields: Vec<_> = builder.step_fields().into_iter().cloned().collect();
        for field in fields {
            field.update(cx, |field, cx| field.clear(window, cx));
        }
        self.change_builder(
            |builder| {
                (builder.action, builder.editing) = (None, None);
                builder.forget_choices();
            },
            cx,
        );
    }

    /// Membuka langkah nomor `at` di isian yang sama dengan langkah baru.
    fn edit_step(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(builder) = self.builder() else { return };
        if builder.is_filling(cx) {
            let text = "Masukkan atau batalkan dulu langkah yang sedang diisi.";
            self.notice = Some(Notice::new(Tone::Attention, text));
            self.scroll.go_to(FORM);
            cx.notify();
            return;
        }
        let Some(step) = builder.steps.get(at) else { return };
        let texts = builder.texts_of(step);
        self.drop_step(window, cx);
        for (field, text) in texts {
            field.update(cx, |field, cx| field.set_text(&text, window, cx));
        }
        self.change_builder(|builder| builder.load(at), cx);
        self.scroll.go_to(FORM);
    }

    fn join_lines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(field) = self.builder().and_then(|builder| builder.stray_lines(cx)).cloned() else { return };
        self.notice = None;
        field.update(cx, |field, cx| {
            let words: Vec<_> = field.text().split(['\n', '\t']).map(str::trim).collect();
            let joined = words.into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
            field.set_text(&joined, window, cx);
        });
        cx.notify();
    }

    fn doubt(&mut self, doubt: Doubt, cx: &mut Context<Self>) {
        self.change_builder(|builder| builder.doubt = Some(doubt), cx);
        self.scroll.to_top();
    }

    fn save_steps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.builder().is_some_and(|builder| builder.is_filling(cx)) {
            self.doubt(Doubt::Unfinished, cx);
        } else {
            self.store_steps(window, cx);
        }
    }

    fn store_steps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.change_builder(|builder| builder.doubt = None, cx);
        let Some(builder) = self.builder() else { return };
        let (id, version) = (builder.workflow_id.clone(), builder.version);
        let shown = builder.wanted.clone().unwrap_or_else(|| Shown::Workflow(id.clone()));
        let definition = match builder.definition(cx) {
            Ok(definition) => definition,
            Err(notice) => {
                self.notice = Some(notice);
                cx.notify();
                return;
            }
        };
        let work = move |app: &AppService| app.save_workflow(&id, version, &definition);
        let then = |shell: &mut Self, _: String, window: &mut Window, cx: &mut Context<Self>| {
            shell.close_builder(shown, window, cx);
        };
        self.act("Menyimpan versi…", work, then, window, cx);
    }

    fn close_builder(&mut self, shown: Shown, window: &mut Window, cx: &mut Context<Self>) {
        self.change_flows(|flows| flows.builder = None, cx);
        self.go_in_workflows(shown, window, cx);
    }

    /// Menutup susunannya, setelah bertanya bila ada yang belum disimpan.
    fn leave_builder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(builder) = self.builder() else { return };
        let shown = Shown::Workflow(builder.workflow_id.clone());
        if builder.is_unsaved(cx) {
            self.change_builder(|builder| builder.wanted = None, cx);
            self.doubt(Doubt::Leaving, cx);
        } else {
            self.close_builder(shown, window, cx);
        }
    }

    fn discard_steps(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(builder) = self.builder() else { return };
        let own = Shown::Workflow(builder.workflow_id.clone());
        let shown = builder.wanted.clone().unwrap_or(own);
        self.notice = None;
        self.close_builder(shown, window, cx);
    }

    // Gambar

    pub(crate) fn builder_panel(&self, builder: &Builder, board: &Board, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        // Selama sebuah langkah diubah, letaknya tidak boleh bergeser.
        let may_move = is_ready && builder.editing.is_none();
        let last = builder.steps.len().saturating_sub(1);
        let rows = builder.steps.iter().enumerate().map(|(index, step)| {
            let press = |id: String, label: &'static str, is_enabled, cx: &mut Context<Self>, change| {
                let change: fn(&mut Vec<StepDraft>, usize) = change;
                button(
                    id,
                    label,
                    Look::Plain,
                    may_move && is_enabled,
                    cx.listener(move |shell, _, _, cx| {
                        shell.change_builder(|builder| change(&mut builder.steps, index), cx);
                    }),
                )
                .aria_label(format!("{label} langkah {}", index + 1))
            };
            let up =
                press(format!("naik-{index}"), "Naikkan", index > 0, cx, |steps, at| steps.swap(at, at - 1));
            let down = press(format!("turun-{index}"), "Turunkan", index < last, cx, |steps, at| {
                steps.swap(at, at + 1);
            });
            let remove = press(format!("hapus-langkah-{index}"), "Hapus", true, cx, |steps, at| {
                steps.remove(at);
            });
            let is_edited = builder.editing == Some(index);
            let edit = button(
                format!("ubah-langkah-{index}"),
                "Ubah",
                Look::Plain,
                // Balasan hanya disusun COSMUS sendiri.
                may_move && step.action.key() != ActionKey::ScreenReply,
                cx.listener(move |shell, _, window, cx| shell.edit_step(index, window, cx)),
            )
            .aria_label(format!("Ubah langkah {}", index + 1));
            step_row(board, index, step)
                .when(is_edited, |row| {
                    row.child(chip("sedang-diubah", &Notice::new(Tone::Info, "Sedang diubah di bawah")))
                })
                .child(div().flex().flex_wrap().gap_1().child(edit).child(up).child(down).child(remove))
        });
        let rows: Vec<_> = rows.collect();
        let risk = Definition::new(builder.steps.clone()).risk();
        let unproven = builder.steps.iter().filter(|step| step.action.lacks_proof()).count();
        let problem = builder.first_problem().map(|(number, error)| {
            let why = text::app_error(&AppError::Flow(error)).text;
            Notice::new(Tone::Danger, format!("Langkah {number}: {why}"))
        });
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .children(builder.doubt.map(|doubt| self.doubt_panel(doubt, cx)))
            .child(widgets::heading("susun-judul", "Susun langkah"))
            .child(muted(
                "susun-bantuan",
                "Menyusun dan menyimpan tidak menjalankan apa pun. Langkahnya berurutan, paling banyak 20.",
            ))
            .when(rows.is_empty(), |panel| panel.child(line("tanpa-langkah", "Belum ada langkah.")))
            .when(!rows.is_empty(), |panel| {
                panel.child(chip("susun-risiko", &text::risk(risk))).child(step_list(rows))
            })
            .when(unproven > 0, |panel| {
                let text = format!(
                    "{unproven} langkah belum punya tanda selesai. Di sana run-nya berhenti sebagai Perlu verifikasi \
                     sampai Anda memeriksa hasilnya sendiri."
                );
                panel.child(notice("susun-bukti", &Notice::new(Tone::Attention, text)))
            })
            .children(problem.map(|problem| notice("susun-masalah", &problem)))
            .child(self.step_form(builder, board, cx))
            .when(!builder.steps.is_empty(), |panel| panel.child(self.repeat_form(builder, cx)))
            .when(builder.reads(), |panel| panel.child(self.report_form(builder, cx)))
            .child(
                div()
                    .pt_4()
                    .border_t_1()
                    .border_color(theme::now().border)
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .child(button(
                        "simpan-versi",
                        self.busy.unwrap_or("Simpan sebagai versi baru"),
                        Look::Primary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| shell.save_steps(window, cx)),
                    ))
                    .child(button(
                        "batal-susun",
                        "Batal",
                        Look::Secondary,
                        is_ready,
                        cx.listener(|shell, _, window, cx| {
                            shell.notice = None;
                            shell.leave_builder(window, cx);
                        }),
                    )),
            )
    }

    /// Isian yang belum tersimpan tidak pernah hilang tanpa ditanyakan.
    fn doubt_panel(&self, doubt: Doubt, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let (text, keep) = match doubt {
            Doubt::Unfinished => ("Langkah yang sedang Anda isi belum masuk ke daftar.", "Kembali mengisi"),
            Doubt::Leaving => ("Perubahan di susunan ini belum disimpan.", "Lanjut menyusun"),
        };
        let choices = match doubt {
            Doubt::Unfinished => [
                button(
                    "masukkan-lalu-simpan",
                    "Masukkan, lalu simpan",
                    Look::Primary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| {
                        shell.change_builder(|builder| builder.doubt = None, cx);
                        if shell.add_step(window, cx) {
                            shell.store_steps(window, cx);
                        } else {
                            shell.scroll.go_to(FORM);
                        }
                    }),
                ),
                button(
                    "simpan-tanpa",
                    "Simpan tanpa langkah itu",
                    Look::Secondary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| {
                        shell.drop_step(window, cx);
                        shell.store_steps(window, cx);
                    }),
                ),
            ],
            Doubt::Leaving => [
                button(
                    "simpan-dulu",
                    "Simpan sebagai versi baru",
                    Look::Primary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.save_steps(window, cx)),
                ),
                button(
                    "buang-susunan",
                    "Buang perubahannya",
                    Look::Secondary,
                    is_ready,
                    cx.listener(|shell, _, window, cx| shell.discard_steps(window, cx)),
                ),
            ],
        };
        let stay = button(
            "lanjut-menyusun",
            keep,
            Look::Plain,
            is_ready,
            cx.listener(|shell, _, _, cx| {
                shell.change_builder(|builder| (builder.doubt, builder.wanted) = (None, None), cx);
            }),
        );
        div()
            .flex()
            .flex_col()
            .gap_3()
            .child(notice("susun-tanya", &Notice::new(Tone::Attention, text)))
            .child(div().flex().flex_wrap().gap_3().children(choices).child(stay))
    }

    /// Muncul begitu ada langkah yang membaca, karena hanya itu bahannya.
    fn report_form(&self, builder: &Builder, cx: &mut Context<Self>) -> Div {
        let agents = self.opened().into_iter().flat_map(|opened| &opened.office.agents);
        let agents = agents.filter(|agent| agent.is_active).enumerate().map(|(index, agent)| {
            let id = agent.id.clone();
            radio(
                format!("pilih-pelapor-{index}"),
                spelled(&agent.name).into_owned(),
                builder.reporter.as_ref() == Some(&agent.id),
                cx.listener(move |shell, _, _, cx| {
                    let id = id.clone();
                    shell.change_builder(|builder| builder.reporter = Some(id), cx);
                }),
            )
        });
        let agents: Vec<_> = agents.collect();
        div()
            .pt_4()
            .border_t_1()
            .border_color(theme::now().border)
            .flex()
            .flex_col()
            .gap_3()
            .max_w(px(560.))
            .child(muted(
                "laporan-bantuan",
                "Sesudah semua langkahnya selesai, teks yang dibaca diberikan ke agen ini, dan laporannya masuk ke Tugas \
                 untuk Anda tinjau. Model di perangkat ini langsung mengerjakannya. Model cloud menunggu persetujuan \
                 Anda, karena isinya keluar dari perangkat.",
            ))
            .child(builder.report.clone())
            .child(labelled("pilih-pelapor-label", "Agen", group("pilih-pelapor", "Agen").children(agents)))
    }

    fn step_form(&self, builder: &Builder, board: &Board, cx: &mut Context<Self>) -> Div {
        let enabled = board.targets.iter().filter(|target| target.is_enabled);
        let targets = enabled.clone().enumerate().map(|(index, target)| {
            let id = target.id.clone();
            radio(
                format!("pilih-aplikasi-{index}"),
                spelled(&target.name).into_owned(),
                builder.target.as_ref() == Some(&target.id),
                cx.listener(move |shell, _, _, cx| {
                    let id = id.clone();
                    shell.change_builder(
                        |builder| {
                            (builder.target, builder.action) = (Some(id), None);
                            builder.forget_choices();
                        },
                        cx,
                    );
                }),
            )
        });
        let targets: Vec<_> = targets.collect();
        let chosen = enabled.clone().find(|target| builder.target.as_ref() == Some(&target.id));
        // Balasan hanya ditawarkan COSMUS sendiri sebagai jawaban atas perintah membalas.
        let planned = |key: &&ActionKey| **key != ActionKey::ScreenReply;
        let actions = chosen.iter().flat_map(|target| &target.allowed).filter(planned).map(|key| {
            let key = *key;
            radio(
                format!("pilih-aksi-{}", key.as_str()),
                text::action_key(key),
                builder.action == Some(key),
                cx.listener(move |shell, _, _, cx| shell.choose_action(key, cx)),
            )
        });
        let actions: Vec<_> = actions.collect();
        let heading = match builder.editing {
            Some(at) => format!("Mengubah langkah {}", at + 1),
            None => "Langkah baru".into(),
        };
        let form = div()
            .relative()
            .child(self.scroll.mark(FORM))
            .pt_4()
            .border_t_1()
            .border_color(theme::now().border)
            .flex()
            .flex_col()
            .gap_3()
            .child(muted("langkah-baru", heading));
        let form = if targets.is_empty() {
            form.child(line("tanpa-target", "Izinkan sebuah aplikasi dulu, supaya bisa dipakai di sini."))
        } else {
            form.child(labelled(
                "pilih-aplikasi-label",
                "Aplikasi",
                group("pilih-aplikasi", "Aplikasi").children(targets),
            ))
        };
        form.when(!actions.is_empty(), |form| {
            form.child(labelled("pilih-aksi-label", "Aksi", group("pilih-aksi", "Aksi").children(actions)))
        })
        .children(self.action_form(builder, cx))
        .children(builder.stray_lines(cx).map(|_| self.stray_panel(builder, cx)))
        .children(self.stage_form(builder, cx))
        .child(
            div()
                .flex()
                .flex_wrap()
                .gap_3()
                .child(button(
                    "tambah-langkah",
                    if builder.editing.is_some() { "Simpan langkah ini" } else { "Tambah langkah" },
                    Look::Secondary,
                    self.busy.is_none(),
                    cx.listener(|shell, _, window, cx| _ = shell.add_step(window, cx)),
                ))
                .when(builder.action.is_some(), |row| {
                    row.child(button(
                        "batal-langkah",
                        if builder.editing.is_some() { "Biarkan seperti semula" } else { "Kosongkan isian" },
                        Look::Plain,
                        self.busy.is_none(),
                        cx.listener(|shell, _, window, cx| {
                            shell.notice = None;
                            shell.drop_step(window, cx);
                        }),
                    ))
                }),
        )
    }

    /// Asal nilainya, dan kolomnya bila ditulis di sini.
    fn valued(&self, form: Div, builder: &Builder, value: &Entity<TextField>, cx: &mut Context<Self>) -> Div {
        let form = form.child(self.source_form(builder, cx));
        match &builder.stages.source {
            Source::Written => form.child(value.clone()),
            Source::Asked => form.child(builder.question.clone()),
            Source::Taken(_) => form,
        }
    }

    /// Teksnya tetap utuh sampai orangnya memilih cara memperbaikinya.
    fn stray_panel(&self, builder: &Builder, cx: &mut Context<Self>) -> Div {
        let is_typed = builder.action == Some(ActionKey::ScreenType);
        let why = if is_typed { TYPED_LINES } else { SINGLE_LINE };
        div()
            .max_w(px(560.))
            .flex()
            .flex_col()
            .gap_2()
            .child(notice("baris-baru", &Notice::new(Tone::Attention, why)))
            .child(div().flex().child(button(
                "satukan-baris",
                "Jadikan satu baris dengan spasi",
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.join_lines(window, cx)),
            )))
    }

    fn file_form(&self, form: Div, builder: &Builder, cx: &mut Context<Self>) -> Div {
        let help = "Pilih satu dokumen dari perangkat ini. Bila isinya berubah sesudah dipilih, langkahnya berhenti dan \
                    berkasnya tidak dibuka. Program, skrip, halaman web, dan dokumen bermakro tidak bisa dipakai.";
        form.child(muted("berkas-bantuan", help))
            .children(builder.file.as_ref().map(|file| line("berkas-terpilih", text::file(file))))
            .child(div().flex().child(button(
                "pilih-berkas",
                if builder.file.is_some() { "Pilih berkas lain" } else { "Pilih berkas" },
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.choose_file(window, cx)),
            )))
    }

    /// Isian yang hanya berarti untuk aksi yang dipilih.
    fn action_form(&self, builder: &Builder, cx: &mut Context<Self>) -> Option<Div> {
        let form = div().flex().flex_col().gap_3().max_w(px(560.));
        let key = match builder.action? {
            ActionKey::Launch | ActionKey::ScreenReply | ActionKey::RunModel => return None,
            ActionKey::Focus => return Some(form.child(builder.window.clone())),
            ActionKey::ScreenRead => {
                let help = "Semua tulisan di jendela itu dibaca, lalu gambarnya langsung dilepas. Tanpa judul, \
                            aplikasinya harus punya tepat satu jendela.";
                return Some(form.child(muted("baca-bantuan", help)).child(builder.window.clone()));
            }
            ActionKey::ScreenScroll => return Some(glides(form, builder, cx)),
            ActionKey::OpenFile => return Some(self.file_form(form, builder, cx)),
            ActionKey::OpenUrl => {
                let help = "Tulis alamat lengkapnya, misalnya https://contoh.id/pesanan. Browser itu membukanya dengan \
                            akun yang sedang masuk di sana, dan Anda ditanya dulu setiap kali. Halaman yang dialihkan \
                            ke situs lain berakhir Perlu verifikasi.";
                return Some(form.child(muted("alamat-bantuan", help)).child(builder.address.clone()));
            }
            key => key,
        };
        let target = self.board().and_then(|board| {
            board.targets.iter().find(|target| builder.target.as_ref() == Some(&target.id))
        });
        let is_browser = target.is_some_and(|target| standing(&target.app, false) == Standing::Browser);
        let has_control = !matches!(key, ActionKey::Menu | ActionKey::Shortcut);
        let form = match key {
            ActionKey::Menu => form
                .child(muted(
                    "menu-bantuan",
                    "Tulis nama menu di tiap tingkatnya, persis seperti di bilah menu aplikasinya. Menu yang menghapus, \
                     membayar, mengubah izin, atau menjalankan program tidak bisa dipakai.",
                ))
                .child(builder.path.clone())
                .child(builder.window.clone()),
            ActionKey::Shortcut => form
                .child(muted(
                    "pintasan-bantuan",
                    "COSMUS menekan butir menu yang memakai pintasan itu, dan hanya bila butirnya tepat satu.",
                ))
                .child(shortcuts(builder, cx))
                .child(builder.window.clone()),
            _ => form,
        };
        let is_on_screen = matches!(
            key,
            ActionKey::ScreenType | ActionKey::ScreenPress | ActionKey::ScreenDrag | ActionKey::ScreenTour
        );
        let inspect = button(
            "periksa-aplikasi",
            if builder.seen().is_some() { "Periksa lagi" } else { "Periksa aplikasi" },
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.inspect(window, cx)),
        );
        let help = if is_on_screen {
            "COSMUS menangkap jendelanya sekali, membaca tulisannya di perangkat ini, lalu melepas gambarnya. Yang \
             pertama kali bisa memakan waktu sekitar satu menit."
        } else {
            "COSMUS membaca nama kolom dan tombol di aplikasi itu, tanpa isinya. Kolom rahasia dan tombol di luar \
             cakupan tidak ditampilkan."
        };
        let form = form.child(muted("periksa-bantuan", help)).child(div().flex().child(inspect));
        let form = if is_on_screen {
            form.child(marks(builder, key == ActionKey::ScreenTour, cx))
        } else {
            let chosen = builder.control.as_ref();
            let controls = with_chosen(builder.fitting(is_browser), chosen);
            let is_missing = is_browser && builder.seen().is_some() && controls.is_empty();
            let form = form.when(is_browser && key != ActionKey::Read, |form| {
                form.child(muted("situs-bantuan", ON_SITE))
            });
            let form = form.when(is_missing, |form| {
                let text =
                    "Tidak ada yang cocok di halaman yang terbuka. Buka halamannya, lalu periksa lagi.";
                form.child(muted("situs-kosong", text))
            });
            form.when(has_control, |form| {
                form.child(choices(
                    "kontrol",
                    "kontrol-label",
                    "Kontrol",
                    &controls,
                    chosen,
                    cx,
                    Builder::choose_control,
                ))
            })
        };
        Some(match key {
            ActionKey::ScreenTour => tours(form, builder, cx),
            ActionKey::SetText => self.valued(form, builder, &builder.value, cx),
            ActionKey::ScreenType => self.valued(form.child(sides(builder, cx)), builder, &builder.typed, cx),
            ActionKey::ScreenPress | ActionKey::ScreenDrag => {
                let form = form.when(key == ActionKey::ScreenDrag, |form| form.child(goals(builder, cx)));
                let help = "Tulis tulisan yang baru muncul bila berhasil, misalnya “Terkirim”. Tanpa itu, langkah ini \
                            selalu berakhir Perlu verifikasi.";
                form.child(muted("tanda-bantuan", help)).child(builder.sign_on_screen.clone())
            }
            ActionKey::Select => form.child(builder.choice.clone()),
            ActionKey::Key if matches!(builder.stroke, Stroke::Tab | Stroke::BackTab) => {
                form.child(strokes(builder, cx))
            }
            ActionKey::Invoke | ActionKey::Menu | ActionKey::Shortcut | ActionKey::Key => {
                let form = form.when(key == ActionKey::Key, |form| form.child(strokes(builder, cx)));
                let signs = with_chosen(builder.signs(), builder.sign.as_ref());
                let help = "Pilih kolom atau teks yang membuktikan langkahnya berhasil. Tanpa itu, langkah ini \
                            selalu berakhir Perlu verifikasi.";
                form.child(muted("tanda-bantuan", help))
                    .child(choices(
                        "tanda",
                        "tanda-label",
                        "Tanda selesai",
                        &signs,
                        builder.sign.as_ref(),
                        cx,
                        |builder, sign| {
                            builder.sign = (builder.sign.as_ref() != Some(&sign)).then_some(sign);
                        },
                    ))
                    .when(builder.sign.is_some(), |form| form.child(builder.sign_text.clone()))
            }
            _ => form,
        })
    }
}

const ON_SITE: &str = "Hanya kolom, pilihan, dan tombol di dalam halaman https yang bisa dipakai. Langkahnya terikat \
                       pada situs itu, dan berhenti bila halamannya sudah berganti ke situs lain.";

fn strokes(builder: &Builder, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let strokes = [
        ("tombol-tab", Stroke::Tab),
        ("tombol-mundur", Stroke::BackTab),
        ("tombol-enter", Stroke::Enter),
        ("tombol-escape", Stroke::Escape),
    ];
    let rows = strokes.map(|(id, stroke)| {
        radio(
            id.into(),
            text::stroke(stroke),
            builder.stroke == stroke,
            cx.listener(move |shell, _, _, cx| {
                shell.change_builder(|builder| builder.stroke = stroke, cx);
            }),
        )
    });
    let help = "Tab memindahkan kursor ke kolom lain. Enter bisa mengirim yang sudah diisi, jadi dinilai seperti tombol \
                kirim.";
    div().flex().flex_col().gap_2().child(muted("tombol-bantuan", help)).child(labelled(
        "tombol-label",
        "Tombol papan ketik",
        group("tombol", "Tombol papan ketik").children(rows),
    ))
}

fn shortcuts(builder: &Builder, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let rows = Shortcut::ALL.into_iter().enumerate().map(|(index, shortcut)| {
        radio(
            format!("pintasan-{index}"),
            text::shortcut(shortcut),
            builder.shortcut == shortcut,
            cx.listener(move |shell, _, _, cx| {
                shell.change_builder(|builder| builder.shortcut = shortcut, cx);
            }),
        )
    });
    let rows: Vec<_> = rows.collect();
    labelled("pintasan-label", "Pintasan", group("pintasan", "Pintasan").children(rows))
}

/// Yang terlihat di aplikasinya. Pilihan dari pemeriksaan sebelumnya tetap ada, walaupun tidak terlihat sekarang.
fn with_chosen<'a, T: Clone + PartialEq + 'a>(
    seen: impl Iterator<Item = &'a T>,
    chosen: Option<&T>,
) -> Vec<T> {
    let mut seen: Vec<T> = seen.cloned().collect();
    if let Some(chosen) = chosen.filter(|chosen| !seen.contains(chosen)) {
        seen.insert(0, chosen.clone());
    }
    seen
}

/// Tulisan dari aplikasi lain, dengan karakter tak terlihat yang dieja.
///
/// Untuk membuka percakapan, yang dipilih bisa lebih dari satu.
fn marks(builder: &Builder, is_tour: bool, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let seen = builder.seen().map(|seen| seen.marks.as_slice()).unwrap_or_default();
    let seen = with_chosen(seen.iter(), builder.mark.as_ref());
    let rows = seen.iter().enumerate().map(|(index, mark)| {
        let picked = mark.clone();
        let window = mark.window.as_deref().map(|window| format!(" · {}", spelled(window)));
        radio(
            format!("tulisan-{index}"),
            format!("{}{}", spelled(&mark.text), window.unwrap_or_default()),
            if is_tour { builder.talks.contains(&mark.text) } else { builder.mark.as_ref() == Some(mark) },
            cx.listener(move |shell, _, _, cx| {
                let picked = picked.clone();
                shell.change_builder(
                    |builder| {
                        if !is_tour {
                            builder.mark = Some(picked);
                        } else if builder.talks.contains(&picked.text) {
                            builder.talks.retain(|name| *name != picked.text);
                        } else {
                            builder.talks.push(picked.text);
                        }
                    },
                    cx,
                );
            }),
        )
        .when(is_tour, |row| row.role(Role::CheckBox))
    });
    let rows: Vec<_> = rows.collect();
    let label = if is_tour { "Percakapan yang dibuka" } else { "Tulisan di layar" };
    labelled("tulisan-label", label, group("tulisan", label).children(rows))
}

/// Tulisan lain di jendela yang sama, tempat tarikannya dilepas.
fn goals(builder: &Builder, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let seen = builder.seen().map(|seen| seen.marks.as_slice()).unwrap_or_default();
    let from = builder.mark.as_ref();
    let is_near = |mark: &&Mark| from.is_none_or(|from| from.window == mark.window && from != *mark);
    let rows = with_chosen(seen.iter().filter(is_near), builder.goal.as_ref());
    let rows = rows.into_iter().enumerate().map(|(index, mark)| {
        radio(
            format!("tujuan-{index}"),
            spelled(&mark.text).into_owned(),
            builder.goal.as_ref() == Some(&mark),
            cx.listener(move |shell, _, _, cx| {
                let mark = mark.clone();
                shell.change_builder(|builder| builder.goal = Some(mark), cx);
            }),
        )
    });
    let rows: Vec<_> = rows.collect();
    labelled("tujuan-label", "Dilepas di", group("tujuan", "Dilepas di").children(rows))
}

fn sides(builder: &Builder, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let sides = [
        ("letak-di", Side::On, "Tepat di tulisannya"),
        ("letak-kanan", Side::Right, "Di kanannya"),
        ("letak-bawah", Side::Below, "Di bawahnya"),
    ];
    let rows = sides.map(|(id, side, label)| {
        radio(
            id.into(),
            label,
            builder.side == side,
            cx.listener(move |shell, _, _, cx| shell.change_builder(|builder| builder.side = side, cx)),
        )
    });
    labelled("letak-label", "Letak kolomnya", group("letak", "Letak kolomnya").children(rows))
}

fn tours(form: Div, builder: &Builder, cx: &mut Context<Shell>) -> Div {
    let help = "Pilih percakapan dari daftar di atas, atau tulis namanya persis seperti di aplikasinya. Hanya nama itu \
                yang diklik. Pesan yang tampil bisa tercatat sudah dibaca. Percakapan yang sedang terbuka tidak ada di \
                daftar pilihan, jadi tulis namanya.";
    form.child(muted("percakapan-bantuan", help))
        .child(builder.names.clone())
        .child(ways(builder, cx))
        .child(counts(builder, TOUR_PAGES, "Paling banyak, tiap percakapan", cx))
}

fn glides(form: Div, builder: &Builder, cx: &mut Context<Shell>) -> Div {
    let pane = builder.glide.0;
    let panes = [("bagian-kiri", Pane::Left), ("bagian-tengah", Pane::Middle), ("bagian-kanan", Pane::Right)];
    let panes = panes.map(|(id, choice)| {
        radio(
            id.into(),
            text::pane(choice),
            pane == choice,
            cx.listener(move |shell, _, _, cx| {
                shell.change_builder(|builder| builder.glide.0 = choice, cx);
            }),
        )
    });
    let help = "COSMUS menggulir jendela itu dan membaca tiap layarnya, lalu berhenti bila isinya habis. Tulisan yang \
                tampil di dua layar hanya dicatat sekali. Aplikasi percakapan bisa menandai pesan yang tampil sebagai \
                sudah dibaca. Tanpa judul, aplikasinya harus punya tepat satu jendela.";
    form.child(muted("gulir-bantuan", help))
        .child(builder.window.clone())
        .child(labelled(
            "bagian-label",
            "Bagian yang digulir",
            group("bagian", "Bagian yang digulir").children(panes),
        ))
        .child(ways(builder, cx))
        .child(counts(builder, SCROLL_PAGES, "Paling banyak", cx))
}

fn ways(builder: &Builder, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let ways = [("arah-atas", Way::Up), ("arah-bawah", Way::Down)].map(|(id, choice)| {
        radio(
            id.into(),
            text::way(choice),
            builder.glide.1 == choice,
            cx.listener(move |shell, _, _, cx| {
                shell.change_builder(|builder| builder.glide.1 = choice, cx);
            }),
        )
    });
    labelled("arah-label", "Arah", group("arah", "Arah").children(ways))
}

fn counts(
    builder: &Builder,
    choices: std::ops::RangeInclusive<u8>,
    label: &'static str,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let counts = choices.map(|choice| {
        radio(
            format!("layar-{choice}"),
            format!("{choice} layar"),
            builder.glide.2 == choice,
            cx.listener(move |shell, _, _, cx| {
                shell.change_builder(|builder| builder.glide.2 = choice, cx);
            }),
        )
    });
    let counts: Vec<_> = counts.collect();
    labelled("layar-label", label, group("layar", label).children(counts))
}

fn choices(
    id: &'static str,
    heading: &'static str,
    label: &'static str,
    controls: &[Control],
    chosen: Option<&Control>,
    cx: &mut Context<Shell>,
    choose: fn(&mut Builder, Control),
) -> impl IntoElement + use<> {
    let rows = controls.iter().enumerate().map(|(index, control)| {
        let picked = control.clone();
        let place = [&control.window, &control.origin].into_iter().flatten();
        let place: String = place.map(|place| format!(" · {}", spelled(place))).collect();
        let name = format!("{} · {}{place}", text::control_name(control), text::control_kind(control.kind));
        radio(
            format!("{id}-{index}"),
            name,
            chosen == Some(control),
            cx.listener(move |shell, _, _, cx| {
                let picked = picked.clone();
                shell.change_builder(|builder| choose(builder, picked), cx);
            }),
        )
    });
    let rows: Vec<_> = rows.collect();
    labelled(heading, label, group(id, label).children(rows))
}

pub(crate) fn radio(
    id: String,
    label: impl Into<gpui::SharedString>,
    is_chosen: bool,
    on_click: impl Fn(&gpui::ClickEvent, &mut Window, &mut gpui::App) + 'static,
) -> Pressable {
    button(id, label, if is_chosen { Look::Chosen } else { Look::Secondary }, true, on_click)
        .role(Role::RadioButton)
        .aria_toggled(is_chosen.into())
}
