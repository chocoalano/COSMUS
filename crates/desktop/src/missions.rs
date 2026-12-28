//! Pekerjaan dengan connector di halaman Otomasi: menulis tujuannya, menyetujuinya satu kali, menjawab panggilan yang
//! ditanyakan, dan mengikuti jalannya. Yang menilai dan mengirim panggilannya ada di `cosmus_app_core`, bukan di sini.
//! Aturannya di `docs/06-security.md` bagian "Connectors".

use std::{borrow::Cow, sync::Arc, time::Duration};

use cosmus_app_core::{
    AppError, Board, Brain, Confirmation, Connector, Door, Mission, MissionCall, MissionPreview,
    MissionRequest, MissionRun,
    automation::{APPROVAL_MS, GOAL_CHARS},
    call_act,
    connector::{
        CallStatus, DOORS_PER_MISSION, MISSION_ROUNDS, REPLY_CHARS, ToolUse, USUAL_CALL_MINUTES, USUAL_CALLS,
    },
    rules::{Ability, Route},
    spelled,
};
use cosmus_presence::{Act, Reason};
use gpui::{AnyElement, ClickEvent, Context, Div, Entity, SharedString, Task, Window, div, prelude::*, px};

use crate::{
    control::{Kept, finish_label, finish_look, report},
    feed::Feed,
    flows::{FlowDesk, Shown, row, step_list},
    review::{Review, detail, literal},
    safekeeping::{Said, confirm, said},
    sending::hidden,
    services::place_of,
    shell::{Goal, Page, Screen, Shell},
    tasks::{check_box, labelled, radio},
    text::{self, Notice, Tone},
    text_field::{Kind, TextField},
    widgets::{
        self, Look, button, chip, choice_row, fact, group, line, muted, notice, panel, passage, title,
    },
};

/// Batas panggilan dan menit yang bisa dipilih, dari yang paling sempit.
const SIZES: [(&str, u8, u8); 3] =
    [("Singkat", 10, 5), ("Biasa", USUAL_CALLS, USUAL_CALL_MINUTES), ("Panjang", 60, 30)];
const USUAL: usize = 1;

const KINDS: &str = "Alat yang Anda pilih jalan sendiri dipanggil tanpa ditanya. Alat lain ditanyakan satu per satu, \
                     dengan seluruh isiannya. Alat yang mati, dan yang membayar, menghapus, atau mengubah akses, tidak \
                     pernah dipanggil.";
const APART: &str = "Sesudah isi dari satu connector dibaca, setiap panggilan ke connector lain ditanyakan, juga untuk alat \
                     yang jalan sendiri.";
const WAYS_TO_STOP: &str = "Pekerjaannya berhenti bila Anda menekan Hentikan pekerjaan atau Hentikan otomasi, mengunci \
                            komputernya, atau batasnya tercapai. Yang sudah dikirim ke connector tidak bisa ditarik lagi.";

/// Bagian connector dari halaman Otomasi.
pub(crate) struct MissionDesk {
    goal: Entity<TextField>,
    /// Connector yang dipilih, menurut urutan dipilihnya.
    doors: Vec<String>,
    /// Kosong berarti agen pertama yang bekerja.
    agent: Option<String>,
    /// Nomor di [`SIZES`].
    size: usize,
    pub asking: Option<Asking>,
    opened: Option<Kept>,
}

impl MissionDesk {
    pub fn new(cx: &mut Context<Shell>) -> Self {
        let label = "Tujuan untuk AI";
        let example = "Misalnya: cari catatan rapat minggu ini, lalu ringkas keputusannya";
        let field = |cx: &mut Context<TextField>| {
            TextField::new("tujuan-connector", Kind::Lines, label, example, GOAL_CHARS, cx)
                .rows(3)
                .takes_speech()
        };
        Self { goal: cx.new(field), doors: Vec::new(), agent: None, size: USUAL, asking: None, opened: None }
    }

    /// Persetujuan dan teks yang dibuka tidak ikut saat layarnya ditinggalkan. Tujuan yang sedang ditulis tetap ada.
    pub fn leave(&mut self) {
        (self.asking, self.opened) = (None, None);
    }

    /// Yang dipilih dan masih bisa dipakai. Bila hanya ada satu connector, yang itu.
    fn chosen<'a>(&self, board: &'a Board) -> Vec<&'a Connector> {
        let ready: Vec<_> = board.connectors.iter().filter(|connector| connector.is_ready()).collect();
        if let [only] = ready[..] {
            return vec![only];
        }
        let known = |id: &String| ready.iter().find(|connector| connector.id == *id).copied();
        self.doors.iter().filter_map(known).collect()
    }
}

/// Satu panggilan pilihan AI yang menunggu jawaban, seperti yang tampil di persetujuannya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CallAsk {
    run_id: String,
    call_id: String,
    number: usize,
    door: Door,
    tool: String,
    /// Tiap isian dengan namanya, seluruhnya.
    inputs: Vec<(String, String)>,
    is_repeat: bool,
    /// Connector lain yang isinya sudah dibaca di pekerjaan ini.
    heard: Vec<String>,
    mission: Mission,
    asked_at_ms: i64,
}

impl CallAsk {
    pub fn act(&self) -> Act {
        call_act(&self.call_id)
    }

    fn of(run: &MissionRun, call: &MissionCall) -> Option<Self> {
        let mission = run.mission.clone()?;
        let was_heard = |door: &&Door| {
            let is_heard =
                |call: &MissionCall| call.connector_id == door.id && call.status == CallStatus::Done;
            door.id != call.connector_id && run.calls.iter().any(is_heard)
        };
        Some(Self {
            run_id: run.run_id.clone(),
            call_id: call.id.clone(),
            number: call.number,
            door: mission.door(&call.connector_id)?.clone(),
            tool: call.tool.clone(),
            inputs: inputs(call),
            is_repeat: call.is_repeat,
            heard: mission.doors.iter().filter(was_heard).map(|door| door.name.clone()).collect(),
            asked_at_ms: call.created_at_ms,
            mission,
        })
    }

    fn headline(&self) -> String {
        format!("Izinkan {} di {}?", spelled(&self.tool), spelled(&self.door.name))
    }
}

/// Isian panggilannya. Teks ditulis apa adanya, dan yang lain sebagai JSON.
fn inputs(call: &MissionCall) -> Vec<(String, String)> {
    let Some(fields) = call.arguments.as_object() else { return Vec::new() };
    let fields = fields.iter().map(|(name, value)| {
        let shown = value.as_str().map_or_else(|| Cow::Owned(format!("{value:#}")), Cow::Borrowed);
        (spelled(name).into_owned(), spelled(&shown).into_owned())
    });
    fields.collect()
}

enum Question {
    Start {
        preview: Arc<MissionPreview>,
        agent: String,
        system: SharedString,
        prompt: SharedString,
        has_hidden: bool,
    },
    Call(Arc<CallAsk>),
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

fn limits(calls: u8, minutes: u8) -> String {
    format!("paling banyak {calls} panggilan dan {minutes} menit")
}

fn names<'a>(doors: impl IntoIterator<Item = &'a str>) -> String {
    doors.into_iter().map(spelled).collect::<Vec<_>>().join(", ")
}

// Tindakan

impl Shell {
    /// Panggilan pilihan AI yang menunggu jawaban pengguna ini.
    pub(crate) fn waiting_calls(&self) -> impl Iterator<Item = (&MissionRun, &MissionCall)> {
        let may_answer = self.may(Ability::Approve);
        let runs = self.board().map(|board| board.missions.as_slice()).unwrap_or_default();
        let runs = runs.iter().filter(move |run| may_answer && run.is_running);
        runs.flat_map(|run| run.calls.iter().map(move |call| (run, call)))
            .filter(|(_, call)| call.status == CallStatus::Waiting)
    }

    fn change_mission(&mut self, change: impl FnOnce(&mut MissionDesk), cx: &mut Context<Self>) {
        self.change_flows(|flows| change(&mut flows.mission), cx);
    }

    fn asked_mission(&self) -> Option<&Asking> {
        self.desk.as_ref()?.flows.mission.asking.as_ref()
    }

    /// Orangnya sendiri yang menghentikan. Aplikasi yang baru dibuka tidak menahan connector.
    fn is_called_off(&self) -> bool {
        self.snapshot().is_none_or(|snapshot| snapshot.automation.is_called_off)
    }

    /// Menyusun persetujuannya. Belum ada yang dikirim ke connector atau modelnya.
    fn preview_mission(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(desk), Some(board)) = (self.desk.as_ref(), self.board()) else { return };
        let mission = &desk.flows.mission;
        let (goal, (_, calls, minutes)) = (mission.goal.read(cx).text().to_owned(), SIZES[mission.size]);
        let connector_ids: Vec<_> = mission.chosen(board).iter().map(|one| one.id.clone()).collect();
        let missing = if goal.trim().is_empty() {
            Some("Tulis tujuannya dulu.")
        } else if connector_ids.is_empty() {
            Some("Pilih connectornya dulu.")
        } else {
            None
        };
        let agent = self.mission_agent(mission);
        let missing =
            missing.or(agent.is_none().then_some("Belum ada agen yang bekerja di ruang kerja ini."));
        if let Some(text) = missing {
            self.notice = Some(Notice::new(Tone::Attention, text));
            cx.notify();
            return;
        }
        let brain = match (self.chosen_cloud(), self.chosen_local()) {
            (Some(model), _) => Brain::Away { profile_id: model.id.clone(), profile_version: model.version },
            (None, local) => Brain::Here(local.map(|model| model.model_ref.clone())),
        };
        let (Some((agent_id, agent)), Some(project_id)) = (agent, self.current_project()) else { return };
        let work = move |app: &cosmus_app_core::AppService| {
            app.preview_mission(&MissionRequest {
                project_id: &project_id,
                agent_id: &agent_id,
                connector_ids: &connector_ids,
                goal: &goal,
                brain: &brain,
                calls,
                minutes,
            })
        };
        let then =
            |shell: &mut Self, preview: MissionPreview, window: &mut Window, cx: &mut Context<Self>| {
                // Selama disiapkan, pengguna bisa sudah pindah halaman.
                if shell.screen() != Screen::Workflows {
                    return;
                }
                let (system, prompt) = (spelled(&preview.system), spelled(&preview.prompt));
                let has_hidden = system != preview.system || prompt != preview.prompt;
                let chars = preview.system.chars().count() + preview.prompt.chars().count();
                let question = Question::Start {
                    system: system.into_owned().into(),
                    prompt: prompt.into_owned().into(),
                    preview: Arc::new(preview),
                    agent,
                    has_hidden,
                };
                let size = Some(format!("{} karakter", text::count(chars)));
                let asking = Asking::new(question, false, size, window, cx);
                shell.change_mission(|mission| mission.asking = Some(asking), cx);
            };
        self.act("Menyiapkan…", work, then, window, cx);
    }

    /// ID dan nama agen yang mengerjakannya.
    fn mission_agent(&self, mission: &MissionDesk) -> Option<(String, String)> {
        let mut agents = self.opened()?.office.agents.iter().filter(|agent| agent.is_active);
        let wanted = agents.clone().find(|agent| mission.agent.as_ref() == Some(&agent.id));
        wanted.or_else(|| agents.next()).map(|agent| (agent.id.clone(), agent.name.clone()))
    }

    /// Membuka satu panggilan yang ditanyakan. Hanya karena tombolnya ditekan, tidak pernah dengan sendirinya.
    pub(crate) fn open_call(&mut self, call_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        let is_listed = self.screen() == Screen::Queue;
        let found = self.waiting_calls().find(|(_, call)| call.id == call_id);
        let Some(ask) = found.and_then(|(run, call)| CallAsk::of(run, call)) else { return };
        self.turn_to(Page::Workflows, window, cx);
        if self.screen() != Screen::Workflows {
            return;
        }
        if self.builder().is_none() {
            self.show_in_workflows(Shown::Mission(ask.run_id.clone()), cx);
        }
        let asking = Asking::new(Question::Call(Arc::new(ask)), is_listed, None, window, cx);
        self.change_mission(|mission| mission.asking = Some(asking), cx);
    }

    /// Menutup tanpa menjawab. Panggilannya tetap menunggu sampai waktunya lewat.
    pub(crate) fn close_mission(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let asking = self.desk.as_mut().and_then(|desk| desk.flows.mission.asking.take());
        let Some(asking) = asking else { return };
        if asking.is_listed && self.screen() == Screen::Workflows {
            self.turn_to(Page::Queue, window, cx);
        }
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// Pertanyaan yang tidak berlaku lagi ditutup, misalnya karena pekerjaannya berhenti selagi dibaca.
    pub(crate) fn drop_stale_mission(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let is_stale = match self.asked_mission().map(|asking| &asking.question) {
            None => return,
            Some(Question::Start { .. }) => self.is_called_off(),
            Some(Question::Call(ask)) => !self.waiting_calls().any(|(_, call)| call.id == ask.call_id),
        };
        if is_stale {
            self.close_mission(window, cx);
        }
    }

    fn call_time(&self, ask: &CallAsk) -> Duration {
        let left = ask.asked_at_ms + APPROVAL_MS - self.feed.app.now_ms();
        Duration::from_millis(u64::try_from(left).unwrap_or(0))
    }

    fn accept_mission(&mut self, event: &ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        let now = cx.background_executor().now();
        let Some(asking) = self.asked_mission().filter(|asking| asking.review.accepts(event, now)) else {
            return;
        };
        match &asking.question {
            Question::Start { preview, .. } => {
                let preview = preview.clone();
                self.start_mission(preview, window, cx);
            }
            Question::Call(ask) if !self.call_time(ask).is_zero() => {
                let ask = ask.clone();
                self.allow_call(ask, window, cx);
            }
            Question::Call(_) => {}
        }
    }

    fn start_mission(&mut self, preview: Arc<MissionPreview>, window: &mut Window, cx: &mut Context<Self>) {
        let run_id = preview.run_id().to_owned();
        if self.needs_pin() {
            self.show_in_workflows(Shown::Mission(run_id), cx);
            self.open_browser(Goal::Mission(preview), window, cx);
            return;
        }
        let work = move |feed: &Feed| {
            let proof = confirm(feed, preview.act(), &start_reason(preview.mission()))?;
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
            shell.close_mission(window, cx);
            if started.is_ok() {
                if let Some(desk) = &shell.desk {
                    desk.flows.mission.goal.update(cx, |field, cx| field.clear(window, cx));
                }
                shell.show_in_workflows(Shown::Mission(run_id), cx);
            }
            shell.notice = said(started);
        };
        self.run("Menunggu verifikasi…", work, then, window, cx);
    }

    fn allow_call(&mut self, ask: Arc<CallAsk>, window: &mut Window, cx: &mut Context<Self>) {
        if self.needs_pin() {
            self.open_browser(Goal::AllowCall(ask), window, cx);
            return;
        }
        let work = move |feed: &Feed| {
            let proof = confirm(feed, ask.act(), &call_reason(&ask))?;
            allow(feed, &ask, proof)
        };
        let then = |shell: &mut Self, result: Said, window: &mut Window, cx: &mut Context<Self>| {
            if result.is_ok() {
                shell.close_mission(window, cx);
            }
            shell.notice = said(result);
        };
        self.run("Menunggu verifikasi…", work, then, window, cx);
    }

    fn refuse_mission(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let call_id = match self.asked_mission().map(|asking| &asking.question) {
            None => return,
            Some(Question::Start { .. }) => return self.close_mission(window, cx),
            Some(Question::Call(ask)) => ask.call_id.clone(),
        };
        let then = |shell: &mut Self, (), window: &mut Window, cx: &mut Context<Self>| {
            shell.close_mission(window, cx);
        };
        self.act("Menolak…", move |app| app.decline_call(&call_id), then, window, cx);
    }

    /// Membuka atau menutup isi satu putaran, atau jawaban satu panggilan.
    fn toggle_reply(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let opened = self.desk.as_ref().and_then(|desk| desk.flows.mission.opened.as_ref());
        if opened.is_some_and(|(shown, _)| *shown == id) {
            return self.change_mission(|mission| mission.opened = None, cx);
        }
        let wanted = id.clone();
        let then = |shell: &mut Self, text: Option<String>, _: &mut Window, cx: &mut Context<Self>| {
            shell.change_mission(|mission| mission.opened = Some((id, text)), cx);
        };
        self.act("Membuka catatannya…", move |app| app.mission_text(&wanted), then, window, cx);
    }
}

/// Hanya dipanggil dari thread yang boleh memblokir.
pub(crate) fn start(feed: &Feed, preview: &MissionPreview, proof: Confirmation) -> Said {
    feed.app.start_mission(preview, proof).map_err(|error: AppError| text::app_error(&error))?;
    let doors = names(preview.mission().doors.iter().map(|door| door.name.as_str()));
    let text = format!("AI mulai bekerja dengan {doors}. Anda boleh memakai komputernya seperti biasa.");
    Ok(Notice::new(Tone::Good, text))
}

pub(crate) fn allow(feed: &Feed, ask: &CallAsk, proof: Confirmation) -> Said {
    feed.app.allow_call(&ask.call_id, proof).map_err(|error| text::app_error(&error))?;
    Ok(Notice::new(Tone::Good, format!("Panggilan {} diizinkan.", ask.number)))
}

/// Kalimat di dialog bukti kehadiran milik OS. Satu bukti ini berlaku untuk memakai connectornya dan, bila modelnya di
/// cloud, untuk mengirim isi connectornya ke sana. Karena itu keduanya selalu disebut.
fn start_reason(mission: &Mission) -> String {
    let doors = mission.doors.iter().map(|door| door.name.as_str()).collect::<Vec<_>>().join(", ");
    let limits = limits(mission.calls, mission.minutes);
    let (exact, general) = match &mission.host {
        Some(host) => (
            format!("mengizinkan AI memakai {doors}, {limits}, dan mengirim isinya ke {host}"),
            "mengizinkan AI memakai connector yang Anda pilih dan mengirim isinya ke model cloud".to_owned(),
        ),
        None => (
            format!("mengizinkan AI memakai {doors}, {limits}"),
            "mengizinkan AI memakai connector yang Anda pilih".to_owned(),
        ),
    };
    if Reason::new(&exact).is_ok() { exact } else { general }
}

fn call_reason(ask: &CallAsk) -> String {
    let exact = format!("mengizinkan satu panggilan {} ke {}", ask.tool, ask.door.host);
    if Reason::new(&exact).is_ok() { exact } else { "mengizinkan satu panggilan connector".into() }
}

/// Baris pertama tujuannya, untuk daftar.
pub(crate) fn name_of(run: &MissionRun) -> String {
    let goal = run.mission.as_ref().and_then(|mission| mission.goal.lines().next());
    goal.map_or_else(|| "Tugas yang sudah dihapus".into(), |goal| spelled(goal).into_owned())
}

/// Connector dan alat yang dipanggil.
pub(crate) fn called(run: &MissionRun, call: &MissionCall) -> String {
    let connector = run.name_of(&call.connector_id).unwrap_or("connector");
    format!("{} di {}", spelled(&call.tool), spelled(connector))
}

// Gambar

impl Shell {
    /// Menulis pekerjaan baru.
    pub(crate) fn mission_form(&self, flows: &FlowDesk, board: &Board, cx: &mut Context<Self>) -> Div {
        let mission = &flows.mission;
        let card = panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(widgets::heading("connector-judul", "Kerjakan dengan connector"));
        if board.projects.is_empty() {
            return card.child(muted("connector-tanpa-proyek", "Buat proyek di Tugas dulu."));
        }
        let ready: Vec<_> = board.connectors.iter().filter(|connector| connector.is_ready()).collect();
        let settings = button(
            "ke-connectors",
            "Buka Connectors",
            Look::Secondary,
            true,
            cx.listener(|shell, _, window, cx| shell.go_to_services(window, cx)),
        );
        if ready.is_empty() {
            return card
                .child(line(
                    "connector-belum",
                    "Belum ada connector yang siap. Hubungkan layanannya dan pilih alatnya di Pengaturan, bagian \
                     Connectors.",
                ))
                .child(div().flex().child(settings));
        }
        let chosen: Vec<_> = mission.chosen(board).iter().map(|one| one.id.clone()).collect();
        let is_full = chosen.len() >= DOORS_PER_MISSION;
        let doors = ready.iter().enumerate().map(|(index, connector)| {
            let (id, is_on) = (connector.id.clone(), chosen.contains(&connector.id));
            check_box(
                format!("pakai-connector-{index}"),
                spelled(&connector.name).into_owned(),
                is_on,
                cx.listener(move |shell, _, _, cx| {
                    let toggle = |mission: &mut MissionDesk| {
                        if is_on {
                            mission.doors.retain(|door| *door != id);
                        } else if !is_full {
                            mission.doors.push(id.clone());
                        }
                    };
                    shell.change_mission(toggle, cx);
                }),
            )
        });
        let doors: Vec<_> = doors.collect();
        let agent = self.mission_agent(mission).map(|(id, _)| id);
        let agents = self.opened().map(|opened| opened.office.agents.as_slice()).unwrap_or_default();
        let agents = agents.iter().filter(|one| one.is_active).enumerate().map(|(index, one)| {
            let id = one.id.clone();
            radio(
                format!("agen-connector-{index}"),
                spelled(&one.name).into_owned(),
                agent.as_ref() == Some(&one.id),
                cx.listener(move |shell, _, _, cx| {
                    shell.change_mission(|mission| mission.agent = Some(id.clone()), cx);
                }),
            )
        });
        let agents: Vec<_> = agents.collect();
        let sizes = SIZES.iter().enumerate().map(|(index, (name, calls, minutes))| {
            radio(
                format!("batas-connector-{index}"),
                format!("{name} · {calls} panggilan, {minutes} menit"),
                mission.size == index,
                cx.listener(move |shell, _, _, cx| shell.change_mission(|mission| mission.size = index, cx)),
            )
        });
        let sizes: Vec<_> = sizes.collect();
        let has_model = !board.local.is_empty() || board.models.iter().any(|model| model.cloud.is_some());
        let (is_off, is_running) = (self.is_called_off(), board.missions.iter().any(|run| run.is_running));
        let review = button(
            "tinjau-connector",
            self.busy.unwrap_or("Tinjau dan mulai"),
            Look::Primary,
            self.busy.is_none() && !is_off && !is_running && has_model && !chosen.is_empty(),
            cx.listener(|shell, _, window, cx| shell.preview_mission(window, cx)),
        );
        let hint = if is_off {
            "Otomasi sedang berhenti. Tekan Aktifkan otomasi dulu di atas."
        } else if is_running {
            "Satu pekerjaan masih berjalan. Yang berikutnya bisa dimulai sesudah itu selesai."
        } else if !has_model {
            "Belum ada model AI. Pasang di Model AI, atau hubungkan model cloud di Pengaturan."
        } else if chosen.is_empty() {
            "Pilih satu sampai tiga connector."
        } else {
            "Sesudah ini Anda membaca persetujuannya. Belum ada yang dikirim sebelum Anda menyetujuinya."
        };
        let about = format!(
            "Tulis satu tujuan dan setujui satu kali. AI memilih alatnya satu per satu, dan hasilnya menunggu Anda \
             tinjau. {KINDS}"
        );
        card.child(muted("connector-bantuan", about))
            .child(mission.goal.clone())
            .children(self.talk_button("bicara-connector", &mission.goal, cx))
            .children(self.phrase_button("frasa-connector", &mission.goal, cx))
            .child(labelled("pakai-label", "Connector", div().flex().flex_wrap().gap_2().children(doors)))
            .when(ready.len() > 1, |card| card.child(muted("connector-lintas", APART)))
            .when(agents.len() > 1, |card| {
                card.child(labelled(
                    "agen-connector-label",
                    "Agen",
                    group("agen-connector", "Agen").children(agents),
                ))
            })
            .when(has_model, |card| card.child(self.model_choice(board, cx)))
            .child(labelled(
                "batas-connector-label",
                "Batas pekerjaannya",
                group("batas-connector", "Batas pekerjaannya").children(sizes),
            ))
            .child(div().flex().flex_wrap().gap_3().child(review).child(settings))
            .child(muted("connector-keterangan", hint))
    }

    pub(crate) fn mission_page(&self, asking: &Asking, cx: &mut Context<Self>) -> AnyElement {
        match &asking.question {
            Question::Start { preview, agent, system, prompt, has_hidden } => {
                let words = (system.clone(), prompt.clone(), *has_hidden);
                self.mission_start_page(asking, preview, agent, words, cx)
            }
            Question::Call(ask) => self.call_page(asking, ask, cx),
        }
    }

    fn mission_start_page(
        &self,
        asking: &Asking,
        preview: &MissionPreview,
        agent: &str,
        (system, prompt, has_hidden): (SharedString, SharedString, bool),
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mission = preview.mission();
        let doors = names(mission.doors.iter().map(|door| door.name.as_str()));
        let headline = format!("Izinkan AI bekerja dengan {doors}?");
        let about = match &mission.host {
            Some(host) => format!(
                "Satu persetujuan ini untuk dua hal: AI memanggil alat di connector itu, dan jawabannya dikirim ke {host} \
                 setiap kali modelnya ditanya."
            ),
            None => "Satu persetujuan ini membuat AI memanggil alat di connector itu. Modelnya bekerja di perangkat ini."
                .to_owned(),
        };
        let reply = text::number(i64::try_from(REPLY_CHARS).unwrap_or(i64::MAX));
        let sent = match &mission.host {
            Some(host) => format!(
                "Dikirim ke {host} paling banyak {MISSION_ROUNDS} kali. Di bawah ini isi pertama yang persis akan \
                 dikirim. Isi berikutnya juga memuat jawaban connectornya, paling banyak {reply} karakter dari satu \
                 panggilan, jadi belum ada sekarang. Semuanya bisa Anda baca di halaman pekerjaannya, dan biayanya \
                 ditagih ke pemilik kunci API."
            ),
            None => format!(
                "Modelnya ditanya paling banyak {MISSION_ROUNDS} kali di perangkat ini. Di bawah ini isi pertamanya. Isi \
                 berikutnya juga memuat jawaban connectornya, dan bisa Anda baca di halaman pekerjaannya."
            ),
        };
        let tools = |choice: ToolUse| {
            let items = preview.kit.items().iter().filter(move |item| item.choice == choice);
            let named = |item: &cosmus_app_core::KitItem| {
                format!("{} di {}", spelled(&item.tool.name), spelled(&item.door.name))
            };
            let named: Vec<_> = items.map(named).collect();
            if named.is_empty() { "Tidak ada".to_owned() } else { named.join("\n") }
        };
        let content = div()
            .child(muted("tujuan-label", "Tujuannya"))
            .child(literal("tujuan-isi", spelled(&mission.goal).into_owned()))
            .children(mission.doors.iter().enumerate().map(|(index, door)| {
                let place = place_of(&door.host, &door.path);
                let name = format!("{} ({place})", spelled(&door.name));
                div().id(("connector", index)).child(detail("nama", "Connector", name))
            }))
            .child(detail("jalan-sendiri", "Jalan sendiri", tools(ToolUse::Runs)))
            .child(detail("ditanyakan", "Ditanyakan dulu", tools(ToolUse::Ask)))
            .child(detail("agen", "Agen", spelled(agent).into_owned()))
            .child(detail("model", "Model", spelled(&mission.model).into_owned()))
            .child(detail(
                "alamat",
                "Alamat model",
                mission.host.clone().unwrap_or_else(|| "Di perangkat ini".into()),
            ))
            .child(detail("batas", "Batas", limits(mission.calls, mission.minutes)))
            .child(muted("golongan", KINDS))
            .when(mission.doors.len() > 1, |inner| inner.child(muted("lintas", APART)))
            .child(muted("berhenti", WAYS_TO_STOP))
            .child(line("kirim-connector", sent).pt_2())
            .when(has_hidden, |inner| inner.child(notice("karakter", &hidden())))
            .child(muted("sistem-label", "Petunjuk untuk model").pt_2())
            .child(literal("sistem", system))
            .child(muted("pesan-label", "Tujuan dan alat yang bisa dipilih").pt_2())
            .child(literal("pesan-isi", prompt));
        let refuse = button(
            "batal-connector-kerja",
            "Batal",
            Look::Secondary,
            self.busy.is_none(),
            cx.listener(|shell, _, window, cx| shell.refuse_mission(window, cx)),
        );
        let on_accept = cx.listener(|shell, event, window, cx| shell.accept_mission(event, window, cx));
        let label = self.busy.unwrap_or("Setujui dan mulai");
        let accept = |is_read| button("mulai-connector", label, Look::Primary, is_read, on_accept);
        self.review_page("persetujuan-connector", format!("Persetujuan: {headline}"), cx)
            .child(title("judul", headline).flex_none().text_size(px(26.)).line_height(px(34.)))
            .child(muted("tentang", about).flex_none().max_w(px(760.)))
            .child(asking.review.pane("isi-connector", "Yang akan disetujui", content))
            .child(self.review_actions(&asking.review, "menyetujui", refuse, None, accept, cx))
            .into_any_element()
    }

    fn call_page(&self, asking: &Asking, ask: &CallAsk, cx: &mut Context<Self>) -> AnyElement {
        let left = self.call_time(ask);
        let headline = ask.headline();
        let heard = (!ask.heard.is_empty()).then(|| {
            let text = format!(
                "Pekerjaan ini sudah membaca isi dari {}. Periksa apakah isian di bawah membawa isi itu ke {}.",
                names(ask.heard.iter().map(String::as_str)),
                spelled(&ask.door.name)
            );
            notice("lintas-connector", &Notice::new(Tone::Attention, text))
        });
        let repeat = ask.is_repeat.then(|| {
            let text = "Panggilan yang sama persis pernah dikirim dan hasilnya belum pasti. Bila dulu sudah berhasil, \
                        mengizinkannya membuatnya terjadi dua kali.";
            notice("panggilan-berulang", &Notice::new(Tone::Attention, text))
        });
        let inputs = ask.inputs.iter().enumerate().map(|(index, (name, value))| {
            div()
                .id(("isian", index))
                .child(muted("isian-nama", name.clone()))
                .child(literal("isian-nilai", if value.is_empty() { "(kosong)" } else { value }.to_owned()))
        });
        let content = div()
            .child(detail("connector", "Connector", spelled(&ask.door.name).into_owned()))
            .child(detail("alamat", "Alamat", place_of(&ask.door.host, &ask.door.path)))
            .child(detail("alat", "Alat", spelled(&ask.tool).into_owned()))
            .children(heard)
            .children(repeat)
            .child(line("isian-label", "Yang akan dikirim").pt_2())
            .when(ask.inputs.is_empty(), |inner| {
                inner.child(muted("tanpa-isian", "Panggilan ini tidak punya isian."))
            })
            .children(inputs)
            .child(muted(
                "akibat",
                "AI yang memilih alat dan menyusun isian ini, dan isinya bisa dipengaruhi yang baru dibacanya. \
                 Akibatnya bisa sampai ke orang lain atau tidak bisa dibatalkan. Izinkan hanya bila Anda tahu apa yang \
                 terjadi sesudahnya.",
            ))
            .child(muted("tujuan-label", "Tujuan yang sudah Anda setujui").pt_2())
            .child(literal("tujuan-isi", spelled(&ask.mission.goal).into_owned()));
        let is_ready = self.busy.is_none();
        let refuse = button(
            "tolak-panggilan",
            "Jangan izinkan",
            Look::Secondary,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.refuse_mission(window, cx)),
        );
        let close = button(
            "tutup-panggilan",
            "Tutup",
            Look::Plain,
            is_ready,
            cx.listener(|shell, _, window, cx| shell.close_mission(window, cx)),
        );
        let on_accept = cx.listener(|shell, event, window, cx| shell.accept_mission(event, window, cx));
        let label = self.busy.unwrap_or("Izinkan panggilan ini");
        let accept = |is_read| {
            button("izinkan-panggilan", label, Look::Primary, is_read && !left.is_zero(), on_accept)
        };
        let time = if left.is_zero() {
            "Waktunya sudah lewat, jadi panggilan ini tidak dikirim.".into()
        } else {
            format!("Sisa waktu: {}", text::clock(left))
        };
        let about =
            format!("Panggilan {} yang dipilih AI. Hanya panggilan ini yang Anda izinkan.", ask.number);
        self.review_page("panggilan-connector", format!("Pertanyaan: {headline}"), cx)
            .child(title("judul", headline).flex_none().text_size(px(26.)).line_height(px(34.)))
            .child(muted("tentang", about).flex_none().max_w(px(760.)))
            .child(asking.review.pane("isi-panggilan", "Yang akan diizinkan", content))
            .child(line("sisa-waktu", time).flex_none())
            .child(self.review_actions(&asking.review, "mengizinkan", refuse, Some(close), accept, cx))
            .into_any_element()
    }

    /// Pekerjaan terbaru di daftar kiri, dan tombol untuk yang baru.
    pub(crate) fn mission_list(
        &self,
        board: &Board,
        shown: &Shown,
        is_ready: bool,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let may_start = self.may(Ability::Automate) && self.offers(cosmus_app_core::Part::Connectors);
        if board.missions.is_empty() && !may_start {
            return None;
        }
        let rows = board.missions.iter().enumerate().map(|(index, run)| {
            let (id, state) = (run.run_id.clone(), text::mission_run(run));
            let (name, at) = (name_of(run), text::when(run.approved_at_ms));
            choice_row(
                format!("connector-kerja-{index}"),
                format!("{name}, {}, {at}", state.text),
                *shown == Shown::Mission(run.run_id.clone()),
                is_ready,
                cx.listener(move |shell, _, _, cx| {
                    _ = shell.show_in_workflows(Shown::Mission(id.clone()), cx);
                }),
            )
            .child(div().truncate().child(name))
            .child(chip("keadaan", &state))
            .child(muted("waktu", at).text_size(px(13.)))
        });
        let rows: Vec<_> = rows.collect();
        let new = may_start.then(|| {
            button(
                "kerja-connector-baru",
                "Kerjakan dengan connector",
                Look::Secondary,
                is_ready,
                cx.listener(|shell, _, _, cx| _ = shell.show_in_workflows(Shown::NewMission, cx)),
            )
        });
        let list = div().flex().flex_col().gap_2().child(muted("connector-label", "Connectors"));
        Some(list.children(rows).children(new))
    }

    pub(crate) fn mission_panel(&self, flows: &FlowDesk, run: &MissionRun, cx: &mut Context<Self>) -> Div {
        let is_ready = self.busy.is_none();
        let Some(mission) = &run.mission else {
            return panel().child(line(
                "connector-terhapus",
                "Tugas pekerjaan ini sudah dihapus, jadi isinya tidak ada lagi.",
            ));
        };
        let calls: Vec<_> = run.calls.iter().map(|call| self.call_row(flows, run, call, cx)).collect();
        let waiting = self.waiting_calls().find(|(waiting, _)| waiting.run_id == run.run_id);
        let review = waiting.map(|(_, call)| {
            let id = call.id.clone();
            button(
                "tinjau-panggilan",
                self.busy.map_or_else(|| format!("Tinjau panggilan {}", call.number), Into::into),
                Look::Primary,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.open_call(&id, window, cx)),
            )
        });
        let cancel = (run.is_running && self.may(Ability::ChangeWork)).then(|| {
            let id = run.run_id.clone();
            button(
                "hentikan-connector",
                "Hentikan pekerjaan",
                Look::Secondary,
                is_ready,
                cx.listener(move |shell, _, window, cx| shell.cancel_run(id.clone(), window, cx)),
            )
        });
        let (project_id, task_id) = (run.project_id.clone(), run.task_id.clone());
        let result = button(
            "hasil-connector",
            finish_label(run.is_running, run.report.is_some()),
            finish_look(run.is_running, run.report.is_some()),
            is_ready,
            cx.listener(move |shell, _, window, cx| {
                shell.open_task(project_id.clone(), task_id.clone(), window, cx);
            }),
        );
        let is_sent = |call: &&MissionCall| {
            matches!(
                call.status,
                CallStatus::Sending | CallStatus::Done | CallStatus::Failed | CallStatus::Unsure
            )
        };
        let sent = run.calls.iter().filter(is_sent).count();
        let host = mission.host.clone().unwrap_or_else(|| "Di perangkat ini".into());
        let route = if mission.host.is_some() { Route::Cloud } else { Route::Gguf };
        let end = run.code.as_deref().map(|code| text::run_error(code, route));
        let rounds = run.rounds.iter().enumerate().map(|(index, round)| {
            let name = format!("Putaran {} · {}", index + 1, text::when(round.at_ms));
            let words = (format!("putaran-{index}"), name, "Lihat isinya");
            let shown = (flows.mission.opened.as_ref(), "catatan pekerjaan ini");
            self.kept_text(shown, words, (&round.id, round.has_text), Self::toggle_reply, cx)
        });
        let rounds: Vec<_> = rounds.collect();
        let doors = names(mission.doors.iter().map(|door| door.name.as_str()));
        panel()
            .flex()
            .flex_col()
            .gap_4()
            .child(widgets::heading("connector-nama", format!("Pekerjaan dengan {doors}")))
            .child(chip("connector-keadaan", &text::mission_run(run)))
            .children(end.map(|end| line("connector-akhir", end)))
            .child(passage("connector-tujuan", spelled(&mission.goal)))
            .when(run.is_running, |panel| panel.child(muted("connector-berhenti", WAYS_TO_STOP)))
            .child(fact(
                "connector-model",
                "Model",
                line("connector-model-nilai", spelled(&mission.model).into_owned()),
            ))
            .child(fact("connector-alamat", "Alamat model", line("connector-alamat-nilai", host)))
            .child(fact(
                "connector-batas",
                "Panggilan",
                line(
                    "connector-batas-nilai",
                    format!("{sent} dari {} · {}", mission.calls, limits(mission.calls, mission.minutes)),
                ),
            ))
            .child(div().flex().flex_wrap().gap_3().children(cancel).children(review).child(result))
            .children(run.report.as_deref().map(|text| report("connector-laporan", text)))
            .when(calls.is_empty(), |panel| {
                panel.child(muted("connector-tanpa-panggilan", "Belum ada panggilan yang dipilih AI."))
            })
            .when(!calls.is_empty(), |panel| panel.child(step_list(calls)))
            .when(!rounds.is_empty(), |panel| {
                let label =
                    if mission.host.is_some() { "Yang dikirim ke model" } else { "Yang diberikan ke model" };
                panel.child(line("putaran-label", label)).children(rounds)
            })
    }

    fn call_row(
        &self,
        flows: &FlowDesk,
        run: &MissionRun,
        call: &MissionCall,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let details = inputs(call)
            .into_iter()
            .map(|(name, value)| div().child(muted("isian-nama", name)).child(literal("isian-nilai", value)));
        let connector = run.name_of(&call.connector_id).unwrap_or("connector");
        let reply = call.has_text.then(|| {
            let shown = (flows.mission.opened.as_ref(), &*spelled(connector));
            let words = (format!("jawaban-{}", call.number), String::new(), "Lihat jawabannya");
            self.kept_text(shown, words, (&call.id, true), Self::toggle_reply, cx)
        });
        row(call.number, called(run, call), details.collect())
            .child(chip("hasil", &text::call_status(call.status)))
            .children(call.code.as_deref().map(|code| muted("sebab", text::call_end(code))))
            .children(reply)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mission(name: &str, host: Option<&str>) -> Mission {
        let door = serde_json::json!({ "id": "c-1", "name": name, "host": "a.example", "path": "/mcp", "version": 1 });
        let mission = serde_json::json!({
            "goal": "cari catatan", "doors": [door], "model": "Model uji", "host": host, "calls": 25, "minutes": 10,
        });
        serde_json::from_value(mission).unwrap()
    }

    /// Satu bukti berlaku untuk dua hal, jadi dialognya menyebut dua-duanya, juga saat namanya tidak bisa ditulis.
    #[test]
    fn the_system_dialog_names_both_calling_and_sending() {
        let long = "Nama yang sangat panjang ".repeat(20);
        for name in ["Catatan", &long] {
            let reason = start_reason(&mission(name, Some("api.example.com")));
            assert!(Reason::new(&reason).is_ok(), "{reason}");
            assert!(reason.contains("memakai") && reason.contains("mengirim isinya"), "{reason}");
        }
        let exact = start_reason(&mission("Catatan", Some("api.example.com")));
        assert!(exact.contains("Catatan") && exact.contains("api.example.com"), "{exact}");
        assert!(exact.contains("25 panggilan") && exact.contains("10 menit"), "{exact}");
        let local = start_reason(&mission("Catatan", None));
        assert!(!local.contains("mengirim"), "{local}");
    }
}
