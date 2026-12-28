//! Percakapan suara: satu perintah diucapkan, dikerjakan tim, lalu jawabannya dibacakan. Aturannya di
//! `docs/06-security.md` bagian "Suara".
//!
//! Yang diucapkan bisa memberi tugas untuk model di perangkat ini, mencatat revisi, dan menghentikan. Tidak ada yang bisa
//! disetujui dengan suara: pengiriman ke cloud, pembacaan aplikasi, dan Kendali AI selalu menunggu tombol di layar.

use std::time::Duration;

use cosmus_domain::{
    automation::FlowStatus,
    crew::{CHECKER, PLANNER, addressed, role_for, stuck},
    errand::{wants_reading, wants_reply},
    legible, new_id,
    spoken::{Meaning, meaning},
    work::{Ability, Decision, RunStatus, TaskStatus},
};
use cosmus_storage_sqlite::{Actor, Agent, CrewError, FoundTask, NewReview, StoreError, Workspace};
use tokio::{
    sync::watch,
    time::{Instant, sleep},
};

use crate::{
    AppError, AppService, Halt, Part,
    control::can_steer,
    team::{named_project, order_task},
    voice::spoken,
};

/// Proyek untuk tugas yang diucapkan.
const PROJECT: &str = "Dari suara";
/// Jeda yang mengakhiri satu kalimat.
pub const PAUSE: Duration = Duration::from_millis(2_500);
/// Paling singkat perintahnya terlihat sebelum dikerjakan, supaya yang salah dengar sempat dibatalkan.
pub const SECOND_THOUGHT: Duration = Duration::from_secs(3);
/// Mikrofonnya hanya terbuka lagi sendiri selama ini sejak orangnya terakhir bicara. Sesudahnya menunggu tombol.
pub const ATTENTIVE: Duration = Duration::from_secs(60);
/// Percakapan yang tidak dilanjutkan berakhir sesudah ini.
pub const REST: Duration = Duration::from_secs(60);
/// Tugas yang selama ini tidak dikerjakan siapa pun berarti menunggu orangnya.
const IDLE: Duration = Duration::from_secs(10);
const LOOK: Duration = Duration::from_millis(400);
/// Hasil dibacakan sampai di sini. Pesan pendek dibacakan utuh.
const ANSWER_CHARS: usize = 900;
const ORDER_CHARS: usize = 160;

const ONLY_BUTTONS: &str = "Persetujuan hanya lewat tombol di layar, tidak dengan suara.";
const STOPPED: &str = "Sudah saya hentikan.";
const NOTHING_RUNS: &str = "Tidak ada yang sedang berjalan.";
const FAILED: &str = "Tugasnya belum berhasil. Alasannya ada di layar.";
const NEEDS_MODEL: &str = "Tugasnya sudah saya catat. Pilih modelnya di layar supaya bisa dikerjakan.";
const NEEDS_READING: &str =
    "Aplikasinya harus dibaca dulu. Tekan tombolnya di layar supaya bisa saya kerjakan.";
const NEEDS_CONTROL: &str = "Tujuannya sudah saya isi. Periksa dan setujui di layar, lalu saya kerjakan.";

/// Kabar untuk layar. Sengaja tanpa `Debug`, supaya yang diucapkan tidak ikut tercatat.
#[derive(Clone, PartialEq, Eq)]
pub enum Talk {
    /// Mikrofonnya terbuka.
    Listens,
    /// Seluruh yang terdengar sejauh ini.
    Hears(String),
    /// Segera dikerjakan, kecuali diulang atau ditutup.
    Confirms(String),
    /// Mikrofonnya mati selama dikerjakan.
    Works {
        task: Option<Spoken>,
        agent: String,
    },
    /// Yang sedang dibacakan.
    Says(String),
    Asks(Asked),
    /// Jawabannya sudah dibacakan, dan mikrofonnya menunggu tombol.
    Rests,
}

/// Tugas yang lahir dari percakapan ini.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spoken {
    pub project_id: String,
    pub task_id: String,
}

/// Yang hanya bisa dilanjutkan orangnya di layar.
#[derive(Clone, PartialEq, Eq)]
pub enum Asked {
    Model(Spoken),
    Reading(Spoken),
    /// Persetujuan Kendali AI dengan tujuan ini.
    Control {
        target_id: String,
        goal: String,
    },
}

/// Pekerjaan yang jawabannya ditunggu.
#[derive(Clone)]
enum Awaited {
    Task(Spoken),
    /// Sesi Kendali AI yang disetujui sesudah waktu ini.
    Control {
        since_ms: i64,
    },
}

enum Progress {
    Working,
    /// Tidak dikerjakan siapa pun, dan mungkin menunggu orangnya.
    Idle {
        reads_first: bool,
    },
    Answered {
        run_id: String,
        text: String,
    },
    Failed,
    /// Sudah diputuskan di layar, jadi tidak ada lagi yang ditunggu.
    Settled,
}

/// Hasil yang baru dibacakan, dan bisa diberi catatan.
struct Answer {
    task: Spoken,
    run_id: String,
    is_stuck: bool,
}

enum Turn {
    Listen,
    Wait,
    End(Halt),
}

struct Waiting {
    on: Awaited,
    /// Selama ini tidak dikerjakan siapa pun sebelum orangnya diminta melihat layar.
    patience: Duration,
    has_asked: bool,
}

struct Talking<'a, F> {
    app: &'a AppService,
    /// Berubah setiap kali tombol atau pintasan **Bicara** ditekan.
    next: watch::Receiver<u32>,
    tells: F,
    last_spoke: Instant,
    waiting: Option<Waiting>,
    answer: Option<Answer>,
}

impl AppService {
    /// Satu percakapan, sampai selesai, hening, atau terkunci. Melepasnya mematikan mikrofon dan pembacanya, dan tugas
    /// yang sudah diberikan tetap dikerjakan. Perubahan `next` mengakhiri kalimat yang sedang diucapkan, dan selain itu
    /// membuka mikrofonnya lagi.
    pub async fn converse(
        &self,
        next: watch::Receiver<u32>,
        tells: impl FnMut(Talk) + Send,
    ) -> Result<Halt, AppError> {
        let last_spoke = Instant::now();
        let mut talking = Talking { app: self, next, tells, last_spoke, waiting: None, answer: None };
        let mut turn = Turn::Listen;
        loop {
            turn = match turn {
                Turn::Listen => talking.listen().await?,
                Turn::Wait => talking.wait().await?,
                Turn::End(halt) => return Ok(halt),
            };
        }
    }

    /// Tugas baru untuk agen yang disebut, atau untuk yang perannya cocok. `true` bila langsung dikerjakan di sini.
    fn order_by_voice(&self, text: &str) -> Result<(Spoken, bool), AppError> {
        self.change(Ability::ChangeWork, "voice.task", |workspace, by| {
            let (agent_id, order) = chosen(&workspace.agents()?, text).ok_or(CrewError::Inactive)?;
            let key = new_id();
            let project_id = named_project(workspace, by, PROJECT, &key)?;
            let starts_itself = !wants_reading(&order) && !wants_reply(&order);
            let task = order_task(workspace, by, (&project_id, &agent_id), &order, starts_itself, &key)?
                .ok_or(StoreError::InvalidText)?;
            let can_start = task.status == TaskStatus::Ready && workspace.lack_of(&task.id)?.is_none();
            let is_started = can_start && self.start_or_wait(workspace, by, &task)?;
            Ok((Spoken { project_id, task_id: task.id }, is_started))
        })
    }

    /// Tugasnya sudah tercatat, jadi kegagalan memulai tidak menghapusnya.
    fn start_or_wait(
        &self,
        workspace: &Workspace,
        by: &Actor<'_>,
        task: &FoundTask,
    ) -> Result<bool, StoreError> {
        self.start_here(workspace, by, task, &new_id())
            .or_else(|error| if error.is_storage_down() { Err(error) } else { Ok(false) })
    }

    fn revise_by_voice(&self, answer: &Answer, note: &str) -> Result<bool, AppError> {
        let expected_version = {
            let open = self.open();
            let workspace = &open.as_ref().ok_or(StoreError::Missing)?.workspace;
            workspace.found_task(&answer.task.task_id)?.ok_or(StoreError::Missing)?.version
        };
        let review = NewReview {
            run_id: &answer.run_id,
            expected_version,
            decision: Decision::RevisionRequested,
            note,
        };
        self.revise(&answer.task.task_id, &review)
    }

    /// Menghentikan tugas dari percakapan ini, dan semua otomasi bila ada yang berjalan. `false` bila tidak ada.
    fn stop_by_voice(&self, awaited: Option<&Awaited>) -> Result<bool, AppError> {
        let (run_id, is_automating) = {
            let open = self.open();
            let workspace = &open.as_ref().ok_or(StoreError::Missing)?.workspace;
            let last = match awaited {
                Some(Awaited::Task(task)) => workspace.task_detail(&task.task_id)?.runs.into_iter().next(),
                _ => None,
            };
            let is_open = |status| matches!(status, FlowStatus::Running | FlowStatus::Queued);
            let is_automating = workspace.active_control()?.is_some()
                || workspace.flows(FLOWS_SEEN)?.iter().any(|flow| is_open(flow.status));
            (last.filter(|run| is_live(run.status)).map(|run| run.id), is_automating)
        };
        if is_automating {
            self.stop_automation()?;
        }
        if let Some(run_id) = &run_id {
            self.cancel_run(run_id)?;
        }
        Ok(is_automating || run_id.is_some())
    }

    fn progress(&self, awaited: &Awaited) -> Result<Progress, AppError> {
        let open = self.open();
        let workspace = &open.as_ref().ok_or(StoreError::Missing)?.workspace;
        Ok(match awaited {
            Awaited::Task(task) => task_progress(workspace, &task.task_id)?,
            Awaited::Control { since_ms } => {
                let sessions = workspace.control_runs(FLOWS_SEEN)?;
                match sessions.into_iter().find(|run| run.approved_at_ms >= *since_ms) {
                    None => Progress::Idle { reads_first: false },
                    Some(run) if is_live(run.status) => Progress::Working,
                    Some(run) => run
                        .report
                        .map_or(Progress::Failed, |text| Progress::Answered { run_id: run.run_id, text }),
                }
            }
        })
    }

    fn worker_of(&self, task: &Spoken) -> Result<Option<String>, AppError> {
        let open = self.open();
        let workspace = &open.as_ref().ok_or(StoreError::Missing)?.workspace;
        let tasks = workspace.tasks(&task.project_id)?;
        let agent_id =
            tasks.into_iter().find(|found| found.id == task.task_id).and_then(|found| found.agent_id);
        let agents = workspace.agents()?;
        Ok(agents.into_iter().find(|agent| Some(&agent.id) == agent_id.as_ref()).map(|agent| agent.name))
    }

    /// Aplikasi yang boleh dikerjakan dengan Kendali AI: ID dan namanya.
    fn steerable(&self) -> Result<Vec<(String, String)>, AppError> {
        if !self.offers(Part::Apps) {
            return Ok(Vec::new());
        }
        let open = self.open();
        let targets = open.as_ref().ok_or(StoreError::Missing)?.workspace.targets()?;
        Ok(targets.into_iter().filter(can_steer).map(|target| (target.id, target.name)).collect())
    }
}

const FLOWS_SEEN: usize = 20;

const fn is_live(status: RunStatus) -> bool {
    matches!(status, RunStatus::Queued | RunStatus::Running)
}

fn task_progress(workspace: &Workspace, task_id: &str) -> Result<Progress, StoreError> {
    let Some(task) = workspace.found_task(task_id)? else { return Ok(Progress::Settled) };
    Ok(match (task.status, task.result_of) {
        (TaskStatus::Queued | TaskStatus::Running, _) => Progress::Working,
        (TaskStatus::Review, Some(run_id)) => {
            Progress::Answered { text: workspace.result_text(&run_id)?, run_id }
        }
        (TaskStatus::Approved | TaskStatus::Archived, _) => Progress::Settled,
        _ => {
            let last = workspace.task_detail(task_id)?.runs.into_iter().next();
            match last.filter(|run| run.review.is_none()) {
                Some(run) if run.retry_at_ms.is_some() => Progress::Working,
                Some(run) if run.status != RunStatus::Succeeded => Progress::Failed,
                _ => Progress::Idle { reads_first: workspace.lack_of(task_id)?.is_some() },
            }
        }
    })
}

/// Agen untuk perintah ini, dan perintahnya tanpa namanya.
fn chosen(agents: &[Agent], text: &str) -> Option<(String, String)> {
    let active: Vec<&Agent> = agents.iter().filter(|agent| agent.is_active).collect();
    let names: Vec<&str> = active.iter().map(|agent| agent.name.as_str()).collect();
    if let Some((index, order)) = addressed(text, &names).filter(|(_, order)| !order.is_empty()) {
        return Some((active[index].id.clone(), order.to_owned()));
    }
    let role = role_for(text, wants_reply(text));
    let agent = active
        .iter()
        .find(|agent| agent.role_key == role)
        .or_else(|| active.iter().find(|agent| ![PLANNER, CHECKER].contains(&agent.role_key.as_str())))
        .or(active.first())?;
    Some((agent.id.clone(), text.trim().to_owned()))
}

fn shortened(text: &str) -> String {
    let mut short: String = text.chars().take(ORDER_CHARS).collect();
    if short.len() < text.len() {
        short.push('…');
    }
    short
}

impl<F: FnMut(Talk) + Send> Talking<'_, F> {
    /// Diam selagi pekerjaannya masih berjalan berarti tetap menunggu.
    async fn listen(&mut self) -> Result<Turn, AppError> {
        let (halt, text) = self.hear().await?;
        let text = text.trim();
        if matches!(halt, Halt::Locked | Halt::Broken) {
            return Ok(Turn::End(halt));
        }
        if text.is_empty() {
            return Ok(if self.waiting.is_some() { Turn::Wait } else { Turn::End(halt) });
        }
        self.last_spoke = Instant::now();
        let apps = self.app.steerable()?;
        let names: Vec<&str> = apps.iter().map(|(_, name)| name.as_str()).collect();
        // Agen yang bertanya menunggu keterangan, jadi jawabannya adalah catatan untuk tugas itu.
        let is_asked = self.answer.as_ref().is_some_and(|answer| answer.is_stuck);
        match meaning(text, &names, self.answer.is_some()) {
            Meaning::StopWork => {
                let on = self.waiting.take().map(|waiting| waiting.on);
                let is_stopped = self.app.stop_by_voice(on.as_ref())?;
                self.say(if is_stopped { STOPPED } else { NOTHING_RUNS }).await?;
                Ok(Turn::End(Halt::Stopped))
            }
            Meaning::Enough => Ok(Turn::End(Halt::Stopped)),
            Meaning::Verdict => {
                self.say(ONLY_BUTTONS).await?;
                Ok(Turn::Listen)
            }
            Meaning::Revise => self.revise(text).await,
            Meaning::Order | Meaning::Steer(_) if is_asked => self.revise(text).await,
            Meaning::Steer(index) => {
                let on = Awaited::Control { since_ms: self.app.now_ms() };
                self.answer = None;
                (self.tells)(Talk::Asks(Asked::Control {
                    target_id: apps[index].0.clone(),
                    goal: text.to_owned(),
                }));
                self.speak(NEEDS_CONTROL).await?;
                self.waiting = Some(Waiting { on, patience: IDLE, has_asked: true });
                Ok(Turn::Wait)
            }
            Meaning::Order => {
                if !self.confirms("Saya kerjakan", text).await? {
                    return Ok(Turn::Listen);
                }
                self.answer = None;
                let (task, is_started) = self.app.order_by_voice(text)?;
                Ok(self.awaits(task, is_started))
            }
        }
    }

    /// Satu kalimat. Tombol **Bicara** mengakhirinya lebih cepat.
    async fn hear(&mut self) -> Result<(Halt, String), AppError> {
        self.next.mark_unchanged();
        if !self.app.is_attended() {
            return Ok((Halt::Locked, String::new()));
        }
        (self.tells)(Talk::Listens);
        let mut text = String::new();
        let halt = {
            let tells = &mut self.tells;
            let hearing = self.app.hear(PAUSE, |heard| {
                heard.clone_into(&mut text);
                tells(Talk::Hears(heard.to_owned()));
            });
            tokio::pin!(hearing);
            loop {
                tokio::select! {
                    halt = &mut hearing => break halt?,
                    Ok(()) = self.next.changed() => self.app.end_dictation(),
                }
            }
        };
        Ok((halt, text))
    }

    async fn revise(&mut self, note: &str) -> Result<Turn, AppError> {
        if !self.confirms("Saya perbaiki", note).await? {
            return Ok(Turn::Listen);
        }
        let Some(answer) = self.answer.take() else { return Ok(Turn::Listen) };
        let is_started = self.app.revise_by_voice(&answer, note)?;
        Ok(self.awaits(answer.task, is_started))
    }

    fn awaits(&mut self, task: Spoken, is_started: bool) -> Turn {
        let patience = if is_started { IDLE } else { Duration::ZERO };
        self.waiting = Some(Waiting { on: Awaited::Task(task), patience, has_asked: false });
        Turn::Wait
    }

    /// Mengulang yang terdengar sebelum dikerjakan. `false` bila orangnya ingin mengatakannya lagi, atau COSMUS terkunci.
    async fn confirms(&mut self, will: &str, text: &str) -> Result<bool, AppError> {
        let since = Instant::now();
        (self.tells)(Talk::Confirms(text.to_owned()));
        let is_whole = self.speak(&format!("{will}: {}", shortened(text))).await?
            && self.passes(SECOND_THOUGHT.saturating_sub(since.elapsed())).await;
        Ok(is_whole && self.app.is_attended())
    }

    /// Menampilkan dan membacakannya. `false` bila dipotong tombol **Bicara**.
    async fn say(&mut self, text: &str) -> Result<bool, AppError> {
        (self.tells)(Talk::Says(text.to_owned()));
        self.speak(text).await
    }

    async fn speak(&mut self, text: &str) -> Result<bool, AppError> {
        self.next.mark_unchanged();
        tokio::select! {
            read = self.app.aloud(text) => match read {
                // Tanpa suara bahasa Indonesia, tulisannya tetap tampil.
                Ok(()) | Err(AppError::NoVoice) => Ok(true),
                Err(error) => Err(error),
            },
            Ok(()) = self.next.changed() => Ok(false),
        }
    }

    /// `false` bila tombol **Bicara** ditekan sebelum waktunya habis.
    async fn passes(&mut self, time: Duration) -> bool {
        tokio::select! {
            () = sleep(time) => true,
            Ok(()) = self.next.changed() => false,
        }
    }

    /// Mikrofonnya mati selama menunggu. Tombol **Bicara** membukanya, misalnya untuk menghentikan.
    async fn wait(&mut self) -> Result<Turn, AppError> {
        let Some(Waiting { on, mut patience, mut has_asked }) = self.waiting.take() else {
            return Ok(Turn::Listen);
        };
        let mut idle_since = Instant::now();
        self.next.mark_unchanged();
        self.tells_work(&on)?;
        loop {
            if !self.app.is_attended() {
                return Ok(Turn::End(Halt::Locked));
            }
            match self.app.progress(&on)? {
                Progress::Working => {
                    if has_asked {
                        self.tells_work(&on)?;
                    }
                    (idle_since, has_asked, patience) = (Instant::now(), false, IDLE);
                }
                Progress::Idle { reads_first } => {
                    if let Awaited::Task(task) = &on
                        && !has_asked
                        && idle_since.elapsed() >= patience
                    {
                        has_asked = true;
                        let (asked, line) = if reads_first {
                            (Asked::Reading(task.clone()), NEEDS_READING)
                        } else {
                            (Asked::Model(task.clone()), NEEDS_MODEL)
                        };
                        (self.tells)(Talk::Asks(asked));
                        self.speak(line).await?;
                    }
                }
                Progress::Answered { run_id, text } => return self.answered(on, run_id, &text).await,
                Progress::Failed => {
                    self.say(FAILED).await?;
                    return self.rest().await;
                }
                Progress::Settled => return Ok(Turn::End(Halt::Stopped)),
            }
            if !self.passes(LOOK).await {
                self.waiting = Some(Waiting { on, patience, has_asked });
                return Ok(Turn::Listen);
            }
        }
    }

    fn tells_work(&mut self, on: &Awaited) -> Result<(), AppError> {
        let (task, agent) = match on {
            Awaited::Task(task) => (Some(task.clone()), self.app.worker_of(task)?),
            Awaited::Control { .. } => (None, None),
        };
        (self.tells)(Talk::Works { task, agent: agent.unwrap_or_default() });
        Ok(())
    }

    async fn answered(&mut self, on: Awaited, run_id: String, text: &str) -> Result<Turn, AppError> {
        let problem = stuck(text);
        let said = spoken(&legible(problem.unwrap_or(text)), ANSWER_CHARS);
        self.answer = match on {
            Awaited::Task(task) => Some(Answer { task, run_id, is_stuck: problem.is_some() }),
            Awaited::Control { .. } => None,
        };
        let is_whole = self.say(&said).await?;
        // Yang memotong bacaannya ingin bicara.
        if !is_whole || self.last_spoke.elapsed() <= ATTENTIVE {
            return Ok(Turn::Listen);
        }
        self.rest().await
    }

    async fn rest(&mut self) -> Result<Turn, AppError> {
        (self.tells)(Talk::Rests);
        self.next.mark_unchanged();
        let since = Instant::now();
        while since.elapsed() < REST {
            if !self.app.is_attended() {
                return Ok(Turn::End(Halt::Locked));
            }
            if !self.passes(LOOK).await {
                return Ok(Turn::Listen);
            }
        }
        Ok(Turn::End(Halt::Silent))
    }
}
