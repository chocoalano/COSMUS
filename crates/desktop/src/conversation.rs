//! Percakapan suara: tombol **Bicara** di kepala jendela, bilah yang menampilkan jalannya, dan panel yang sama di atas
//! aplikasi lain. Yang menilai ucapannya ada di `cosmus_app_core`. Persetujuan hanya bisa dibuka dari sini, tidak pernah
//! diberikan. Aturannya di `docs/06-security.md` bagian "Suara".

use std::{cell::Cell, time::Duration};

use cosmus_app_core::{AppError, Asked, Halt, Hearing, Part, Spoken, Talk, Theme, spelled};
use cosmus_platform_bridge::PANEL;
use gpui::{
    AnyWindowHandle, App, AppContext as _, ClickEvent, Context, Div, Entity, Render, Role, Size, Task,
    WeakEntity, Window, WindowHandle, div, prelude::*, px, size,
};
use tokio::sync::{mpsc, watch};

use crate::{
    float::{Corner, at_home, close, popup},
    jobs::AppPart,
    shell::{AbortOnDrop, Page, Shell},
    text::{self, Notice, Tone},
    theme,
    widgets::{Control, Icon, Look, MARGIN, button, chip, folding_button, line},
};

const PANEL_SIZE: Size<gpui::Pixels> = size(px(440.), px(200.));
/// Kabar terakhirnya hilang sendiri sesudah ini.
const FADES: Duration = Duration::from_secs(20);
const AGAIN: &str = "Ulangi";
const HINT: &str = "Silakan bicara. Misalnya: tulis promosi kopi untuk akhir pekan.";

/// Yang sedang terjadi di percakapannya.
enum Stage {
    /// Mikrofon atau paket bahasanya belum siap.
    NotReady,
    Listens(String),
    Confirms(String),
    Works(String),
    Says(String),
    Asks(Asked),
    Rests,
    /// Sudah berakhir, dan ini kabar terakhirnya.
    Over(Notice),
}

pub(crate) struct Dialogue {
    stage: Stage,
    next: watch::Sender<u32>,
    task: Option<Spoken>,
    /// Kalimat terakhir COSMUS.
    said: String,
    panel: Option<Hovering>,
    /// Bilahnya ikut tergambar. Mikrofon tanpa tombol berhenti yang terlihat dimatikan.
    is_drawn: Cell<bool>,
    /// Melepasnya mematikan mikrofon dan pembacanya. Kosong bila percakapannya belum dimulai atau sudah berakhir.
    job: Option<AbortOnDrop>,
    _following: Option<Task<()>>,
}

/// Panel di atas aplikasi lain. Pegangannya kosong sampai jendelanya ada.
struct Hovering {
    view: Entity<TalkPanel>,
    handle: Option<WindowHandle<TalkPanel>>,
}

/// Yang tampil, sama di bilah dan di panel.
#[derive(Clone, PartialEq, Eq)]
struct Card {
    state: Notice,
    words: String,
    deeds: Vec<Deed>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Deed {
    /// Mengakhiri kalimat, mengulang, atau membuka mikrofonnya lagi, sesuai jalannya percakapan.
    Speak(&'static str),
    Prepare(&'static str),
    Review,
    OpenTask,
    Close(&'static str),
}

impl Deed {
    const fn id(self) -> &'static str {
        match self {
            Self::Speak(_) => "percakapan-bicara",
            Self::Prepare(_) => "percakapan-siapkan",
            Self::Review => "percakapan-tinjau",
            Self::OpenTask => "percakapan-tugas",
            Self::Close(_) => "percakapan-tutup",
        }
    }

    const fn label(self) -> &'static str {
        match self {
            Self::Speak(label) | Self::Prepare(label) | Self::Close(label) => label,
            Self::Review => "Tinjau tujuannya",
            Self::OpenTask => "Buka tugasnya",
        }
    }

    /// Hanya bisa dilanjutkan di jendela COSMUS.
    const fn needs_window(self) -> bool {
        matches!(self, Self::Prepare(_) | Self::Review | Self::OpenTask)
    }

    fn button(self, is_first: bool, press: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Control {
        let look = match self {
            Self::Close(_) => Look::Plain,
            // Yang diharapkan di sini hanya menunggu, jadi tombolnya tidak menonjol.
            Self::Speak(AGAIN) => Look::Secondary,
            _ if is_first => Look::Primary,
            _ => Look::Secondary,
        };
        button(self.id(), self.label(), look, true, press).flex_none()
    }
}

impl Dialogue {
    fn new(stage: Stage) -> Self {
        Self {
            stage,
            next: watch::Sender::new(0),
            task: None,
            said: String::new(),
            panel: None,
            is_drawn: Cell::new(true),
            job: None,
            _following: None,
        }
    }

    fn hears(&mut self, talk: Talk) {
        self.stage = match talk {
            Talk::Listens => Stage::Listens(String::new()),
            Talk::Hears(text) => Stage::Listens(text),
            Talk::Confirms(text) => {
                self.said.clear();
                Stage::Confirms(text)
            }
            Talk::Works { task, agent } => {
                self.task = task;
                Stage::Works(agent)
            }
            Talk::Says(text) => {
                self.said.clone_from(&text);
                Stage::Says(text)
            }
            Talk::Asks(asked) => {
                self.task = match &asked {
                    Asked::Model(task) | Asked::Reading(task) => Some(task.clone()),
                    Asked::Control { .. } => None,
                };
                Stage::Asks(asked)
            }
            Talk::Rests => Stage::Rests,
        };
    }

    /// Kabar terakhir, atau `None` bila bilahnya cukup ditutup.
    fn farewell(&self, ended: &Result<Halt, AppError>) -> Option<Notice> {
        let told = |tone, words: &str| Some(Notice::new(tone, words.to_owned()));
        match ended {
            Err(error) => Some(text::app_error(error)),
            Ok(Halt::Stopped | Halt::Locked) => None,
            Ok(Halt::Broken) => told(Tone::Attention, "Mikrofonnya terputus. Tekan Bicara untuk mengulang."),
            Ok(Halt::Silent | Halt::TooLong) if self.said.is_empty() => {
                told(Tone::Info, "Tidak ada yang terdengar. Tekan Bicara, lalu ucapkan tugasnya.")
            }
            Ok(Halt::Silent | Halt::TooLong) => told(Tone::Good, &self.said),
        }
    }

    fn card(&self, hearing: Option<Hearing>, is_preparing: bool) -> Card {
        let has_task = self.task.is_some();
        let task = || has_task.then_some(Deed::OpenTask);
        let new = |tone, state: &str, words: String, deeds: Vec<Option<Deed>>| Card {
            state: Notice::new(tone, state.to_owned()),
            words,
            deeds: deeds.into_iter().flatten().collect(),
        };
        let speak = |label| Some(Deed::Speak(label));
        let close = Some(Deed::Close("Tutup"));
        match &self.stage {
            Stage::NotReady if is_preparing => new(
                Tone::Info,
                "Menyiapkan suara",
                "Bila macOS meminta izin Mikrofon, tekan Izinkan. Mengambil paket bahasanya bisa beberapa menit."
                    .into(),
                vec![close],
            ),
            Stage::NotReady => {
                let prepare = match hearing {
                    Some(Hearing::Unprepared) => Some(Deed::Prepare("Siapkan suara")),
                    Some(Hearing::Denied) => Some(Deed::Prepare("Periksa lagi")),
                    _ => None,
                };
                let words = text::hearing(hearing.unwrap_or(Hearing::Unsupported)).text.to_string();
                new(Tone::Attention, "Suara belum siap", words, vec![prepare, close])
            }
            Stage::Listens(heard) => {
                // Jawaban terakhirnya tetap terbaca sampai orangnya bicara lagi.
                let words = [heard.as_str(), &self.said, HINT].into_iter().find(|words| !words.is_empty());
                let deeds = vec![speak("Selesai bicara"), task(), close];
                new(Tone::Good, "Mendengarkan", words.unwrap_or_default().into(), deeds)
            }
            Stage::Confirms(order) => new(
                Tone::Info,
                "Sebentar lagi dikerjakan",
                order.clone(),
                vec![speak(AGAIN), Some(Deed::Close("Batal"))],
            ),
            Stage::Works(agent) => {
                let state = if agent.is_empty() {
                    "Sedang dikerjakan".into()
                } else {
                    format!("Dikerjakan {}", spelled(agent))
                };
                let words = "Jawabannya dibacakan begitu siap. Anda bisa memakai aplikasi lain, atau tekan Bicara dan \
                             katakan berhenti.";
                new(Tone::Info, &state, words.into(), vec![speak("Bicara"), task(), close])
            }
            Stage::Says(said) => {
                new(Tone::Info, "Menjawab", said.clone(), vec![speak("Bicara"), task(), close])
            }
            Stage::Asks(Asked::Model(_)) => new(
                Tone::Attention,
                "Perlu Anda",
                "Tugasnya sudah dicatat. Buka tugasnya dan pilih modelnya, lalu jawabannya dibacakan.".into(),
                vec![task(), close],
            ),
            Stage::Asks(Asked::Reading(_)) => new(
                Tone::Attention,
                "Perlu Anda",
                "Aplikasinya harus dibaca dulu. Buka tugasnya dan setujui pembacaannya, lalu jawabannya dibacakan."
                    .into(),
                vec![task(), close],
            ),
            Stage::Asks(Asked::Control { goal, .. }) => {
                let words = format!("Kendali AI menunggu persetujuan Anda. Tujuannya: {}", spelled(goal));
                new(Tone::Attention, "Perlu Anda", words, vec![Some(Deed::Review), close])
            }
            Stage::Rests => {
                new(Tone::Good, "Selesai", self.said.clone(), vec![speak("Bicara lagi"), task(), close])
            }
            Stage::Over(last) => {
                let state = if last.tone == Tone::Good { "Selesai" } else { "Percakapan berakhir" };
                new(last.tone, state, last.text.to_string(), vec![speak("Bicara"), task(), close])
            }
        }
    }
}

impl Shell {
    /// Hanya di dalam ruang kerja, dan hanya bila perangkatnya bisa mendengar.
    pub(crate) fn offers_conversation(&self) -> bool {
        self.offers(Part::Voice)
            && self.guide.is_none()
            && self.opened().is_some()
            && self.voice.hearing().is_some_and(|hearing| hearing != Hearing::Unsupported)
    }

    /// Tombol di kepala jendela, bila ditawarkan. `is_crowded` menyisakan ikonnya.
    pub(crate) fn conversation_button(&self, is_crowded: bool, cx: &mut Context<Self>) -> Option<Control> {
        if !self.offers_conversation() {
            return None;
        }
        let is_live = self.dialogue.as_ref().is_some_and(|dialogue| dialogue.job.is_some());
        let look = if is_live { Look::Chosen } else { Look::Secondary };
        let start = cx.listener(|shell, _, window, cx| shell.converse(window, cx));
        let label = if self.hears_from_afar {
            "Bicara dengan COSMUS. Pintasannya Control Option Command B"
        } else {
            "Bicara dengan COSMUS"
        };
        Some(folding_button("percakapan", Icon::Mic, "Bicara", is_crowded, look, start).aria_label(label))
    }

    /// Dari menu COSMUS di bilah menu atau pintasannya. Jendelanya hanya tampil bila ada yang harus diurus di sana.
    pub fn converse_from_afar(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_open = self.opened().is_some()
            && self.snapshot().is_some_and(|snapshot| snapshot.status.lock.is_none())
            && !self.screen().is_outside();
        if !is_open || self.guide.is_some() || self.voice.hearing() != Some(Hearing::Ready) {
            cx.activate(true);
            window.activate_window();
        }
        if !is_open {
            return;
        }
        if self.guide.is_some() {
            self.notice =
                Some(Notice::new(Tone::Attention, "Selesaikan persiapannya dulu, lalu tekan Bicara."));
            return cx.notify();
        }
        self.converse(window, cx);
    }

    /// Memulai percakapan, atau mengambil giliran bicara di percakapan yang sedang berjalan.
    pub(crate) fn converse(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.offers(Part::Voice) {
            return;
        }
        if let Some(dialogue) = self.dialogue.as_ref().filter(|dialogue| dialogue.job.is_some()) {
            return dialogue.next.send_modify(|times| *times = times.wrapping_add(1));
        }
        self.end_other_voices(cx);
        let mut dialogue = Dialogue::new(Stage::NotReady);
        // Panelnya dipakai lagi, supaya tidak berkedip.
        dialogue.panel = self.dialogue.take().and_then(|last| last.panel);
        if self.voice.hearing() == Some(Hearing::Ready) {
            self.start_dialogue(&mut dialogue, window, cx);
        }
        self.dialogue = Some(dialogue);
        self.sync_talk_panel(window, cx);
        cx.notify();
    }

    /// Mikrofon dan bacaan di luar percakapannya dimatikan.
    fn end_other_voices(&mut self, cx: &mut Context<Self>) {
        self.drop_talk(cx);
        self.stop_reading();
    }

    fn start_dialogue(&self, dialogue: &mut Dialogue, window: &Window, cx: &mut Context<Self>) {
        let (tell, mut told) = mpsc::unbounded_channel();
        let (app, next) = (self.feed.app.clone(), dialogue.next.subscribe());
        let job = self.runtime.spawn(async move { app.converse(next, |talk| _ = tell.send(talk)).await });
        dialogue.stage = Stage::Listens(String::new());
        dialogue.job = Some(AbortOnDrop(job.abort_handle()));
        dialogue._following = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(talk) = told.recv().await {
                let show = |shell: &mut Self, window: &mut Window, cx: &mut Context<Self>| {
                    if let Some(dialogue) = &mut shell.dialogue {
                        dialogue.hears(talk);
                    }
                    shell.sync_talk_panel(window, cx);
                    cx.notify();
                };
                if this.update_in(cx, show).is_err() {
                    return;
                }
            }
            let Ok(ended) = job.await else { return };
            let _ = this.update_in(cx, |shell, window, cx| shell.end_dialogue(&ended, window, cx));
            cx.background_executor().timer(FADES).await;
            let _ = this.update_in(cx, |shell, window, cx| shell.close_dialogue(window, cx));
        }));
    }

    fn end_dialogue(&mut self, ended: &Result<Halt, AppError>, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialogue) = &mut self.dialogue else { return };
        dialogue.job = None;
        match dialogue.farewell(ended) {
            Some(last) => dialogue.stage = Stage::Over(last),
            None => return self.close_dialogue(window, cx),
        }
        if ended.is_err() {
            self.ask_voice(cx);
        }
        self.sync_talk_panel(window, cx);
        cx.notify();
    }

    /// Mikrofon dan pembacanya mati sekarang juga. Tugas yang sudah diberikan tetap dikerjakan.
    pub(crate) fn close_dialogue(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.drop_dialogue(cx);
    }

    pub(crate) fn drop_dialogue(&mut self, cx: &mut Context<Self>) {
        if let Some(dialogue) = self.dialogue.take() {
            close(dialogue.panel.and_then(|panel| panel.handle), cx);
            cx.notify();
        }
    }

    pub(crate) fn is_conversing(&self) -> bool {
        self.dialogue.as_ref().is_some_and(|dialogue| dialogue.job.is_some())
    }

    /// Suaranya selesai disiapkan, atau keadaannya berubah selama bilahnya terbuka.
    pub(crate) fn voice_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_ready = self.voice.hearing() == Some(Hearing::Ready);
        if let Some(dialogue) = self.dialogue.as_mut().filter(|dialogue| dialogue.job.is_none())
            && is_ready
            && matches!(dialogue.stage, Stage::NotReady)
        {
            let ready = "Suara sudah siap. Tekan Bicara, lalu ucapkan tugasnya.";
            dialogue.stage = Stage::Over(Notice::new(Tone::Good, ready));
        }
        self.sync_talk_panel(window, cx);
        cx.notify();
    }

    fn press(&mut self, deed: Deed, window: &mut Window, cx: &mut Context<Self>) {
        match deed {
            Deed::Speak(_) => self.converse(window, cx),
            Deed::Prepare(_) => self.prepare_voice(window, cx),
            Deed::Close(_) => self.close_dialogue(window, cx),
            Deed::OpenTask => {
                if let Some(task) = self.dialogue.as_ref().and_then(|dialogue| dialogue.task.clone()) {
                    self.open_task(task.project_id, task.task_id, window, cx);
                }
            }
            Deed::Review => {
                let asked = self.dialogue.as_ref().and_then(|dialogue| match &dialogue.stage {
                    Stage::Asks(Asked::Control { target_id, goal }) => {
                        Some((target_id.clone(), goal.clone()))
                    }
                    _ => None,
                });
                if let Some((target_id, goal)) = asked {
                    self.turn_to(Page::Workflows, window, cx);
                    self.show_app_part(target_id.clone(), AppPart::Steer, cx);
                    self.steer_to(target_id, &goal, window, cx);
                }
            }
        }
    }

    fn talk_card(&self) -> Option<Card> {
        Some(self.dialogue.as_ref()?.card(self.voice.hearing(), self.voice.is_preparing()))
    }

    /// Di atas halaman mana pun selama percakapannya terbuka.
    pub(crate) fn conversation_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let card = self.talk_card()?;
        self.dialogue.as_ref()?.is_drawn.set(true);
        let buttons = card.deeds.iter().enumerate().map(|(index, deed)| {
            let deed = *deed;
            deed.button(index == 0, cx.listener(move |shell, _, window, cx| shell.press(deed, window, cx)))
        });
        let buttons = div().flex().flex_wrap().items_center().gap_2().children(buttons);
        let palette = theme::now();
        Some(
            div().flex_none().px(px(MARGIN)).pt(px(MARGIN)).child(
                div()
                    .id("percakapan-bilah")
                    .role(Role::Group)
                    .aria_label("Percakapan dengan COSMUS")
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap_3()
                    .p_4()
                    .rounded(px(theme::RADIUS_BAR))
                    .bg(palette.raised)
                    .border_1()
                    .border_color(palette.border)
                    .child(chip("percakapan-keadaan", &card.state))
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(240.))
                            .max_h(px(120.))
                            .overflow_hidden()
                            .child(line("percakapan-kata", card.words).line_clamp(4)),
                    )
                    .child(buttons),
            ),
        )
    }

    pub(crate) fn before_drawing_conversation(&self) {
        if let Some(dialogue) = &self.dialogue {
            dialogue.is_drawn.set(false);
        }
    }

    /// Halaman tanpa bilahnya, misalnya sesudah terkunci, mengakhiri percakapannya.
    pub(crate) fn after_drawing_conversation(&mut self, cx: &mut Context<Self>) {
        if self.dialogue.as_ref().is_some_and(|dialogue| !dialogue.is_drawn.get()) {
            self.drop_dialogue(cx);
        }
    }

    /// Panelnya terbuka selama percakapannya berjalan dan jendela COSMUS tidak di depan.
    pub(crate) fn sync_talk_panel(&mut self, window: &Window, cx: &mut Context<Self>) {
        let card = self.talk_card().filter(|_| !window.is_window_active());
        let theme = self.theme();
        let Some(dialogue) = &mut self.dialogue else { return };
        match (&dialogue.panel, card) {
            (None, None) => {}
            (Some(panel), Some(card)) => panel.view.update(cx, |panel, cx| {
                if panel.card != card || panel.theme != theme {
                    (panel.card, panel.theme) = (card, theme);
                    cx.notify();
                }
            }),
            (Some(_), None) => close(dialogue.panel.take().and_then(|panel| panel.handle), cx),
            (None, Some(card)) => self.open_talk_panel(card, theme, window, cx),
        }
    }

    fn open_talk_panel(&mut self, card: Card, theme: Theme, window: &Window, cx: &mut Context<Self>) {
        let (shell, home) = (cx.weak_entity(), window.window_handle());
        let view = cx.new(|_| TalkPanel { card, theme, shell, home });
        let (id, root) = (view.entity_id(), view.clone());
        let options = popup(PANEL_SIZE, Corner::Middle, cx);
        let opening = cx.open_window(options, move |window, _| {
            window.set_window_title(PANEL);
            root
        });
        if let Some(dialogue) = &mut self.dialogue {
            dialogue.panel = Some(Hovering { view, handle: None });
        }
        cx.spawn(async move |this, cx| {
            let opened = opening.await;
            let _ = this.update(cx, |shell, cx| {
                let panel = shell.dialogue.as_mut().and_then(|dialogue| dialogue.panel.as_mut());
                let panel = panel.filter(|panel| panel.view.entity_id() == id);
                match (opened, panel) {
                    (Ok(handle), Some(panel)) => {
                        cosmus_platform_bridge::keep_panel();
                        panel.handle = Some(handle);
                    }
                    (Ok(handle), None) => close(Some(handle), cx),
                    // Mikrofon tidak pernah menyala tanpa tombol berhenti yang terlihat.
                    (Err(_), Some(_)) => shell.drop_dialogue(cx),
                    (Err(_), None) => {}
                }
            });
        })
        .detach();
    }
}

struct TalkPanel {
    card: Card,
    theme: Theme,
    shell: WeakEntity<Shell>,
    /// Jendela COSMUS yang sebenarnya.
    home: AnyWindowHandle,
}

impl Render for TalkPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        theme::apply(theme::palette(self.theme, window.appearance(), false));
        let palette = theme::now();
        let buttons = self.card.deeds.iter().enumerate().map(|(index, deed)| {
            let deed = *deed;
            let press = cx.listener(move |panel: &mut Self, _, _, cx| {
                at_home(&panel.shell, panel.home, deed.needs_window(), cx, move |shell, window, cx| {
                    shell.press(deed, window, cx);
                });
            });
            deed.button(index == 0, press)
        });
        let buttons = div().flex().items_center().gap_2().children(buttons);
        div()
            .id("panel-percakapan")
            .role(Role::Group)
            .aria_label("Percakapan dengan COSMUS")
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(palette.raised)
            .border_1()
            .border_color(palette.border)
            .text_color(palette.foreground)
            .text_size(px(14.))
            .child(chip("panel-percakapan-keadaan", &self.card.state))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(line("panel-percakapan-kata", self.card.words.clone()).line_clamp(3)),
            )
            .child(buttons)
    }
}
