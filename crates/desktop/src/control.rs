//! Kendali AI di halaman Otomasi: menulis tujuannya, menyetujui sesinya satu kali, menjawab langkah yang ditanyakan,
//! dan mengikuti jalannya. Yang menilai dan menjalankan langkahnya ada di `cosmus_app_core`, bukan di sini. Aturannya di
//! `docs/06-security.md` bagian "Kendali AI".

use std::{sync::Arc, time::Duration};

use cosmus_app_core::{
    Action, AppError, AppGrant, Board, Brain, Confirmation, ControlPreview, ControlRequest, ControlRun,
    ControlStep, GuestRequest, Mandate, Manner,
    automation::{
        APPROVAL_MS, ActionKey, CONTROL_ROUNDS, ControlStatus, GOAL_CHARS, USUAL_MINUTES, USUAL_STEPS,
    },
    control_act,
    rules::{Ability, Route},
    shown, spelled,
};
use cosmus_presence::{Act, Reason};
use gpui::{AnyElement, ClickEvent, Context, Div, Entity, SharedString, Task, Window, div, prelude::*, px};

use crate::{
    consent::{described, told, window_of},
    feed::Feed,
    film::{Player, about as about_film},
    flows::{FlowDesk, Shown, outside, row, step_list},
    review::{Review, detail, literal},
    safekeeping::{Said, confirm, said},
    sending::hidden,
    shell::{Goal, Page, Screen, Shell},
    tasks::{labelled, radio},
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    theme,
    widgets::{
        self, Icon, Look, button, chip, choice_row, fact, group, line, muted, notice, panel, passage, title,
    },
};

/// Batas langkah dan menit yang bisa dipilih, dari yang paling sempit.
const SIZES: [(&str, u8, u8); 3] =
    [("Singkat", 10, 5), ("Biasa", USUAL_STEPS, USUAL_MINUTES), ("Panjang", 60, 30)];
const USUAL: usize = 1;

const KINDS: &str = "Langkah biasa berjalan sendiri: membaca, menggulir, mengisi kolom, dan menekan tombol yang tidak \
                     mengirim apa pun. Yang mengirim, menyimpan, menerbitkan, atau menjawab sebuah dialog ditanyakan dulu \
                     satu per satu. Membayar, menghapus, login, dan mengisi kolom rahasia tidak pernah dilakukan.";
const WAYS_TO_STOP: &str = "Sesinya berhenti bila Anda memakai mouse atau papan ketik saat COSMUS bekerja, menekan \
                            Hentikan otomasi, membatalkannya, atau mengunci komputernya.";

/// Untuk mode penunjuk.
const GUIDES: &str = "COSMUS menandai tempatnya dengan bingkai, satu langkah setiap kali, dan Anda yang menekan atau \
                      mengisinya. COSMUS tidak menekan, mengetik, atau menggulir apa pun. Yang membayar, menghapus, login, \
                      dan kolom rahasia tidak pernah ditunjukkan.";
const WAYS_TO_STOP_GUIDE: &str = "Sesinya berhenti bila Anda menekan Hentikan sesi atau Hentikan otomasi, mengunci \
                                  komputernya, atau batasnya tercapai.";

/// Teks putaran atau bacaan yang sedang dibuka, dengan ID-nya. Kosong sesudah masa simpannya.
pub(crate) type Kept = (String, Option<String>);

/// Bagian Kendali AI dari meja kerja.
pub(crate) struct ControlDesk {
    goal: Entity<TextField>,
    manner: Manner,
    /// Nomor di [`SIZES`].
    size: usize,
    pub asking: Option<Asking>,
    opened: Option<Kept>,
    /// Rekaman yang sedang dibuka.
    pub film: Option<Entity<Player>>,
}

impl ControlDesk {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let label = "Tujuan untuk AI";
        let example = "Misalnya: baca semua chat grup Gudang hari ini, lalu laporkan stok yang disebut";
        let field = |cx: &mut Context<TextField>| {
            TextField::new("tujuan-kendali", Kind::Lines, label, example, GOAL_CHARS, cx)
                .rows(3)
                .takes_speech()
        };
        Self {
            goal: cx.new(field),
            manner: Manner::Acts,
            size: USUAL,
            asking: None,
            opened: None,
            film: None,
        }
    }

    /// Persetujuan, rekaman, dan teks yang dibuka tidak ikut saat layarnya ditinggalkan. Tujuan yang sedang ditulis tetap ada.
    pub fn leave(&mut self) {
        (self.asking, self.opened, self.film) = (None, None, None);
    }
}

/// Satu langkah pilihan AI yang menunggu jawaban, seperti yang tampil di persetujuannya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StepAsk {
    run_id: String,
    step_id: String,
    number: usize,
    mandate: Mandate,
    action: Action,
    asked_at_ms: i64,
}

impl StepAsk {
    pub fn act(&self) -> Act {
        control_act(&self.step_id)
    }

    fn of(run: &ControlRun, step: &ControlStep) -> Option<Self> {
        Some(Self {
            run_id: run.run_id.clone(),
            step_id: step.id.clone(),
            number: step.number,
            mandate: run.mandate.clone()?,
            action: step.action.clone()?,
            asked_at_ms: step.created_at_ms,
        })
    }

    fn deed(&self) -> String {
        text::deed(&self.mandate.target.name, &self.action)
    }
}

enum Question {
    Start {
        preview: Arc<ControlPreview>,
        agent: String,
        system: SharedString,
        prompt: SharedString,
        has_hidden: bool,
        /// Permintaan agen coding yang dijawab di sini.
        request: Option<Box<GuestRequest>>,
    },
    Step(Arc<StepAsk>),
}

/// Satu persetujuan yang sedang dibaca.
pub(crate) struct Asking {
    question: Question,
    /// Dibuka dari daftar yang menunggu, jadi sesudah dijawab kembali ke sana.
    is_listed: bool,
    pub review: Review,
    /// Sisa waktunya berjalan di layar.
    _tick: Task<()>,
}

impl Asking {
    fn new(
        question: Question,
        is_listed: bool,
        size: Option<String>,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Self {
        let tick = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    return;
                }
            }
        });
        Self { question, is_listed, review: Review::new(size, window, cx), _tick: tick }
    }
}

fn limits(steps: u8, minutes: u8) -> String {
    format!("paling banyak {steps} langkah dan {minutes} menit")
}

// Tindakan

impl Shell {
    /// Langkah pilihan AI yang menunggu jawaban pengguna ini.
    pub(crate) fn waiting_controls(&self) -> impl Iterator<Item = (&ControlRun, &ControlStep)> {
        let may_answer = self.may(Ability::Approve);
        let runs = self.board().map(|board| board.controls.as_slice()).unwrap_or_default();
        let runs = runs.iter().filter(move |run| may_answer && run.is_running);
        runs.flat_map(|run| run.steps.iter().map(move |step| (run, step)))
            .filter(|(_, step)| step.status == ControlStatus::Waiting)
    }

    fn change_control(&mut self, change: impl FnOnce(&mut ControlDesk), cx: &mut Context<Self>) {
        self.change_flows(|flows| change(&mut flows.control), cx);
    }

    fn asking(&self) -> Option<&Asking> {
        self.desk.as_ref()?.flows.control.asking.as_ref()
    }

    /// Mengisi tujuannya dari percakapan suara, lalu membuka persetujuannya.
    pub(crate) fn steer_to(
        &mut self,
        target_id: String,
        goal: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.desk.as_ref().map(|desk| desk.flows.control.goal.clone()) else { return };
        field.update(cx, |field, cx| field.set_text(goal, window, cx));
        if self.current_project().is_none() {
            let text = "Buat proyek dulu di halaman Tugas. Tujuannya sudah terisi di sini.";
            self.notice = Some(Notice::new(Tone::Attention, text));
            return cx.notify();
        }
        self.preview_control(target_id, window, cx);
    }

    /// Melihat jendelanya satu kali dan menyusun persetujuannya. Belum ada yang dikirim atau dijalankan.
    fn preview_control(&mut self, target_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(control) = self.desk.as_ref().map(|desk| &desk.flows.control) else { return };
        let (goal, (_, steps, minutes)) = (control.goal.read(cx).text().to_owned(), SIZES[control.size]);
        let manner = control.manner;
        if goal.trim().is_empty() {
            self.notice = Some(Notice::new(Tone::Attention, "Tulis tujuannya dulu."));
            cx.notify();
            return;
        }
        let brain = match (self.chosen_cloud(), self.chosen_local()) {
            (Some(model), _) => Brain::Away { profile_id: model.id.clone(), profile_version: model.version },
            (None, local) => Brain::Here(local.map(|model| model.model_ref.clone())),
        };
        let Some((agent_id, agent)) = self.first_agent(cx) else { return };
        let Some(project_id) = self.current_project() else { return };
        let work = async move |feed: Arc<Feed>| {
            let request = ControlRequest {
                project_id: &project_id,
                agent_id: &agent_id,
                target_id: &target_id,
                goal: &goal,
                brain: &brain,
                manner,
                steps,
                minutes,
            };
            feed.app.preview_control(&request).await
        };
        let then = |shell: &mut Self,
                    preview: Result<ControlPreview, AppError>,
                    window: &mut Window,
                    cx: &mut Context<Self>| {
            let preview = match preview {
                Ok(preview) => preview,
                Err(error) => return shell.note(&error),
            };
            // Selama disiapkan, pengguna bisa sudah pindah halaman.
            if shell.screen() == Screen::Workflows {
                shell.ask_to_start(preview, agent, None, false, window, cx);
            }
        };
        self.run_async("Melihat aplikasinya…", work, then, window, cx);
    }

    /// Agen tim yang hasilnya tercatat atas namanya.
    fn first_agent(&mut self, cx: &mut Context<Self>) -> Option<(String, String)> {
        let agent =
            self.opened().and_then(|opened| opened.office.agents.iter().find(|agent| agent.is_active));
        let found = agent.map(|agent| (agent.id.clone(), agent.name.clone()));
        if found.is_none() {
            self.notice =
                Some(Notice::new(Tone::Attention, "Belum ada agen yang bekerja di ruang kerja ini."));
            cx.notify();
        }
        found
    }

    /// Membuka persetujuan untuk satu sesi.
    fn ask_to_start(
        &mut self,
        preview: ControlPreview,
        agent: String,
        request: Option<GuestRequest>,
        is_listed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (system, prompt) = (spelled(&preview.system), spelled(&preview.prompt));
        let has_hidden = system != preview.system || prompt != preview.prompt;
        let chars = preview.system.chars().count() + preview.prompt.chars().count();
        let question = Question::Start {
            system: system.into_owned().into(),
            prompt: prompt.into_owned().into(),
            preview: Arc::new(preview),
            agent,
            has_hidden,
            request: request.map(Box::new),
        };
        let size = Some(format!("{} karakter", text::count(chars)));
        let asking = Asking::new(question, is_listed, size, window, cx);
        self.change_control(|control| control.asking = Some(asking), cx);
    }

    /// Membuka permintaan satu agen coding. Hanya karena tombolnya ditekan, dan jendela aplikasinya baru dilihat di sini.
    pub(crate) fn open_guest_request(
        &mut self,
        request_id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let found = self.guest_requests().iter().find(|request| request.id == request_id).cloned();
        let Some(request) = found.filter(|_| self.busy.is_none()) else { return };
        let Some((agent_id, agent)) = self.first_agent(cx) else { return };
        let Some(project_id) = self.current_project() else {
            self.notice =
                Some(Notice::new(Tone::Attention, "Buat proyek di Tugas dulu, tempat hasilnya disimpan."));
            cx.notify();
            return;
        };
        let (from, wanted) = (self.screen(), request.id.clone());
        let work = async move |feed: Arc<Feed>| feed.app.preview_guest(&wanted, &project_id, &agent_id).await;
        let then = move |shell: &mut Self,
                         preview: Result<ControlPreview, AppError>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            let preview = match preview {
                Ok(preview) => preview,
                Err(error) => return shell.note(&error),
            };
            if shell.screen() != from {
                return;
            }
            shell.turn_to(Page::Workflows, window, cx);
            if shell.screen() == Screen::Workflows {
                shell.ask_to_start(preview, agent, Some(request), from == Screen::Queue, window, cx);
            }
        };
        self.run_async("Melihat aplikasinya…", work, then, window, cx);
    }

    /// Membuka satu langkah yang ditanyakan. Hanya karena tombolnya ditekan, tidak pernah dengan sendirinya.
    pub(crate) fn open_control_step(&mut self, step_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let is_listed = self.screen() == Screen::Queue;
        let found = self.waiting_controls().find(|(_, step)| step.id == step_id);
        let Some(ask) = found.and_then(|(run, step)| StepAsk::of(run, step)) else { return };
        self.turn_to(Page::Workflows, window, cx);
        if self.screen() != Screen::Workflows {
            return;
        }
        if self.builder().is_none() {
            self.show_in_workflows(Shown::Control(ask.run_id.clone()), cx);
        }
        let asking = Asking::new(Question::Step(Arc::new(ask)), is_listed, None, window, cx);
        self.change_control(|control| control.asking = Some(asking), cx);
    }

    /// Menutup tanpa menjawab. Langkahnya tetap menunggu sampai waktunya lewat.
    pub(crate) fn close_control(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asking = self.desk.as_mut().and_then(|desk| desk.flows.control.asking.take());
        let Some(asking) = asking else { return };
        if asking.is_listed && self.screen() == Screen::Workflows {
            self.turn_to(Page::Queue, window, cx);
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Pertanyaan yang tidak berlaku lagi ditutup, misalnya karena sesinya berhenti selagi dibaca.
    pub(crate) fn drop_stale_control(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_stale = match self.asking().map(|asking| &asking.question) {
            None => return,
            Some(Question::Start { request: Some(request), .. })
                if !self.guest_requests().iter().any(|waiting| waiting.id == request.id) =>
            {
                // Permintaan yang sudah dijawab hilang dari daftarnya sebelum layarnya sempat menutup persetujuannya.
                self.busy.is_none()
            }
            Some(Question::Start { .. }) => self.is_automation_stopped(),
            Some(Question::Step(ask)) => !self.waiting_controls().any(|(_, step)| step.id == ask.step_id),
        };
        if is_stale {
            self.close_control(window, cx);
        }
    }

    fn step_time(&self, ask: &StepAsk) -> Duration {
        self.time_from(ask.asked_at_ms)
    }

    fn time_from(&self, asked_at_ms: i64) -> Duration {
        let left = asked_at_ms + APPROVAL_MS - self.feed.app.now_ms();
        Duration::from_millis(u64::try_from(left).unwrap_or(0))
    }

    fn accept_control(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(asking) = self.asking().filter(|asking| asking.review.accepts(event, now)) else { return };
        match &asking.question {
            Question::Start { preview, .. } => {
                let preview = preview.clone();
                self.start_control(preview, window, cx);
            }
            Question::Step(ask) if !self.step_time(ask).is_zero() => {
                let ask = ask.clone();
                self.allow_step(ask, window, cx);
            }
            Question::Step(_) => {}
        }
    }

    fn start_control(&mut self, preview: Arc<ControlPreview>, window: &mut Window, cx: &mut Context<Self>) {
        let (run_id, is_guest) = (preview.run_id().to_owned(), preview.mandate().guest.is_some());
        if self.needs_pin() {
            self.show_in_workflows(Shown::Control(run_id), cx);
            self.open_browser(Goal::Control(preview), window, cx);
            return;
        }
        let work = move |feed: &Feed| {
            let proof = confirm(feed, preview.act(), &start_reason(preview.mandate()))?;
            Ok(start(feed, &preview, proof))
        };
        let then = move |shell: &mut Self,
                         result: Result<Said, Notice>,
                         window: &mut Window,
                         cx: &mut Context<Self>| {
            // Verifikasi yang dibatalkan tidak mengubah apa pun, jadi persetujuannya tetap terbuka.
            let started = match result {
                Ok(started) => started,
                Err(refusal) => return shell.notice = Some(refusal),
            };
            shell.close_control(window, cx);
            if started.is_ok() {
                // Tujuan yang sedang ditulis orangnya bukan milik sesi yang diminta agen coding.
                if let Some(desk) = shell.desk.as_ref().filter(|_| !is_guest) {
                    desk.flows.control.goal.update(cx, |field, cx| field.clear(window, cx));
                }
                shell.show_in_workflows(Shown::Control(run_id), cx);
            }
            shell.notice = said(started);
        };
        self.run("Menunggu verifikasi…", work, then, window, cx);
    }

    fn allow_step(&mut self, ask: Arc<StepAsk>, window: &mut Window, cx: &mut Context<Self>) {
        if self.needs_pin() {
            self.open_browser(Goal::AllowStep(ask), window, cx);
            return;
        }
        let work = move |feed: &Feed| {
            let proof = confirm(feed, ask.act(), &step_reason(&ask))?;
            allow(feed, &ask, proof)
        };
        let then = |shell: &mut Self, result: Said, window: &mut Window, cx: &mut Context<Self>| {
            if result.is_ok() {
                shell.close_control(window, cx);
            }
            shell.notice = said(result);
        };
        self.run("Menunggu verifikasi…", work, then, window, cx);
    }

    fn refuse_control(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let step_id = match self.asking().map(|asking| &asking.question) {
            None => return,
            Some(Question::Start { request: Some(request), .. }) => {
                let request_id = request.id.clone();
                let then = |shell: &mut Self, (), window: &mut Window, cx: &mut Context<Self>| {
                    shell.close_control(window, cx);
                };
                return self.act("Menolak…", move |app| app.decline_guest(&request_id), then, window, cx);
            }
            Some(Question::Start { .. }) => return self.close_control(window, cx),
            Some(Question::Step(ask)) => ask.step_id.clone(),
        };
        let then = |shell: &mut Self, (), window: &mut Window, cx: &mut Context<Self>| {
            shell.close_control(window, cx);
        };
        self.act("Menolak…", move |app| app.decline_control(&step_id), then, window, cx);
    }

    /// Petunjuknya sudah diikuti, atau dilewati. COSMUS melihat layarnya lagi dan menyusun yang berikutnya.
    pub(crate) fn follow_control(&mut self, step_id: String, window: &mut Window, cx: &mut Context<Self>) {
        let then = |_: &mut Self, (), _: &mut Window, _: &mut Context<Self>| {};
        self.act("Melihat layarnya lagi…", move |app| app.follow_control(&step_id), then, window, cx);
    }

    /// Membuka atau menutup teks satu putaran atau satu bacaan.
    fn toggle_text(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let opened = self.desk.as_ref().and_then(|desk| desk.flows.control.opened.as_ref());
        if opened.is_some_and(|(shown, _)| *shown == id) {
            return self.change_control(|control| control.opened = None, cx);
        }
        let wanted = id.clone();
        let then = |shell: &mut Self, text: Option<String>, _: &mut Window, cx: &mut Context<Self>| {
            shell.change_control(|control| control.opened = Some((id, text)), cx);
        };
        self.act("Membuka catatannya…", move |app| app.control_text(&wanted), then, window, cx);
    }
}

/// Hanya dipanggil dari thread yang boleh memblokir.
pub(crate) fn start(feed: &Feed, preview: &ControlPreview, proof: Confirmation) -> Said {
    feed.app.start_control(preview, proof).map_err(|error| text::app_error(&error))?;
    let app = spelled(&preview.mandate().target.name).into_owned();
    let who = chooser(preview.mandate());
    let text = match preview.mandate().manner {
        Manner::Acts => {
            format!("{who} mulai bekerja di {app}. Biarkan mouse dan papan ketik sampai sesinya selesai.")
        }
        Manner::Points => format!("AI mulai memandu di {app}. Buka aplikasinya, lalu ikuti bingkainya."),
    };
    Ok(Notice::new(Tone::Good, text))
}

pub(crate) fn allow(feed: &Feed, ask: &StepAsk, proof: Confirmation) -> Said {
    feed.app.allow_control(&ask.step_id, proof).map_err(|error| text::app_error(&error))?;
    Ok(Notice::new(Tone::Good, format!("Langkah {} diizinkan.", ask.number)))
}

/// Yang memilih langkahnya, seperti yang disebut ke orangnya.
fn chooser(mandate: &Mandate) -> String {
    if mandate.guest.is_some() { spelled(&mandate.model).into_owned() } else { "AI".into() }
}

/// Kalimat di dialog bukti kehadiran milik OS. Satu bukti ini berlaku untuk mengendalikan aplikasinya dan, bila modelnya
/// di cloud, untuk mengirim tulisannya. Karena itu keduanya selalu disebut.
fn start_reason(mandate: &Mandate) -> String {
    let (app, mut limits) = (&mandate.target.name, limits(mandate.steps, mandate.minutes));
    if mandate.is_recorded {
        limits += ", dengan rekaman layar";
    }
    let deed = match mandate.manner {
        Manner::Acts => "mengendalikan",
        Manner::Points => "membaca dan memandu di",
    };
    if mandate.guest.is_some() {
        let who = &mandate.model;
        let exact = format!("mengizinkan {who} {deed} {app}, {limits}, dan menerima tulisan di jendelanya");
        let general =
            "mengizinkan satu agen coding mengendalikan satu aplikasi dan menerima tulisan di jendelanya";
        return if Reason::new(&exact).is_ok() { exact } else { general.into() };
    }
    let (exact, general) = match &mandate.host {
        Some(host) => (
            format!("mengizinkan AI {deed} {app}, {limits}, dan mengirim tulisan di jendelanya ke {host}"),
            format!("mengizinkan AI {deed} satu aplikasi dan mengirim tulisan di jendelanya ke model cloud"),
        ),
        None => {
            (format!("mengizinkan AI {deed} {app}, {limits}"), format!("mengizinkan AI {deed} satu aplikasi"))
        }
    };
    if Reason::new(&exact).is_ok() { exact } else { general }
}

fn step_reason(ask: &StepAsk) -> String {
    let exact = format!("mengizinkan satu langkah pilihan AI: {}", ask.deed());
    if Reason::new(&exact).is_ok() { exact } else { "mengizinkan satu langkah pilihan AI".into() }
}

// Gambar

impl Shell {
    /// Kartu untuk memulai satu sesi di aplikasi yang sudah diizinkan.
    pub(crate) fn control_card(
        &self,
        flows: &FlowDesk,
        board: &Board,
        target: &AppGrant,
        cx: &mut Context<Self>,
    ) -> Div {
        let app = spelled(&target.name).into_owned();
        let card = panel().flex().flex_col().gap_4().child(widgets::heading("kendali-judul", "Kendali AI"));
        if board.projects.is_empty() {
            return card.child(muted("kendali-tanpa-proyek", "Buat proyek di Tugas dulu."));
        }
        let points = flows.control.manner == Manner::Points;
        let about = if points {
            format!("Tulis yang ingin Anda lakukan di {app}, dan setujui satu kali. {GUIDES}")
        } else {
            format!(
                "Tulis satu tujuan dan setujui satu kali. AI lalu mengerjakannya sendiri di {app}, dan hasilnya \
                 menunggu Anda tinjau."
            )
        };
        let card = card.child(muted("kendali-bantuan", about));
        let ways =
            [(Manner::Acts, "Kerjakan untuk saya"), (Manner::Points, "Tunjukkan saja, saya yang menekan")];
        let ways: Vec<_> = ways
            .into_iter()
            .enumerate()
            .map(|(index, (manner, name))| {
                radio(
                    format!("cara-{index}"),
                    name,
                    flows.control.manner == manner,
                    cx.listener(move |shell, _, _, cx| {
                        shell.change_control(|control| control.manner = manner, cx);
                    }),
                )
            })
            .collect();
        let only_reads = !points && target.allowed.iter().all(|key| ActionKey::ON_REQUEST.contains(key));
        let running = board.controls.iter().find(|run| run.is_running);
        let is_stopped = self.is_automation_stopped();
        let sizes = SIZES.iter().enumerate().map(|(index, (name, steps, minutes))| {
            radio(
                format!("batas-{index}"),
                format!("{name} · {steps} langkah, {minutes} menit"),
                flows.control.size == index,
                cx.listener(move |shell, _, _, cx| shell.change_control(|control| control.size = index, cx)),
            )
        });
        let sizes: Vec<_> = sizes.collect();
        let has_model = !board.local.is_empty() || board.models.iter().any(|model| model.cloud.is_some());
        let id = target.id.clone();
        let review = button(
            "tinjau-kendali",
            self.busy.unwrap_or("Tinjau dan mulai"),
            Look::Primary,
            self.busy.is_none() && !is_stopped && running.is_none() && has_model,
            cx.listener(move |shell, _, window, cx| shell.preview_control(id.clone(), window, cx)),
        );
        let follow = running.map(|run| {
            let id = run.run_id.clone();
            button(
                "ikuti-kendali",
                "Lihat sesi yang berjalan",
                Look::Secondary,
                self.busy.is_none(),
                cx.listener(move |shell, _, _, cx| {
                    _ = shell.show_in_workflows(Shown::Control(id.clone()), cx);
                }),
            )
        });
        let hint = if is_stopped {
            "Otomasi sedang berhenti. Tekan Aktifkan otomasi dulu di atas."
        } else if running.is_some() {
            "Satu sesi masih berjalan. Yang berikutnya bisa dimulai sesudah itu selesai."
        } else if !has_model {
            "Belum ada model AI. Pasang di Model AI, atau hubungkan model cloud di Pengaturan."
        } else {
            "Sesudah ini Anda membaca persetujuannya. Belum ada yang dikirim atau dijalankan sebelum Anda \
             menyetujuinya."
        };
        card.when(only_reads, |card| {
            card.child(line(
                "kendali-hanya-baca",
                "Aplikasi ini baru boleh dibaca, jadi AI hanya bisa membaca dan melaporkannya. Untuk mengisi atau \
                 menekan tombol, tambahkan aksinya di bagian Izin.",
            ))
        })
        .child(flows.control.goal.clone())
        .children(self.talk_button("bicara-kendali", &flows.control.goal, cx))
        .children(self.phrase_button("frasa-kendali", &flows.control.goal, cx))
        .when(has_model, |card| card.child(self.model_choice(board, cx)))
        .child(labelled("cara-label", "Yang melakukan", group("cara", "Yang melakukan").children(ways)))
        .child(labelled("batas-label", "Batas sesinya", group("batas", "Batas sesinya").children(sizes)))
        .child(self.film_switch(board.records, cx))
        .when(!points, |card| card.child(bounds_of_control()))
        .child(div().flex().flex_wrap().gap_3().child(review).children(follow))
        .child(muted("kendali-keterangan", hint))
    }

    pub(crate) fn control_page(&self, asking: &Asking, cx: &mut Context<Self>) -> AnyElement {
        match &asking.question {
            Question::Start { preview, agent, system, prompt, has_hidden, request } => {
                let words = (system.clone(), prompt.clone(), *has_hidden);
                self.start_page(asking, preview, agent, words, request.as_deref(), cx)
            }
            Question::Step(ask) => self.step_page(asking, ask, cx),
        }
    }

    fn start_page(
        &self,
        asking: &Asking,
        preview: &ControlPreview,
        agent: &str,
        (system, prompt, has_hidden): (SharedString, SharedString, bool),
        request: Option<&GuestRequest>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mandate = preview.mandate();
        let (app, who) = (spelled(&mandate.target.name).into_owned(), chooser(mandate));
        let (points, is_guest) = (mandate.manner == Manner::Points, mandate.guest.is_some());
        let headline = if points {
            format!("Izinkan AI memandu Anda di {app}?")
        } else {
            format!("Izinkan {who} bekerja di {app}?")
        };
        let about = match &mandate.host {
            _ if is_guest => format!(
                "Satu persetujuan ini untuk dua hal: {who} menjalankan langkah biasa di {app}, dan tulisan yang terlihat \
                 di jendelanya diserahkan ke agen itu. Agen itu bisa mengirimnya ke layanan modelnya sendiri, di luar \
                 kendali COSMUS."
            ),
            Some(host) if points => format!(
                "Satu persetujuan ini untuk dua hal: AI membaca {app} dan menunjukkan langkahnya, dan tulisan yang \
                 terlihat di jendelanya dikirim ke {host} setiap kali modelnya ditanya."
            ),
            None if points => format!(
                "Satu persetujuan ini membuat AI membaca {app} dan menunjukkan langkahnya. Semuanya diproses di \
                 perangkat ini."
            ),
            Some(host) => format!(
                "Satu persetujuan ini untuk dua hal: AI menjalankan langkah biasa di {app}, dan tulisan yang terlihat di \
                 jendelanya dikirim ke {host} setiap kali modelnya ditanya."
            ),
            None => format!(
                "Satu persetujuan ini membuat AI menjalankan langkah biasa di {app}. Semuanya diproses di perangkat ini."
            ),
        };
        let sent = match &mandate.host {
            _ if is_guest => format!(
                "Diserahkan ke {who} paling banyak {CONTROL_ROUNDS} kali. Hanya tulisan dan nama tombol yang diserahkan, \
                 gambar layar tidak pernah. Di bawah ini isi pertamanya. Bila layarnya berubah sebelum sesinya dimulai, \
                 isinya ikut berubah. Semuanya bisa Anda baca di halaman sesinya."
            ),
            Some(host) => format!(
                "Dikirim ke {host} paling banyak {CONTROL_ROUNDS} kali. Hanya tulisan dan nama tombol yang dikirim, \
                 gambar layar tidak pernah. Di bawah ini isi pertama yang persis akan dikirim. Isi berikutnya mengikuti \
                 yang terlihat saat itu, jadi belum ada sekarang. Semuanya bisa Anda baca di halaman sesinya, dan \
                 biayanya ditagih ke pemilik kunci API."
            ),
            None => format!(
                "Modelnya ditanya paling banyak {CONTROL_ROUNDS} kali di perangkat ini. Di bawah ini isi pertamanya. Isi \
                 berikutnya mengikuti yang terlihat saat itu, dan bisa Anda baca di halaman sesinya."
            ),
        };
        let allowed: Vec<_> = preview.allowed.iter().map(|key| text::action_key(*key)).collect();
        let recorded = about_film(preview.recording, &app);
        let content = div()
            .child(muted(
                "tujuan-label",
                if is_guest { format!("Tujuannya, ditulis oleh {who}") } else { "Tujuannya".into() },
            ))
            .child(literal("tujuan-isi", spelled(&mandate.goal).into_owned()))
            .child(detail("aplikasi", "Aplikasi", app))
            .child(detail("identitas", "Identitas", mandate.target.app.id.clone()))
            .child(detail("penanda", "Penanda tangan", text::signer(&mandate.target.app.signer)))
            .child(detail("agen", "Agen", spelled(agent).into_owned()))
            .child(detail(
                "model",
                if is_guest { "Agen coding" } else { "Model" },
                spelled(&mandate.model).into_owned(),
            ))
            .children((!is_guest).then(|| {
                let host = mandate.host.clone().unwrap_or_else(|| "Di perangkat ini".into());
                detail("alamat", "Alamat model", host)
            }))
            .child(detail("batas", "Batas", limits(mandate.steps, mandate.minutes)))
            .child(detail("rekaman", "Rekaman layar", recorded))
            .child(detail(
                "aksi",
                if points { "Yang bisa ditunjukkan" } else { "Yang boleh dipakai" },
                allowed.join(", "),
            ))
            .child(muted("golongan", if points { GUIDES } else { KINDS }))
            .child(muted("berhenti", if points { WAYS_TO_STOP_GUIDE } else { WAYS_TO_STOP }))
            .child(line("kirim-kendali", sent).pt_2())
            .when(has_hidden, |inner| inner.child(notice("karakter", &hidden())))
            .child(
                muted(
                    "sistem-label",
                    if is_guest { "Petunjuk untuk agennya" } else { "Petunjuk untuk model" },
                )
                .pt_2(),
            )
            .child(literal("sistem", system))
            .child(muted("pesan-label", "Tujuan dan yang terlihat di jendelanya").pt_2())
            .child(literal("pesan-isi", prompt));
        let refuse = button(
            "batal-kendali",
            if is_guest { "Tolak" } else { "Batal" },
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.refuse_control(window, cx)),
        );
        let on_accept = cx.listener(|shell, event, window, cx| shell.accept_control(event, window, cx));
        let label = self.busy.unwrap_or("Setujui dan mulai");
        let left = request.map(|request| self.time_from(request.asked_at_ms));
        let is_open = left.is_none_or(|left| !left.is_zero());
        let accept = |is_read| button("mulai-kendali", label, Look::Primary, is_read && is_open, on_accept);
        let close = is_guest.then(|| {
            button(
                "tutup-permintaan",
                "Tutup",
                Look::Plain,
                self.busy.is_none(),
                cx.listener(|shell, _, window, cx| shell.close_control(window, cx)),
            )
        });
        self.review_page("persetujuan-kendali", format!("Persetujuan: {headline}"), cx)
            .child(title("judul", headline).flex_none().text_size(px(26.)).line_height(px(34.)))
            .child(muted("tentang", about).flex_none().max_w(px(760.)))
            .child(asking.review.pane("isi-kendali", "Yang akan disetujui", content))
            .children(
                left.map(|left| line("sisa-waktu", format!("Sisa waktu: {}", text::clock(left))).flex_none()),
            )
            .child(self.review_actions(&asking.review, "menyetujui", refuse, close, accept, cx))
            .into_any_element()
    }

    fn step_page(&self, asking: &Asking, ask: &StepAsk, cx: &mut Context<Self>) -> AnyElement {
        let target = &ask.mandate.target;
        let left = self.step_time(ask);
        let headline = ask.deed();
        let action = &ask.action;
        let window = window_of(action).map_or_else(
            || "Jendela mana pun, asal tepat satu yang cocok".into(),
            |window| spelled(window).into_owned(),
        );
        let effect = if matches!(action, Action::ScreenReply { .. }) {
            told(action)
        } else {
            vec![muted(
                "akibat",
                "AI yang memilih tombol ini. Akibatnya bisa sampai ke orang lain atau tidak bisa dibatalkan. Izinkan \
                 hanya bila Anda tahu apa yang terjadi sesudah tombol ini ditekan. Bila tombol atau tempatnya berubah \
                 sebelum ditekan, COSMUS tidak menekannya.",
            )]
        };
        let content = div()
            .child(detail("aplikasi", "Aplikasi", spelled(&target.name).into_owned()))
            .child(detail("identitas", "Identitas", target.app.id.clone()))
            .child(detail("penanda", "Penanda tangan", text::signer(&target.app.signer)))
            .child(detail("jendela", "Jendela", window))
            .children(action.control().map(|control| detail("kontrol", "Kontrol", described(control))))
            .children(
                action.mark().map(|mark| detail("tulisan", "Tulisan", spelled(&mark.text).into_owned())),
            )
            .children(effect)
            .child(muted("tujuan-label", "Tujuan yang sudah Anda setujui").pt_2())
            .child(literal("tujuan-isi", spelled(&ask.mandate.goal).into_owned()));
        let is_ready = self.busy.is_none();
        let refuse = button(
            "tolak-langkah",
            "Jangan izinkan",
            Look::Secondary,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.refuse_control(window, cx)),
        );
        let close = button(
            "tutup-langkah",
            "Tutup",
            Look::Plain,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.close_control(window, cx)),
        );
        let on_accept = cx.listener(|shell, event, window, cx| shell.accept_control(event, window, cx));
        let label = self.busy.unwrap_or("Izinkan langkah ini");
        let accept =
            |is_read| button("izinkan-langkah", label, Look::Primary, is_read && !left.is_zero(), on_accept);
        let time = if left.is_zero() {
            "Waktunya sudah lewat, jadi langkah ini tidak dilakukan.".into()
        } else {
            format!("Sisa waktu: {}", text::clock(left))
        };
        self.review_page("langkah-kendali", format!("Pertanyaan: {headline}"), cx)
            .child(title("judul", headline).flex_none().text_size(px(26.)).line_height(px(34.)))
            .child(
                muted(
                    "tentang",
                    format!("Langkah {} yang dipilih AI. Hanya langkah ini yang Anda izinkan.", ask.number),
                )
                .flex_none()
                .max_w(px(760.)),
            )
            .child(asking.review.pane("isi-langkah", "Yang akan diizinkan", content))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .flex_wrap()
                    .gap_x_6()
                    .gap_y_1()
                    .child(line("risiko", format!("Risiko: {}", text::risk(action.risk()).text)))
                    .child(line("sisa-waktu", time)),
            )
            .child(self.review_actions(&asking.review, "mengizinkan", refuse, Some(close), accept, cx))
            .into_any_element()
    }

    /// Sesi terbaru di daftar kiri.
    pub(crate) fn control_list(
        &self,
        board: &Board,
        shown: &Shown,
        is_ready: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        if board.controls.is_empty() {
            return None;
        }
        let rows = board.controls.iter().enumerate().map(|(index, run)| {
            let (id, state) = (run.run_id.clone(), text::control_run(run));
            let (name, at) = (name_of(run), text::when(run.approved_at_ms));
            choice_row(
                format!("kendali-{index}"),
                format!("{name}, {}, {at}", state.text),
                *shown == Shown::Control(run.run_id.clone()),
                is_ready,
                cx.listener(move |shell, _, _, cx| {
                    _ = shell.show_in_workflows(Shown::Control(id.clone()), cx);
                }),
            )
            .child(div().truncate().child(name))
            .child(chip("keadaan", &state))
            .child(muted("waktu", at).text_size(px(13.)))
        });
        let rows: Vec<_> = rows.collect();
        Some(div().flex().flex_col().gap_2().child(muted("kendali-label", "Kendali AI")).children(rows))
    }

    pub(crate) fn control_panel(&self, flows: &FlowDesk, run: &ControlRun, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let Some(mandate) = &run.mandate else {
            return panel().child(line(
                "kendali-terhapus",
                "Tugas sesi ini sudah dihapus, jadi isinya tidak ada lagi.",
            ));
        };
        let points = mandate.manner == Manner::Points;
        let app = spelled(&mandate.target.name).into_owned();
        let shown = run.steps.iter().find(|step| step.status == ControlStatus::Shown);
        let follow = shown.filter(|_| run.is_running && self.may(Ability::Automate)).map(|step| {
            let id = step.id.clone();
            button(
                "lanjut-kendali",
                "Lanjut ke langkah berikutnya",
                Look::Primary,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.follow_control(id.clone(), window, cx)),
            )
        });
        let steps = run.steps.iter().map(|step| self.control_step(flows, &app, step, cx)).collect::<Vec<_>>();
        let waiting = self.waiting_controls().find(|(waiting, _)| waiting.run_id == run.run_id);
        let review = waiting.map(|(_, step)| {
            let id = step.id.clone();
            button(
                "tinjau-langkah",
                self.busy.map_or_else(|| format!("Tinjau langkah {}", step.number), Into::into),
                Look::Primary,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.open_control_step(&id, window, cx)),
            )
        });
        let cancel = (run.is_running && self.may(Ability::ChangeWork)).then(|| {
            let id = run.run_id.clone();
            button(
                "hentikan-kendali",
                "Hentikan sesi",
                Look::Secondary,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.cancel_run(id.clone(), window, cx)),
            )
        });
        let (project_id, task_id) = (run.project_id.clone(), run.task_id.clone());
        let result = button(
            "hasil-kendali",
            finish_label(run.is_running, run.report.is_some()),
            finish_look(run.is_running, run.report.is_some()),
            is_ready,
            cx.listener(move |shell, _, window, cx| {
                shell.open_task(project_id.clone(), task_id.clone(), window, cx);
            }),
        );
        let started = run.steps.iter().filter(|step| step.status != ControlStatus::Refused).count();
        let is_guest = mandate.guest.is_some();
        let host = mandate.host.clone().unwrap_or_else(|| "Di perangkat ini".into());
        let route = if mandate.host.is_some() { Route::Cloud } else { Route::Gguf };
        let end = run.code.as_deref().map(|code| text::run_error(code, route));
        let rounds = run.rounds.iter().enumerate().map(|(index, round)| {
            let name = format!("Putaran {} · {}", index + 1, text::when(round.at_ms));
            let id = format!("putaran-{index}");
            let shown = (flows.control.opened.as_ref(), "catatan sesi ini");
            let kept = (round.id.as_str(), round.has_text);
            self.kept_text(shown, (id, name, "Lihat isinya"), kept, Self::toggle_text, cx)
        });
        let rounds: Vec<_> = rounds.collect();
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(widgets::heading(
                "kendali-nama",
                if points { format!("Panduan AI di {app}") } else { format!("Kendali AI di {app}") },
            ))
            .child(chip("kendali-keadaan", &text::control_run(run)))
            .children(end.map(|end| line("kendali-akhir", end)))
            .child(passage("kendali-tujuan", spelled(&mandate.goal)))
            .when(run.is_running, |panel| {
                panel.child(muted("kendali-berhenti", if points { WAYS_TO_STOP_GUIDE } else { WAYS_TO_STOP }))
            })
            .child(fact(
                "kendali-model",
                if is_guest { "Agen coding" } else { "Model" },
                line("kendali-model-nilai", spelled(&mandate.model).into_owned()),
            ))
            .when(!is_guest, |panel| {
                panel.child(fact("kendali-alamat", "Alamat model", line("kendali-alamat-nilai", host)))
            })
            .child(fact(
                "kendali-batas",
                "Langkah",
                line(
                    "kendali-batas-nilai",
                    format!("{started} dari {} · {}", mandate.steps, limits(mandate.steps, mandate.minutes)),
                ),
            ))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .gap_3()
                    .children(cancel)
                    .children(review)
                    .children(follow)
                    .child(result),
            )
            .children(run.report.as_deref().map(|text| report("kendali-laporan", text)))
            .children(self.film_part(flows, run, cx))
            .when(steps.is_empty(), |panel| {
                panel.child(muted("kendali-tanpa-langkah", "Belum ada langkah yang dipilih AI."))
            })
            .when(!steps.is_empty(), |panel| panel.child(step_list(steps)))
            .when(!rounds.is_empty(), |panel| {
                let label = match &mandate.host {
                    _ if is_guest => "Yang diserahkan ke agennya",
                    Some(_) => "Yang dikirim ke model",
                    None => "Yang diberikan ke model",
                };
                panel.child(line("putaran-label", label)).children(rounds)
            })
    }

    fn control_step(
        &self,
        flows: &FlowDesk,
        app: &str,
        step: &ControlStep,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let deed = step
            .action
            .as_ref()
            .map_or_else(|| "Isinya sudah dihapus".into(), |action| text::deed(app, action));
        let details = step.action.as_ref().map(typed).unwrap_or_default();
        let is_kept = step.has_text;
        let read = is_kept.then(|| {
            let id = format!("bacaan-{}", step.number);
            let shown = (flows.control.opened.as_ref(), "catatan sesi ini");
            let words = (id, String::new(), "Lihat yang dibaca");
            self.kept_text(shown, words, (&step.id, true), Self::toggle_text, cx)
        });
        row(step.number, deed, details)
            .child(chip("hasil", &text::control_status(step.status)))
            .children(step.code.as_deref().map(|code| muted("sebab", text::flow_end(code))))
            .children(read)
    }

    /// Teks yang disimpan tujuh hari, dibuka satu per satu. `from` menyebut asalnya.
    pub(crate) fn kept_text(
        &self,
        (opened, from): (Option<&Kept>, &str),
        (id, name, open): (String, String, &'static str),
        (subject, is_kept): (&str, bool),
        toggle: fn(&mut Self, String, &mut Window, &mut Context<Self>),
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let shown = opened.filter(|(shown, _)| shown == subject);
        let subject = subject.to_owned();
        let label = if shown.is_some() { "Tutup" } else { open };
        let spoken = if name.is_empty() { label.to_owned() } else { format!("{label}: {name}") };
        let place = SharedString::from(format!("simpanan-{id}"));
        let toggle = button(
            id,
            label,
            Look::Plain,
            self.busy.is_none(),
            cx.listener(move |shell, _, window, cx| toggle(shell, subject.clone(), window, cx)),
        )
        .aria_label(spoken);
        let gone = || muted("terhapus", "Isinya sudah dihapus karena masa simpannya tujuh hari.");
        div()
            .id(place)
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .when(!name.is_empty(), |row| row.child(muted("nama", name)))
                    .when(is_kept, |row| row.child(toggle)),
            )
            .when(!is_kept, |column| column.child(gone()))
            .children(
                shown.map(|(_, text)| text.as_ref().map_or_else(gone, |text| outside(from, text, false))),
            )
    }
}

/// Batas Kendali AI dalam tiga baris. Kalimat lengkapnya ada di persetujuannya.
fn bounds_of_control() -> Div {
    let row = |id, mark, tone: Tone, text| {
        div()
            .flex()
            .items_start()
            .gap_2()
            .child(div().pt(px(2.)).child(widgets::icon(mark, 16., tone.color())))
            .child(div().flex_1().min_w_0().child(line(id, text)))
    };
    div()
        .px_4()
        .py_3()
        .rounded(px(theme::RADIUS_INSET))
        .bg(theme::now().muted)
        .flex()
        .flex_col()
        .gap_2()
        .child(row(
            "kendali-sendiri",
            Icon::Done,
            Tone::Good,
            "Berjalan sendiri: membaca, menggulir, mengisi kolom, dan menekan tombol biasa.",
        ))
        .child(row(
            "kendali-ditanya",
            Icon::Alert,
            Tone::Attention,
            "Ditanyakan dulu: mengirim, menyimpan, menerbitkan, dan menjawab dialog.",
        ))
        .child(row(
            "kendali-ditolak",
            Icon::Failed,
            Tone::Danger,
            "Tidak pernah: membayar, menghapus, login, dan mengisi kolom rahasia.",
        ))
}

/// Laporan agennya, langsung di halaman pekerjaannya.
pub(crate) fn report(id: &'static str, text: &str) -> Div {
    let palette = theme::now();
    div()
        .p_4()
        .rounded(px(theme::RADIUS_INSET))
        .bg(palette.tint)
        .flex()
        .flex_col()
        .gap_2()
        .child(line("laporan-label", "Laporannya").font_weight(gpui::FontWeight::SEMIBOLD))
        .child(passage(id, shown(text)))
}

/// Tombol ke tugasnya. Selama laporannya belum disetujui, itulah langkah berikutnya.
pub(crate) const fn finish_label(is_running: bool, has_report: bool) -> &'static str {
    match (is_running, has_report) {
        (true, _) => "Lihat tugasnya",
        (false, true) => "Tinjau hasilnya di Tugas",
        (false, false) => "Lihat hasilnya",
    }
}

pub(crate) const fn finish_look(is_running: bool, has_report: bool) -> Look {
    match (is_running, has_report) {
        (true, _) => Look::Plain,
        (false, true) => Look::Primary,
        (false, false) => Look::Secondary,
    }
}

/// Baris pertama tujuannya, untuk daftar.
fn name_of(run: &ControlRun) -> String {
    let goal = run.mandate.as_ref().and_then(|mandate| mandate.goal.lines().next());
    goal.map_or_else(|| "Tugas yang sudah dihapus".into(), |goal| spelled(goal).into_owned())
}

/// Tulisan persis yang diketik AI, supaya orangnya bisa memeriksanya sesudahnya.
fn typed(action: &Action) -> Vec<Div> {
    let value = action.value().filter(|value| !value.is_empty());
    value.map(|value| vec![literal("nilai-persis", spelled(value).into_owned())]).unwrap_or_default()
}

/// Untuk daftar yang menunggu: aplikasi, langkah, dan akibatnya.
pub(crate) fn asked(run: &ControlRun, step: &ControlStep) -> (String, String, Notice) {
    let app = run.mandate.as_ref().map_or("aplikasi", |mandate| mandate.target.name.as_str());
    let deed = step.action.as_ref().map(|action| text::deed(app, action)).unwrap_or_default();
    let mark =
        step.action.as_ref().map_or_else(|| text::control_status(step.status), |a| text::risk(a.risk()));
    (format!("Kendali AI di {}", spelled(app)), deed, mark)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mandate(app: &str, host: Option<&str>) -> Mandate {
        let target = serde_json::json!({
            "id": "izin-1", "name": app, "grant_version": 1,
            "app": { "platform": "macos", "id": "com.example.gudang", "signer": "team:ABCDE12345" },
        });
        let mandate = serde_json::json!({
            "goal": "baca stok", "target": target, "model": "Model uji", "host": host, "steps": 25, "minutes": 10,
        });
        serde_json::from_value(mandate).unwrap()
    }

    /// Satu bukti berlaku untuk dua hal, jadi dialognya menyebut dua-duanya, juga saat namanya tidak bisa ditulis.
    #[test]
    fn the_system_dialog_names_both_steering_and_sending() {
        let long = "Aplikasi dengan nama yang sangat panjang ".repeat(6);
        for app in ["Gudang", &long] {
            let reason = start_reason(&mandate(app, Some("api.example.com")));
            assert!(Reason::new(&reason).is_ok(), "{reason}");
            assert!(reason.contains("mengendalikan") && reason.contains("mengirim tulisan"), "{reason}");
        }
        let exact = start_reason(&mandate("Gudang", Some("api.example.com")));
        assert!(exact.contains("Gudang") && exact.contains("api.example.com"), "{exact}");
        assert!(exact.contains("25 langkah") && exact.contains("10 menit"), "{exact}");
    }

    #[test]
    fn the_system_dialog_mentions_a_recording() {
        for host in [None, Some("api.example.com")] {
            let plain = mandate("Gudang", host);
            let recorded = Mandate { is_recorded: true, ..plain.clone() };
            assert!(!start_reason(&plain).contains("rekaman"));
            assert!(start_reason(&recorded).contains("dengan rekaman layar"), "{}", start_reason(&recorded));
        }
    }

    #[test]
    fn a_local_session_never_claims_to_send_anything() {
        let reason = start_reason(&mandate("Gudang", None));
        assert!(reason.contains("Gudang") && !reason.contains("mengirim"), "{reason}");
    }
}
