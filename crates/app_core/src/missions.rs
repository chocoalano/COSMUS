//! Pekerjaan dengan connector: satu persetujuan untuk satu tujuan, lalu model memilih alatnya satu per satu. Yang menilai
//! tiap panggilan adalah `cosmus_approval`, dan permintaannya disusun jaringan dari izinnya. Aturannya di
//! `docs/06-security.md` bagian "Connectors".

use std::{collections::HashMap, time::Duration};

use cosmus_ai_gateway::{Request, Shape};
use cosmus_approval::{
    Barred, CallLive, CallPermit, CallScope, Denied, Door, Mission, Session, Stop, Weight, authorize_call,
    same_call, weigh_call,
};
use cosmus_connectors::{
    Heard, Item, Kit, Moment, Past, PastEnd, Room, Turn, TurnError, Wanted, WireError, briefing, heard, log,
    result, situation, turn_schema,
};
use cosmus_domain::{
    SessionState,
    automation::{APPROVAL_MS, Purpose},
    connector::{CallStatus, DOORS_PER_MISSION, MISSION_MINUTES, MISSION_ROUNDS},
    crew::STUCK,
    new_id,
    work::{Ability, Role, Template},
};
use cosmus_egress::{EgressError, Era, Reply};
use cosmus_platform_bridge::OsSession;
use cosmus_presence::Act;
use cosmus_sso_client::{Confirmation, Need};
use cosmus_storage_sqlite::{
    CallBegin, Connector, EgressRefusal, How, Job, Limits, MissionJob, NewMission, ServiceEnd, StoreError,
    Workspace,
};
use tokio::{pin, select, sync::Notify, time::sleep};

use crate::{
    AppError, AppService, Brain, ServiceError,
    connectors::Place,
    control::{Chosen, ChosenHow},
    flows::stored,
    schedules::OnDevice,
    scope::Part,
    talk::{Halt, Talk, UNSAVED},
    worker::{Outcome, Settling},
};

/// Seberapa sering jawaban orangnya dan penghentiannya diperiksa.
const LOOK_AGAIN: Duration = Duration::from_millis(200);
const MINUTE_MS: i64 = 60_000;
/// Pekerjaannya berhenti pada panggilan ketiga yang sama persis, penolakan kedua, atau jawaban rusak kedua berturut-turut.
const TRIES: usize = 2;

const LIMIT: &str = "CONNECTOR_LIMIT";
/// Dua panggilan ditolak, oleh aturannya atau oleh orangnya.
const DENIED: &str = "CONNECTOR_DENIED";
const STALLED: &str = "CONNECTOR_STALLED";
const UNREADABLE: &str = "CONNECTOR_UNREADABLE";
const UNANSWERED: &str = "CONNECTOR_UNANSWERED";
/// Alatnya berjalan, tetapi melaporkan kegagalan.
const TOOL_FAILED: &str = "CONNECTOR_TOOL_FAILED";

#[derive(Debug, Clone, Copy)]
pub struct MissionRequest<'a> {
    pub project_id: &'a str,
    pub agent_id: &'a str,
    pub connector_ids: &'a [String],
    pub goal: &'a str,
    pub brain: &'a Brain,
    pub calls: u8,
    pub minutes: u8,
}

/// Yang ditampilkan sebelum sebuah pekerjaan disetujui. Belum ada yang berubah atau dikirim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionPreview {
    mission: Mission,
    pub limits: Limits,
    /// Alat yang bisa dipilih modelnya.
    pub kit: Kit,
    /// Isi putaran pertama. Putaran berikutnya juga berisi jawaban connectornya.
    pub system: String,
    pub prompt: String,
    run_id: String,
    project_id: String,
    agent_id: String,
    brain: Brain,
    epoch: i64,
}

impl MissionPreview {
    /// Tujuan, connector, model, alamat, dan batas yang disetujui.
    pub const fn mission(&self) -> &Mission {
        &self.mission
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// Yang dibuktikan orangnya. Satu bukti untuk memakai connectornya dan, bila modelnya di cloud, untuk mengirim
    /// jawaban connector ke alamat yang tampil.
    pub fn act(&self) -> Act {
        Act::on(Purpose::AutomationRun, &*self.run_id)
    }
}

/// Yang dibuktikan orangnya untuk satu panggilan yang ditanyakan.
pub fn call_act(call_id: &str) -> Act {
    Act::on(Purpose::ExternalSend, call_id)
}

impl AppService {
    /// Menyiapkan persetujuannya. Tidak menghubungi connector atau modelnya.
    pub fn preview_mission(&self, request: &MissionRequest<'_>) -> Result<MissionPreview, AppError> {
        if self.is_called_off() {
            return Err(StoreError::from(Barred::Stopped).into());
        }
        let epoch = self.last_call();
        if matches!(request.brain, Brain::Away { .. }) {
            self.must_offer(Part::Cloud)?;
        }
        let found = self.change_now(Ability::Automate, "connector.preview", |workspace, by| {
            let agent = workspace.agents()?.into_iter().find(|agent| agent.id == request.agent_id);
            let agent = agent.filter(|agent| agent.is_active).ok_or(StoreError::Missing)?;
            Ok((self.chosen(workspace, request.brain, by.now_ms)?, agent.name, workspace.connectors()?))
        })?;
        let (chosen, agent, connectors) = found;
        let chosen = chosen.ok_or(AppError::NoModel)?;
        let mut doors = Vec::new();
        for id in request.connector_ids.iter().take(DOORS_PER_MISSION + 1) {
            let connector = connectors.iter().find(|connector| connector.id == *id);
            let connector = connector.ok_or(StoreError::Missing)?;
            if !connector.is_ready() {
                return Err(StoreError::from(Barred::ToolOff).into());
            }
            doors.push(connector.door());
        }
        let mission = Mission {
            goal: request.goal.trim().to_owned(),
            doors,
            model: chosen.model.clone(),
            host: chosen.host.clone(),
            calls: request.calls,
            minutes: request.minutes,
        };
        mission.check()?;
        let kit = kit_of(&mission, &connectors);
        let run_id = new_id();
        let limits = limits_of(&chosen);
        let scene = Scene {
            run_id: &run_id,
            agent: &agent,
            mission: &mission,
            kit: &kit,
            output_tokens: limits.output_tokens,
        };
        let first = State::default().request(&scene, Room::ALL[0]);
        Ok(MissionPreview {
            limits,
            system: first.system,
            prompt: first.prompt,
            kit,
            run_id,
            project_id: request.project_id.into(),
            agent_id: request.agent_id.into(),
            brain: request.brain.clone(),
            epoch,
            mission,
        })
    }

    /// Memulai pekerjaan yang tampil di `preview`. `proof` harus untuk [`MissionPreview::act`]. Pratinjau yang sama hanya
    /// menghasilkan satu pekerjaan. Mengembalikan ID tugasnya.
    pub fn start_mission(&self, preview: &MissionPreview, proof: Confirmation) -> Result<String, AppError> {
        self.confirmed(&proof, preview.act())?;
        if matches!(preview.brain, Brain::Away { .. }) {
            self.must_offer(Part::Cloud)?;
        }
        let task_id = self.change_now(Ability::Automate, "connector.start", |workspace, by| {
            if self.is_called_off_since(preview.epoch) {
                return Err(Barred::Stopped.into());
            }
            let mission = &preview.mission;
            let chosen = self.chosen(workspace, &preview.brain, by.now_ms)?;
            let is_same = |chosen: &Chosen| chosen.model == mission.model && chosen.host == mission.host;
            let chosen = chosen.filter(is_same).ok_or(EgressRefusal::ConnectionChanged)?;
            let (limits, digest) = (limits_of(&chosen), mission.digest().to_string());
            let how = match &chosen.how {
                ChosenHow::Here(OnDevice::Model(profile, _)) => {
                    How::Local { profile_id: &profile.id, profile_version: profile.version, limits }
                }
                ChosenHow::Here(OnDevice::Rules) | ChosenHow::Guest(_) => {
                    return Err(StoreError::InvalidState);
                }
                ChosenHow::Away { profile_id, profile_version } => How::Cloud {
                    run_id: &preview.run_id,
                    profile_id,
                    profile_version: *profile_version,
                    limits,
                    digest: &digest,
                },
            };
            let new = NewMission {
                project_id: &preview.project_id,
                agent_id: &preview.agent_id,
                mission,
                how,
                run_id: &preview.run_id,
                epoch: preview.epoch,
            };
            workspace.start_mission(by, &new, &stored(&proof))
        })?;
        self.wake.notify_one();
        self.wake_cloud.notify_one();
        Ok(task_id)
    }

    /// Mengizinkan satu panggilan yang ditanyakan. `proof` harus untuk [`call_act`].
    pub fn allow_call(&self, call_id: &str, proof: Confirmation) -> Result<(), AppError> {
        self.confirmed(&proof, call_act(call_id))?;
        self.change_now(Ability::Approve, "connector.allow", |workspace, by| {
            if self.is_called_off() {
                return Err(Barred::Stopped.into());
            }
            workspace.answer_mission_call(by, call_id, true, Some(&stored(&proof)))
        })
    }

    pub fn decline_call(&self, call_id: &str) -> Result<(), AppError> {
        self.change(Ability::Approve, "connector.decline", |workspace, by| {
            workspace.answer_mission_call(by, call_id, false, None)
        })
    }

    /// Yang dikirim ke modelnya di satu putaran, atau jawaban satu panggilan. Kosong sesudah masa simpannya.
    pub fn mission_text(&self, id: &str) -> Result<Option<String>, AppError> {
        self.settle();
        self.sessions.authorize(Need::Local)?;
        Ok(self.open().as_ref().ok_or(StoreError::Missing)?.workspace.mission_text(id)?)
    }

    /// Mengerjakannya sampai selesai, dihentikan, atau mencapai batasnya.
    pub(crate) async fn run_mission(
        &self,
        workspace_id: &str,
        job: &Job,
        mission: &MissionJob,
        stop: &Notify,
        on_change: &(dyn Fn() + Send + Sync),
    ) -> (Outcome, Option<Settling>) {
        let drive = Drive { app: self, workspace_id, job, mission, stop, on_change };
        let mut state = State::default();
        let end = match drive.meet(&mut state).await {
            Err(end) => end,
            Ok(()) => loop {
                if let Err(end) = drive.round(&mut state).await {
                    break end;
                }
            },
        };
        state.closed(end)
    }

    /// Orangnya menghentikan otomasi sesudah `epoch`. Aplikasi yang terkunci tidak termasuk.
    fn is_called_off_since(&self, epoch: i64) -> bool {
        self.is_called_off() || self.last_call() != epoch
    }
}

fn limits_of(chosen: &Chosen) -> Limits {
    Limits { model_calls: MISSION_ROUNDS, ..chosen.limits() }
}

/// Alat dari connector yang disetujui, menurut urutan di persetujuannya.
fn kit_of(mission: &Mission, connectors: &[Connector]) -> Kit {
    let mut items = Vec::new();
    for door in &mission.doors {
        let connector = connectors.iter().find(|connector| connector.id == door.id);
        for known in connector.iter().flat_map(|connector| &connector.tools) {
            items.push(Item { door: door.clone(), tool: known.tool.clone(), choice: known.choice });
        }
    }
    Kit::new(items)
}

// Pelaksana

/// Mengapa pekerjaannya berakhir.
enum End {
    Report(String),
    Stuck(String),
    Halt(Halt),
}

impl From<Halt> for End {
    fn from(halt: Halt) -> Self {
        Self::Halt(halt)
    }
}

const fn broke(code: &'static str) -> End {
    End::Halt(Halt::Broke(code))
}

/// Yang tetap selama satu pekerjaan.
struct Drive<'a> {
    app: &'a AppService,
    workspace_id: &'a str,
    job: &'a Job,
    mission: &'a MissionJob,
    stop: &'a Notify,
    on_change: &'a (dyn Fn() + Send + Sync),
}

/// Yang dilihat modelnya di satu putaran.
struct Scene<'a> {
    run_id: &'a str,
    agent: &'a str,
    mission: &'a Mission,
    kit: &'a Kit,
    output_tokens: i64,
}

/// Yang bertambah selama satu pekerjaan.
#[derive(Default)]
struct State {
    past: Vec<Past>,
    /// Sidik tiap panggilan, untuk mengenali yang berputar di tempat.
    tried: Vec<String>,
    rounds: i64,
    /// Panggilan yang lolos gerbang, sama dengan yang dihitung gerbangnya.
    sent: usize,
    refusals: usize,
    unreadable: usize,
    trouble: Option<TurnError>,
    waited_ms: i64,
    /// Cara bicara dengan tiap server.
    lines: HashMap<String, Era>,
}

impl State {
    fn request(&self, scene: &Scene<'_>, room: Room) -> Request {
        let Scene { run_id, agent, mission, kit, output_tokens } = *scene;
        let moment = Moment {
            agent,
            goal: &mission.goal,
            past: &self.past,
            calls_left: usize::from(mission.calls).saturating_sub(self.sent),
            rounds_left: MISSION_ROUNDS - self.rounds,
            trouble: self.trouble.as_ref(),
            mark: run_id,
            room,
        };
        Request {
            template: Template::General,
            system: briefing(&moment, &mission.doors),
            prompt: situation(&moment, kit),
            max_output_tokens: output_tokens,
            shape: Some(Shape { name: "connector", schema: turn_schema() }),
        }
    }

    /// Hasil pekerjaannya. Yang belum selesai tetap menyebut apa yang sudah terjadi.
    fn closed(&self, end: End) -> (Outcome, Option<Settling>) {
        let broken = |code| {
            if self.past.is_empty() {
                Outcome::Failed(code)
            } else {
                Outcome::Partial(code, format!("Yang sudah dicoba COSMUS:\n{}", log(&self.past)))
            }
        };
        let outcome = match end {
            End::Report(text) => Outcome::Text(format!("{text}\n\n{}", self.tally())),
            End::Stuck(reason) => {
                let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
                Outcome::Text(format!("{STUCK}: {reason}"))
            }
            End::Halt(Halt::Broke(code)) => broken(code),
            End::Halt(Halt::Late) => broken(LIMIT),
            End::Halt(Halt::Limited(retry_at_ms)) => Outcome::Limited(retry_at_ms),
            End::Halt(Halt::Cancelled) => Outcome::Cancelled,
            End::Halt(Halt::Unsettled(settling)) => return (Outcome::Failed(UNSAVED), Some(settling)),
        };
        (outcome, None)
    }

    /// Dihitung COSMUS, supaya pembacanya tidak bergantung pada pengakuan modelnya.
    fn tally(&self) -> String {
        let count = |is_meant: fn(&PastEnd) -> bool| self.past.iter().filter(|p| is_meant(&p.end)).count();
        let parts = [
            (count(|end| matches!(end, PastEnd::Heard(heard) if !heard.is_error)), "panggilan berhasil"),
            (
                count(|end| matches!(end, PastEnd::Heard(heard) if heard.is_error)),
                "dilaporkan gagal oleh servernya",
            ),
            (count(|end| matches!(end, PastEnd::Unsure)), "belum pasti hasilnya"),
            (count(|end| matches!(end, PastEnd::NotDone(_))), "tidak terjadi"),
            (count(|end| matches!(end, PastEnd::Refused(_))), "ditolak aturan COSMUS"),
            (count(|end| matches!(end, PastEnd::Declined)), "tidak diizinkan pengguna"),
        ];
        let parts: Vec<_> = parts
            .into_iter()
            .enumerate()
            .filter(|(index, (count, _))| *index == 0 || *count > 0)
            .map(|(_, (count, name))| format!("{count} {name}"))
            .collect();
        format!("Catatan COSMUS: {}.", parts.join(", "))
    }
}

/// Satu panggilan yang diminta modelnya, dan yang dicatat tentangnya.
struct Asked {
    door: Door,
    tool: String,
    arguments: serde_json::Value,
}

impl Asked {
    fn ended(self, end: PastEnd) -> Past {
        Past { connector: self.door.name, tool: self.tool, arguments: self.arguments, end }
    }
}

/// Akhir sebuah panggilan yang sudah dikirim.
enum Told {
    Heard {
        heard: Heard,
        code: Option<&'static str>,
    },
    /// Pasti tidak terjadi, dengan sebabnya untuk modelnya.
    NotDone(&'static str, &'static str),
    Unsure(&'static str),
    /// Tokennya ditolak, jadi alatnya belum berjalan.
    Closed,
    /// Sesi di servernya sudah berakhir, jadi alatnya belum berjalan.
    Forgotten,
}

impl Drive<'_> {
    /// Menyapa semua connectornya dan membaca ulang daftar alatnya. Alat yang berubah sejak disetujui menjadi mati.
    async fn meet(&self, state: &mut State) -> Result<(), End> {
        for door in &self.mission.mission.doors {
            self.may_go_on(state)?;
            let place = self.place(door)?;
            let met = async {
                let (era, token) = self.app.line_to(&place).await?;
                self.app.read_tools(&place, &era, token.as_ref()).await?;
                Ok::<_, AppError>(era)
            };
            let met = select! {
                biased;
                () = self.stop.notified() => return Err(Halt::Cancelled.into()),
                () = sleep(self.time_left(state)) => return Err(Halt::Late.into()),
                met = met => met,
            };
            let era = met.map_err(|error| self.lost(&place, error.code()))?;
            state.lines.insert(door.id.clone(), era);
        }
        Ok(())
    }

    /// Satu pertanyaan ke modelnya, lalu panggilan yang dipilihnya.
    async fn round(&self, state: &mut State) -> Result<(), End> {
        let kit = self.kit(state)?;
        let answer = self.consider(state, &kit).await?;
        state.rounds += 1;
        let turn = match kit.turn(&answer) {
            Ok(turn) => turn,
            Err(trouble) => {
                state.unreadable += 1;
                state.trouble = Some(trouble);
                return if state.unreadable < TRIES { Ok(()) } else { Err(broke(UNREADABLE)) };
            }
        };
        (state.unreadable, state.trouble) = (0, None);
        let calls = match turn {
            Turn::Done { report } => return Err(End::Report(report)),
            Turn::Stuck { reason } => return Err(End::Stuck(reason)),
            Turn::Calls { calls, .. } => calls,
        };
        for wanted in calls {
            self.may_go_on(state)?;
            if state.sent >= usize::from(self.mission.mission.calls) {
                return Err(broke(LIMIT));
            }
            if !self.make_call(state, wanted).await? {
                // Panggilan berikutnya disusun modelnya sebelum tahu yang ini tidak terjadi.
                break;
            }
        }
        Ok(())
    }

    /// Yang harus tetap benar di antara dua panggilan. Gerbangnya memeriksa lagi, dan ini mencegah isi connector dikirim
    /// ke model sesudah izinnya berakhir.
    fn may_go_on(&self, state: &State) -> Result<(), End> {
        if self.app.is_called_off_since(self.mission.epoch) {
            return Err(broke(Barred::Stopped.code()));
        }
        if self.app.desktop.session() != OsSession::Interactive {
            return Err(broke(Denied::DeviceLocked.code()));
        }
        if self.time_left(state).is_zero() { Err(broke(LIMIT)) } else { Ok(()) }
    }

    fn kit(&self, state: &State) -> Result<Kit, End> {
        self.may_go_on(state)?;
        if state.rounds >= MISSION_ROUNDS {
            return Err(broke(LIMIT));
        }
        let mission = &self.mission.mission;
        let connectors = self.app.within(self.workspace_id, |open, _| open.workspace.connectors());
        let connectors = connectors.map_err(|_| broke(UNSAVED))?;
        for door in &mission.doors {
            let known = connectors.iter().find(|connector| connector.id == door.id);
            let known = known.ok_or(broke(Barred::ConnectorOff.code()))?;
            if known.door() != *door {
                return Err(broke(Barred::ConnectorChanged.code()));
            }
        }
        let kit = kit_of(mission, &connectors);
        if kit.is_empty() { Err(broke(Barred::ToolOff.code())) } else { Ok(kit) }
    }

    /// Menunggu jawaban orangnya tidak mengurangi waktu kerjanya, dan tidak memperpanjang batas terpanjangnya.
    fn time_left(&self, state: &State) -> Duration {
        let since = self.app.now_ms() - self.mission.approved_at_ms;
        let working = i64::from(self.mission.mission.minutes) * MINUTE_MS - (since - state.waited_ms);
        let whole = i64::from(*MISSION_MINUTES.end()) * MINUTE_MS - since;
        Duration::from_millis(u64::try_from(working.min(whole)).unwrap_or(0))
    }

    async fn consider(&self, state: &State, kit: &Kit) -> Result<String, End> {
        let limits = self.job.limits.ok_or(broke("INVALID_STATE"))?;
        let scene = Scene {
            run_id: &self.job.run_id,
            agent: &self.job.agent_name,
            mission: &self.mission.mission,
            kit,
            output_tokens: limits.output_tokens,
        };
        let requests = Room::ALL.map(|room| state.request(&scene, room)).into();
        let talk = Talk {
            app: self.app,
            workspace_id: self.workspace_id,
            job: self.job,
            stop: self.stop,
            host: self.mission.mission.host.as_deref(),
        };
        Ok(talk.ask(requests, self.time_left(state)).await?)
    }

    /// Satu panggilan dari penilaian sampai akhirnya tercatat. `true` bila jawabannya diterima dan tidak gagal.
    async fn make_call(&self, state: &mut State, wanted: Wanted) -> Result<bool, End> {
        let Wanted { item: Item { door, tool, .. }, arguments } = wanted;
        let asked = Asked { door, tool: tool.name, arguments };
        let same = same_call(&asked.door.id, &asked.tool, &asked.arguments).to_string();
        if state.tried.iter().filter(|tried| **tried == same).count() >= TRIES {
            return Err(broke(STALLED));
        }
        state.tried.push(same);

        let run_id = &self.job.run_id;
        let weight = self.app.within(self.workspace_id, |open, _| {
            let grant = open.workspace.tool_grant(&asked.door.id, &asked.tool)?;
            Ok(weigh_call(&grant, &open.workspace.heard_from(run_id)?)?)
        });
        let weight = match weight {
            Ok(weight) => Ok(weight),
            Err(StoreError::Barred(barred)) => Err(barred),
            Err(_) => return Err(broke(UNSAVED)),
        };
        let begin = match weight {
            Ok(Weight::Runs) => CallBegin::Runs,
            Ok(Weight::Asks) => CallBegin::Asks,
            Err(barred) => CallBegin::Refused(barred),
        };
        let asked_at = self.app.now_ms();
        let call = (&asked.door, asked.tool.as_str(), &asked.arguments);
        let added = self.noted(|workspace, now_ms| workspace.add_mission_call(run_id, call, begin, now_ms));
        let call_id = added?;
        if let Err(barred) = weight {
            return refuse(state, asked, barred);
        }
        if weight == Ok(Weight::Asks) && !self.is_allowed(state, &call_id, asked_at).await? {
            state.past.push(asked.ended(PastEnd::Declined));
            return refused(state);
        }
        self.may_go_on(state)?;

        // Jalurnya dibuka sebelum izinnya dipakai, supaya server yang tidak menjawab tidak menghabiskannya.
        let place = self.place(&asked.door)?;
        let (era, token) = match self.line(state, &place).await {
            Ok(line) => line,
            Err(error) => {
                let code = error.code();
                self.noted(|workspace, now_ms| {
                    workspace.end_mission_call(&call_id, ServiceEnd::Failed(code), now_ms)
                })?;
                state.past.push(asked.ended(PastEnd::NotDone("servernya tidak bisa dihubungi".into())));
                return if error == ServiceError::Unavailable {
                    Ok(false)
                } else {
                    Err(self.lost(&place, code))
                };
            }
        };
        let permit = match self.permit(&call_id) {
            Ok(permit) => permit,
            Err(barred) => {
                let end = ServiceEnd::Refused(barred);
                self.noted(|workspace, now_ms| workspace.end_mission_call(&call_id, end, now_ms))?;
                return refuse(state, asked, barred);
            }
        };
        state.sent += 1;
        (self.on_change)();
        // Seperti langkah lain: izin yang terpakai ditandai sebelum efeknya.
        self.app.keep_anchors().await;
        let told = match self.send(permit, &era, token.as_ref()).await {
            Ok(told) => told,
            Err(end) => {
                // Runnya yang menutup catatannya sebagai belum pasti.
                state.past.push(asked.ended(PastEnd::Unsure));
                return Err(end);
            }
        };
        let is_closed = matches!(told, Told::Closed);
        let is_done = self.record(state, &call_id, asked, told)?;
        if is_closed {
            let renewed = match &token {
                Some(refused) => self.app.token_for(&place, Some(refused)).await,
                None => Err(ServiceError::SignIn),
            };
            renewed.map_err(|error| self.lost(&place, error.code()))?;
        }
        Ok(is_done)
    }

    /// Mencatat akhirnya. Jalur yang ditutup servernya dibuka lagi di panggilan berikutnya.
    fn record(&self, state: &mut State, call_id: &str, asked: Asked, told: Told) -> Result<bool, End> {
        let end = match &told {
            Told::Heard { heard, code } => ServiceEnd::Done { reply: &heard.text, code: *code },
            Told::NotDone(code, _) => ServiceEnd::Failed(code),
            Told::Unsure(code) => ServiceEnd::Unsure(code),
            Told::Closed => ServiceEnd::Failed(ServiceError::SignIn.code()),
            Told::Forgotten => ServiceEnd::Failed(ServiceError::Unavailable.code()),
        };
        self.noted(|workspace, now_ms| workspace.end_mission_call(call_id, end, now_ms))?;
        let mut is_done = false;
        let end = match told {
            Told::Heard { heard, code } => {
                is_done = code.is_none();
                PastEnd::Heard(heard)
            }
            Told::NotDone(_, why) => PastEnd::NotDone(why.into()),
            Told::Unsure(_) => PastEnd::Unsure,
            Told::Closed | Told::Forgotten => {
                state.lines.remove(&asked.door.id);
                PastEnd::NotDone(
                    "sambungan ke servernya baru diperbarui, jadi ulangi panggilan yang sama".into(),
                )
            }
        };
        state.past.push(asked.ended(end));
        Ok(is_done)
    }

    fn place(&self, door: &Door) -> Result<Place, End> {
        let place = self.app.place_in(self.workspace_id, &door.id);
        place.map_err(|error| match error {
            StoreError::Missing => broke(Barred::ConnectorOff.code()),
            _ => broke(UNSAVED),
        })
    }

    async fn line(
        &self,
        state: &mut State,
        place: &Place,
    ) -> Result<(Era, Option<secrecy::SecretString>), ServiceError> {
        if let Some(era) = state.lines.get(&place.id) {
            return Ok((era.clone(), self.app.token_for(place, None).await?));
        }
        let (era, token) = self.app.line_to(place).await?;
        state.lines.insert(place.id.clone(), era.clone());
        Ok((era, token))
    }

    /// Connectornya tidak bisa dipakai lagi tanpa orangnya. Sebabnya juga tampil di halaman connectornya.
    fn lost(&self, place: &Place, code: &'static str) -> End {
        self.app.in_trouble(place, Some(code));
        broke(code)
    }

    /// Gerbangnya, dengan catatan yang dibaca ulang.
    fn permit(&self, call_id: &str) -> Result<CallPermit, Barred> {
        let now_ms = self.app.now_ms();
        let open = self.app.open();
        let open = open.as_ref().filter(|open| open.info.id == self.workspace_id);
        let workspace = &open.ok_or(Barred::SessionNotFresh)?.workspace;
        let case = workspace.call_case(call_id).map_err(|error| match error {
            StoreError::Barred(barred) => barred,
            _ => Barred::CallChanged,
        })?;
        authorize_call(case, &Gate { app: self.app, workspace, now_ms })
    }

    /// Mengirimnya satu kali. Penghentian selama menunggu tidak menarik kembali yang sudah dikirim.
    async fn send(
        &self,
        permit: CallPermit,
        era: &Era,
        token: Option<&secrecy::SecretString>,
    ) -> Result<Told, End> {
        let sending = self.app.services.call(permit, era, token);
        pin!(sending);
        loop {
            select! {
                biased;
                () = self.stop.notified() => return Err(Halt::Cancelled.into()),
                reply = &mut sending => return Ok(told(reply, era)),
                () = sleep(LOOK_AGAIN) => {
                    if self.app.is_called_off_since(self.mission.epoch) {
                        return Err(broke(Barred::Stopped.code()));
                    }
                }
            }
        }
    }

    /// Menunggu jawaban orangnya sejak `since`. `false` bila ia tidak mengizinkannya.
    async fn is_allowed(&self, state: &mut State, call_id: &str, since: i64) -> Result<bool, End> {
        loop {
            let status =
                self.app.within(self.workspace_id, |open, _| open.workspace.mission_call_status(call_id));
            let is_allowed = match status.map_err(|_| broke(UNSAVED))? {
                Some(CallStatus::Waiting) => None,
                Some(CallStatus::Allowed) => Some(true),
                Some(CallStatus::Declined) => Some(false),
                _ => return Err(Halt::Cancelled.into()),
            };
            if let Some(is_allowed) = is_allowed {
                state.waited_ms += self.app.now_ms() - since;
                return Ok(is_allowed);
            }
            let barred = if self.app.is_called_off_since(self.mission.epoch) {
                Some(Barred::Stopped)
            } else {
                (self.app.now_ms() - since > APPROVAL_MS).then_some(Barred::AnswerExpired)
            };
            if let Some(barred) = barred {
                let end = ServiceEnd::Refused(barred);
                self.noted(|workspace, now_ms| workspace.end_mission_call(call_id, end, now_ms))?;
                let is_unanswered = barred == Barred::AnswerExpired;
                return Err(broke(if is_unanswered { UNANSWERED } else { barred.code() }));
            }
            select! {
                biased;
                () = self.stop.notified() => return Err(Halt::Cancelled.into()),
                () = sleep(LOOK_AGAIN) => {}
            }
        }
    }

    /// Menulis ke catatan pekerjaannya dan menyusun ulang layarnya.
    fn noted<T>(&self, write: impl FnOnce(&Workspace, i64) -> Result<T, StoreError>) -> Result<T, End> {
        let written = self.app.within(self.workspace_id, |open, now_ms| {
            let written = write(&open.workspace, now_ms)?;
            let _ = self.app.refresh(open);
            Ok(written)
        });
        (self.on_change)();
        written.map_err(|_| broke(UNSAVED))
    }
}

/// Menolak panggilannya, atau mengakhiri pekerjaannya bila yang berubah bukan panggilannya.
fn refuse(state: &mut State, asked: Asked, barred: Barred) -> Result<bool, End> {
    match barred {
        Barred::ToolOff
        | Barred::ToolChanged
        | Barred::ToolForbidden
        | Barred::CallChanged
        | Barred::AnswerRequired
        | Barred::AlreadySent => {
            state.past.push(asked.ended(PastEnd::Refused(barred.to_string())));
            refused(state)
        }
        Barred::LimitReached => Err(broke(LIMIT)),
        barred => Err(broke(barred.code())),
    }
}

fn refused(state: &mut State) -> Result<bool, End> {
    state.refusals += 1;
    if state.refusals < TRIES { Ok(false) } else { Err(broke(DENIED)) }
}

/// Jawaban servernya menurut COSMUS. Yang meragukan dianggap mungkin sudah terjadi.
fn told(reply: Result<Reply, EgressError>, era: &Era) -> Told {
    let refused = ServiceError::Refused.code();
    let reply = match reply {
        Ok(reply) => reply,
        Err(EgressError::Uncertain | EgressError::TimedOut | EgressError::TooLarge) => {
            return Told::Unsure(ServiceError::Unavailable.code());
        }
        Err(error) => {
            return Told::NotDone(ServiceError::from(error).code(), "servernya tidak bisa dihubungi");
        }
    };
    let has_session = matches!(era, Era::Legacy { session: Some(_), .. });
    // Kalimat dari servernya hanya sampai ke modelnya sebagai bahan.
    let read = result(&reply.body).and_then(|found| heard(&found));
    match (reply.status, read) {
        (401, _) => Told::Closed,
        (404, _) if has_session => Told::Forgotten,
        (403, _) => Told::NotDone(refused, "akunnya tidak berhak memakai alat ini"),
        (429, _) => Told::NotDone("RATE_LIMITED", "servernya sedang membatasi jumlah permintaan"),
        (200..=299, Ok(heard)) => Told::Heard { code: heard.is_error.then_some(TOOL_FAILED), heard },
        (200..=499, Err(WireError::Refused { message, .. })) => {
            let heard = Heard { text: message, is_error: true, is_partial: false };
            Told::Heard { heard, code: Some(refused) }
        }
        (200..=299, Err(WireError::NeedsInput)) => Told::NotDone(
            ServiceError::Unsupported.code(),
            "alatnya meminta isian tambahan yang belum didukung",
        ),
        (300..=499, _) => Told::NotDone(refused, "servernya menolak permintaannya"),
        (200..=299, _) => Told::Unsure(ServiceError::Unsupported.code()),
        _ => Told::Unsure(ServiceError::Unavailable.code()),
    }
}

/// Sumber jawaban untuk gerbang, dibaca pada saat yang sama dengan pemakaian izinnya.
struct Gate<'a> {
    app: &'a AppService,
    workspace: &'a Workspace,
    now_ms: i64,
}

impl CallLive for Gate<'_> {
    fn now_ms(&self) -> i64 {
        self.now_ms
    }

    fn call(&self) -> Stop {
        Stop { is_engaged: self.app.is_called_off(), epoch: self.app.last_call() }
    }

    fn session(&self) -> Option<Session> {
        let status = self.app.sessions.status().ok()?;
        Some(Session { id: status.session_id?, is_fresh: status.state == SessionState::Online })
    }

    fn role_of(&self, principal_id: &str) -> Option<Role> {
        self.workspace.role_of(principal_id).ok().flatten().and_then(|role| Role::parse(&role))
    }

    fn consume(&self, scope: &CallScope) -> Result<(), Barred> {
        self.workspace.send_mission_call(scope, self.now_ms).map_err(|_| Barred::AnswerRequired)
    }
}
