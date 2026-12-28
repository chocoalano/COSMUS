//! Kendali AI: satu persetujuan untuk satu tujuan di satu aplikasi, lalu model memilih langkahnya dari yang terlihat. Yang
//! menilai tiap langkah adalah `cosmus_approval`, dan yang menjalankannya jalur yang sama dengan workflow. Aturannya di
//! `docs/06-security.md` bagian "Kendali AI".

use std::{
    pin::pin,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use cosmus_ai_gateway::{
    InferenceGateway, Request, Shape,
    cloud::{self, CloudError, Connection},
};
use cosmus_approval::{
    Action, ApprovedStep, Denied, EgressScope, Mandate, Manner, Spot, Standing, Step, Stop, Target, Weight,
    authorize_control, standing, weigh,
};
use cosmus_domain::{
    automation::{APPROVAL_MS, ActionKey, CONTROL_MINUTES, CONTROL_ROUNDS, ControlStatus, Purpose},
    crew::STUCK,
    new_id,
    work::{Ability, ExecutionKind, Template},
};
use cosmus_platform_bridge::{BridgeError, Desktop, OsSession, Outcome as Effect};
use cosmus_presence::Act;
use cosmus_sso_client::{Confirmation, Need};
use cosmus_storage_sqlite::{
    AppGrant, Begin, CallEnd, ControlEnd, ControlJob, EgressRefusal, Guest, How, Job, Limits, NewControl,
    StoreError, Usage, Workspace,
};
use cosmus_workflow_engine::{Moment, Past, PastEnd, Turn, View, log, situation, steering, turn_schema};
use tokio::{select, sync::Notify, time::sleep};

use crate::{
    AppError, AppService, Look,
    cloud::{connected, connection_of, host_of, must_allow_cloud},
    film::Recording,
    flows::{Holder, Room, Seen, grant_of, stored, undone, unseen},
    models::LocalModels,
    schedules::OnDevice,
    scope::Part,
    worker::{Outcome, Round, Settling, recorded},
};

/// Batas satu putaran cloud. Masukannya dihitung sebagai byte, seperti pengiriman lain.
const AWAY: Limits = Limits { input_tokens: 65_536, output_tokens: 2_048, model_calls: CONTROL_ROUNDS };
/// Tempat untuk teks yang sudah dibaca, dalam karakter. Yang berikutnya dicoba bila permintaannya tidak muat.
const ROOMS: [usize; 3] = [10_000, 3_000, 0];
/// Waktu untuk aplikasinya memperlihatkan akibat sebuah langkah.
const SHOWS_UP: Duration = Duration::from_millis(400);
/// Seberapa sering jawaban orangnya dan giliran kendali diperiksa.
/// Lama tempat sebuah langkah ditandai sebelum dikerjakan, bila orangnya memilih tenang.
pub const CALM: Duration = Duration::from_secs(2);
const LOOK_AGAIN: Duration = Duration::from_millis(200);
/// Seberapa sering layarnya dilihat lagi selama orangnya mengikuti petunjuk.
const FOLLOW: Duration = Duration::from_millis(1_500);
/// Layar yang tidak pernah diam, misalnya karena ada videonya, dianggap sudah berubah sesudah sekian kali dilihat.
const RESTLESS: usize = 4;
/// Menunggu langkah workflow yang sedang berjalan.
const TURN_MS: i64 = 60_000;
const MINUTE_MS: i64 = 60_000;
/// Sesinya berhenti pada percobaan ketiga yang sama di layar yang sama, penolakan kedua, atau jawaban rusak kedua
/// berturut-turut.
const TRIES: usize = 2;

pub(crate) const LIMIT: &str = "CONTROL_LIMIT";
const REFUSED: &str = "CONTROL_REFUSED";
const STALLED: &str = "CONTROL_STALLED";
const UNREADABLE: &str = "CONTROL_UNREADABLE";
const PERSON: &str = "CONTROL_PERSON_ACTIVE";
const UNANSWERED: &str = "CONTROL_UNANSWERED";
pub(crate) const UNSAVED: &str = "STORAGE_UNAVAILABLE";
/// Agen codingnya tertutup, diam, atau dicabut.
const GONE: &str = "CONTROL_AGENT_GONE";

/// Sebab berakhirnya sebuah sesi, untuk agen coding. Yang lain disebut dengan kodenya.
pub(crate) fn why(code: &str) -> Option<&'static str> {
    Some(match code {
        LIMIT => "batas langkah atau waktunya tercapai",
        REFUSED => "dua langkah ditolak",
        STALLED => "langkah yang sama dicoba berulang kali di layar yang sama",
        UNREADABLE => "jawaban agennya dua kali tidak bisa dipakai",
        PERSON => "orangnya memakai mouse atau papan ketik",
        UNANSWERED => "satu langkah tidak dijawab orangnya",
        GONE => "agennya tidak menjawab lagi atau sambungannya dicabut",
        _ => return None,
    })
}

/// Yang memilih langkahnya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Brain {
    /// Model di perangkat ini. Tanpa nama dipakai yang pertama.
    Here(Option<String>),
    /// Koneksi cloud dan versinya.
    Away { profile_id: String, profile_version: i64 },
    /// Agen coding yang meminta sesi ini.
    Guest { request_id: String },
}

#[derive(Debug, Clone, Copy)]
pub struct ControlRequest<'a> {
    pub project_id: &'a str,
    pub agent_id: &'a str,
    pub target_id: &'a str,
    pub goal: &'a str,
    pub brain: &'a Brain,
    pub manner: Manner,
    pub steps: u8,
    pub minutes: u8,
}

/// Yang ditampilkan sebelum sebuah sesi disetujui. Belum ada yang berubah.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlPreview {
    mandate: Mandate,
    pub limits: Limits,
    pub allowed: Vec<ActionKey>,
    pub recording: Recording,
    /// Isi putaran pertama, dari yang terlihat di jendelanya sekarang. Putaran berikutnya berisi yang terlihat saat itu.
    pub system: String,
    pub prompt: String,
    run_id: String,
    project_id: String,
    agent_id: String,
    brain: Brain,
    epoch: i64,
}

impl ControlPreview {
    /// Tujuan, aplikasi, model, alamat, dan batas yang disetujui.
    pub const fn mandate(&self) -> &Mandate {
        &self.mandate
    }

    pub fn run_id(&self) -> &str {
        &self.run_id
    }

    /// Yang dibuktikan orangnya. Satu bukti untuk mengendalikan aplikasinya dan, bila modelnya di cloud, untuk mengirim
    /// yang terlihat di jendelanya ke alamat yang tampil.
    pub fn act(&self) -> Act {
        Act::on(Purpose::AutomationRun, &*self.run_id)
    }
}

/// Aplikasi ini boleh dilihat, jadi AI bisa memilih langkahnya.
pub fn can_steer(target: &AppGrant) -> bool {
    let is_sight = |key: &ActionKey| matches!(key, ActionKey::Read | ActionKey::ScreenRead);
    target.is_enabled && target.allowed.iter().any(is_sight)
}

/// Yang dibuktikan orangnya untuk satu langkah yang ditanyakan.
pub fn control_act(step_id: &str) -> Act {
    Act::on(Purpose::ExternalSend, step_id)
}

/// Model yang sudah dipastikan ada, bersama nama dan alamat yang tampil di persetujuannya.
pub(crate) struct Chosen {
    pub(crate) how: ChosenHow,
    pub(crate) model: String,
    pub(crate) host: Option<String>,
}

pub(crate) enum ChosenHow {
    Here(OnDevice),
    Away {
        profile_id: String,
        profile_version: i64,
    },
    /// ID sambungannya. Nama yang diberikan orangnya menjadi nama modelnya.
    Guest(String),
}

impl Chosen {
    pub(crate) fn guest(guest: &Guest) -> Self {
        Self { how: ChosenHow::Guest(guest.id.clone()), model: guest.name.clone(), host: None }
    }

    fn guest_id(&self) -> Option<&str> {
        match &self.how {
            ChosenHow::Guest(id) => Some(id),
            _ => None,
        }
    }

    pub(crate) fn mandate(
        &self,
        grant: &AppGrant,
        goal: &str,
        manner: Manner,
        steps: u8,
        minutes: u8,
    ) -> Mandate {
        Mandate {
            goal: goal.trim().to_owned(),
            target: Target {
                id: grant.id.clone(),
                name: grant.name.clone(),
                app: grant.app.clone(),
                grant_version: grant.version,
            },
            model: self.model.clone(),
            host: self.host.clone(),
            guest: self.guest_id().map(Into::into),
            manner,
            is_recorded: false,
            steps,
            minutes,
        }
    }

    pub(crate) fn limits(&self) -> Limits {
        match &self.how {
            ChosenHow::Here(OnDevice::Model(_, limits)) => {
                Limits { output_tokens: limits.output_tokens.min(AWAY.output_tokens), ..*limits }
            }
            _ => AWAY,
        }
    }
}

impl AppService {
    /// Menyiapkan persetujuannya. Jendelanya dilihat satu kali, dan tidak ada yang dikirim atau dijalankan.
    pub async fn preview_control(&self, request: &ControlRequest<'_>) -> Result<ControlPreview, AppError> {
        const ACTION: &str = "control.preview";
        let stop = self.automation_stop();
        if stop.is_engaged {
            return Err(Denied::Stopped.into());
        }
        let grant = self.grant(Ability::Automate, ACTION, request.target_id)?;
        if !grant.is_enabled {
            return Err(Denied::TargetDisabled.into());
        }
        self.must_offer_brain(request.brain)?;
        let (chosen, agent) = self.change_now(Ability::Automate, ACTION, |workspace, by| {
            let agent = workspace.agents()?.into_iter().find(|agent| agent.id == request.agent_id);
            let agent = agent.filter(|agent| agent.is_active).ok_or(StoreError::Missing)?;
            Ok((self.chosen(workspace, request.brain, by.now_ms)?, agent.name))
        })?;
        let chosen = chosen.ok_or(AppError::NoModel)?;
        let ControlRequest { goal, manner, steps, minutes, .. } = *request;
        let mut mandate = chosen.mandate(&grant, goal, manner, steps, minutes);
        mandate.check()?;
        let recording = self.recording(&grant)?;
        mandate.is_recorded = recording == Recording::On;
        let sees = usable(&grant);
        let allowed = picks(&sees, mandate.manner);
        let view = self.view(&mandate.target, &sees, &allowed).await?;
        let run_id = new_id();
        let limits = chosen.limits();
        let scene = Scene {
            run_id: &run_id,
            agent: &agent,
            mandate: &mandate,
            allowed: &allowed,
            view: &view,
            output_tokens: limits.output_tokens,
        };
        let first = State::default().request(&scene, ROOMS[0]);
        let system = if mandate.guest.is_some() { Self::told_to_guest(&first.system) } else { first.system };
        Ok(ControlPreview {
            limits,
            system,
            prompt: first.prompt,
            allowed,
            run_id,
            project_id: request.project_id.into(),
            agent_id: request.agent_id.into(),
            brain: request.brain.clone(),
            epoch: stop.epoch,
            mandate,
            recording,
        })
    }

    /// Memulai sesi yang tampil di `preview`. `proof` harus untuk [`ControlPreview::act`]. Pratinjau yang sama hanya
    /// menghasilkan satu sesi. Mengembalikan ID tugasnya.
    pub fn start_control(&self, preview: &ControlPreview, proof: Confirmation) -> Result<String, AppError> {
        self.confirmed(&proof, preview.act())?;
        self.must_offer_brain(&preview.brain)?;
        let task_id = self.change_now(Ability::Automate, "control.start", |workspace, by| {
            if self.automation_stop() != (Stop { is_engaged: false, epoch: preview.epoch }) {
                return Err(Denied::Stopped.into());
            }
            let chosen = self.chosen(workspace, &preview.brain, by.now_ms)?;
            let mandate = &preview.mandate;
            let is_same = |chosen: &Chosen| {
                chosen.model == mandate.model
                    && chosen.host == mandate.host
                    && chosen.guest_id() == mandate.guest.as_deref()
            };
            let chosen = chosen.filter(is_same).ok_or(EgressRefusal::ConnectionChanged)?;
            let (limits, digest, run_id) = (chosen.limits(), mandate.digest().to_string(), &preview.run_id);
            let how = match &chosen.how {
                ChosenHow::Here(OnDevice::Model(profile, _)) => How::Local {
                    profile_id: &profile.id,
                    profile_version: profile.version,
                    limits: Limits { model_calls: CONTROL_ROUNDS, ..limits },
                },
                ChosenHow::Here(OnDevice::Rules) => return Err(StoreError::InvalidState),
                ChosenHow::Away { profile_id, profile_version } => How::Cloud {
                    run_id,
                    profile_id,
                    profile_version: *profile_version,
                    limits,
                    digest: &digest,
                },
                ChosenHow::Guest(_) => How::Guest,
            };
            let new = NewControl {
                project_id: &preview.project_id,
                agent_id: &preview.agent_id,
                mandate,
                how,
                run_id,
                epoch: preview.epoch,
            };
            let task_id = workspace.start_control(by, &new, &stored(&proof))?;
            // Agen yang pergi tepat sebelum ini membuat sesinya berakhir tanpa membaca apa pun.
            if let Brain::Guest { request_id } = &preview.brain {
                self.lobby().begin(request_id, run_id, by.now_ms);
            }
            Ok(task_id)
        })?;
        self.wake.notify_one();
        self.wake_guest.notify_one();
        self.wake_cloud.notify_one();
        Ok(task_id)
    }

    /// Mengizinkan satu langkah yang ditanyakan. `proof` harus untuk [`control_act`].
    pub fn allow_control(&self, step_id: &str, proof: Confirmation) -> Result<(), AppError> {
        self.confirmed(&proof, control_act(step_id))?;
        self.change_now(Ability::Approve, "control.allow", |workspace, by| {
            if self.automation_stop().is_engaged {
                return Err(Denied::Stopped.into());
            }
            workspace.answer_control(by, step_id, true, Some(&stored(&proof)))
        })
    }

    pub fn decline_control(&self, step_id: &str) -> Result<(), AppError> {
        self.change(Ability::Approve, "control.decline", |workspace, by| {
            workspace.answer_control(by, step_id, false, None)
        })
    }

    /// Yang dikirim ke modelnya di satu putaran, atau yang dibaca satu langkah. Kosong sesudah masa simpannya.
    pub fn control_text(&self, id: &str) -> Result<Option<String>, AppError> {
        self.settle();
        self.sessions.authorize(Need::Local)?;
        Ok(self.open().as_ref().ok_or(StoreError::Missing)?.workspace.control_text(id)?)
    }

    fn must_offer_brain(&self, brain: &Brain) -> Result<(), AppError> {
        match brain {
            Brain::Here(_) => Ok(()),
            Brain::Away { .. } => self.must_offer(Part::Cloud),
            Brain::Guest { .. } => self.must_offer(Part::Guests),
        }
    }

    /// `None` bila modelnya tidak ada di perangkat ini.
    pub(crate) fn chosen(
        &self,
        workspace: &Workspace,
        brain: &Brain,
        now_ms: i64,
    ) -> Result<Option<Chosen>, StoreError> {
        let (profile_id, profile_version) = match brain {
            Brain::Here(model_ref) => {
                let found = self.on_device(workspace, ExecutionKind::Model, model_ref.as_deref(), now_ms)?;
                let Some(OnDevice::Model(profile, limits)) = found else { return Ok(None) };
                let model = profile.title.clone();
                let how = ChosenHow::Here(OnDevice::Model(profile, limits));
                return Ok(Some(Chosen { how, model, host: None }));
            }
            Brain::Away { profile_id, profile_version } => (profile_id, *profile_version),
            Brain::Guest { request_id } => {
                let request = self.guest_request(request_id).ok_or(Denied::GuestRemoved)?;
                let guest = workspace.guest(&request.guest_id)?.ok_or(Denied::GuestRemoved)?;
                return Ok(Some(Chosen::guest(&guest)));
            }
        };
        must_allow_cloud(workspace)?;
        let known = workspace.profiles()?.into_iter().find(|profile| profile.id == *profile_id);
        let profile = known.filter(|profile| profile.version == profile_version);
        let profile = profile.ok_or(EgressRefusal::ConnectionChanged)?;
        let target = profile.cloud.ok_or(EgressRefusal::ConnectionChanged)?;
        let connection = connected(target, profile.model_ref);
        let host = host_of(&connection).map_err(|_| EgressRefusal::ConnectionChanged)?;
        // Batas yang sudah habis diketahui sebelum sesinya disetujui. Tiap putaran tetap diperiksa lagi.
        workspace.most_cost(profile_id, (0, AWAY.output_tokens), now_ms)?;
        let how = ChosenHow::Away { profile_id: profile_id.clone(), profile_version };
        Ok(Some(Chosen { how, model: connection.model_ref, host: Some(host) }))
    }

    /// Yang terlihat di aplikasinya. Kosong bila aplikasinya belum berjalan.
    async fn view(
        &self,
        target: &Target,
        sees: &[ActionKey],
        allowed: &[ActionKey],
    ) -> Result<View, AppError> {
        match self.look_at(&target.app, sees).await {
            Ok(Look { controls, marks }) => Ok(View::new(allowed, &controls, &marks)),
            Err(AppError::Store(StoreError::Denied(Denied::TargetMissing))) => {
                Ok(View::new(allowed, &[], &[]))
            }
            Err(error) => Err(error),
        }
    }
}

/// Aksi yang diizinkan untuk aplikasinya dan boleh dipakai di sesi kendali. Di browser model hanya membaca, karena
/// tiap perubahan di sebuah situs menunggu jawaban orangnya sendiri.
pub(crate) fn usable(grant: &AppGrant) -> Vec<ActionKey> {
    let offered = match standing(&grant.app, false) {
        Standing::Allowed => ActionKey::CONTROL,
        Standing::Browser => ActionKey::READING,
        Standing::Blocked => &[],
    };
    grant.allowed.iter().copied().filter(|key| offered.contains(key)).collect()
}

/// Yang bisa dipilih modelnya. Mode penunjuk tidak menjalankan apa pun, jadi cukup izin membacanya.
fn picks(sees: &[ActionKey], manner: Manner) -> Vec<ActionKey> {
    match manner {
        Manner::Acts => sees.to_vec(),
        Manner::Points => ActionKey::pointed(sees),
    }
}

// Pelaksana

/// Mengapa sesinya berakhir.
enum End {
    Report(String),
    Stuck(String),
    Broke(&'static str),
    Limited(Option<i64>),
    Cancelled,
    /// Pemakaian modelnya belum bisa ditulis.
    Unsettled(Settling),
}

/// Yang tetap selama satu sesi.
pub(crate) struct Drive<'a> {
    pub(crate) workspace_id: &'a str,
    pub(crate) job: &'a Job,
    pub(crate) control: &'a ControlJob,
    stop: &'a Notify,
    on_change: &'a (dyn Fn() + Send + Sync),
}

/// Yang dilihat modelnya di satu putaran.
struct Scene<'a> {
    run_id: &'a str,
    agent: &'a str,
    mandate: &'a Mandate,
    allowed: &'a [ActionKey],
    view: &'a View,
    output_tokens: i64,
}

/// Yang bertambah selama satu sesi.
#[derive(Default)]
struct State {
    past: Vec<Past>,
    /// Aksi dan layarnya, untuk mengenali yang berputar di tempat.
    tried: Vec<(Action, String)>,
    rounds: i64,
    /// Langkah yang lolos gerbang, sama dengan yang dihitung gerbangnya.
    started: usize,
    refusals: usize,
    unreadable: usize,
    trouble: Option<cosmus_workflow_engine::SuggestError>,
    waited_ms: i64,
}

impl State {
    /// Permintaan untuk satu putaran, dengan `room` karakter untuk teks yang sudah dibaca.
    fn request(&self, scene: &Scene<'_>, room: usize) -> Request {
        let Scene { run_id, agent, mandate, allowed, view, output_tokens } = *scene;
        let moment = Moment {
            agent,
            manner: mandate.manner,
            goal: &mandate.goal,
            app: &mandate.target.name,
            past: &self.past,
            steps_left: usize::from(mandate.steps).saturating_sub(self.started),
            rounds_left: CONTROL_ROUNDS - self.rounds,
            trouble: self.trouble,
            mark: run_id,
            room,
        };
        Request {
            template: Template::General,
            system: steering(&moment, &mandate.target, allowed),
            prompt: situation(&moment, view),
            max_output_tokens: output_tokens,
            shape: Some(Shape { name: "kendali", schema: turn_schema() }),
        }
    }

    /// Aksi yang sama di layar yang sama hanya dicoba dua kali.
    fn try_once(&mut self, action: &Action, view: &View) -> Result<(), End> {
        let screen = view.digest().to_string();
        let again = self.tried.iter().filter(|(tried, seen)| tried == action && *seen == screen).count();
        if again >= TRIES {
            return Err(End::Broke(STALLED));
        }
        self.tried.push((action.clone(), screen));
        Ok(())
    }

    /// Hasil sesinya. Yang belum selesai tetap menyebut apa yang sudah terjadi.
    fn closed(&self, end: End, app: &str) -> (Outcome, Option<Settling>) {
        let outcome = match end {
            End::Report(text) => Outcome::Text(format!("{text}\n\n{}", self.tally(app))),
            End::Stuck(reason) => {
                let reason = reason.split_whitespace().collect::<Vec<_>>().join(" ");
                Outcome::Text(format!("{STUCK}: {reason}"))
            }
            End::Broke(code) if self.past.is_empty() => Outcome::Failed(code),
            End::Broke(code) => {
                Outcome::Partial(code, format!("Yang sudah dicoba COSMUS di {app}:\n{}", log(&self.past)))
            }
            End::Limited(retry_at_ms) => Outcome::Limited(retry_at_ms),
            End::Cancelled => Outcome::Cancelled,
            End::Unsettled(settling) => return (Outcome::Failed(UNSAVED), Some(settling)),
        };
        (outcome, None)
    }

    /// Dihitung COSMUS, supaya pembacanya tidak bergantung pada pengakuan modelnya.
    fn tally(&self, app: &str) -> String {
        let count = |is_meant: fn(&PastEnd) -> bool| self.past.iter().filter(|p| is_meant(&p.end)).count();
        let parts = [
            (count(|end| matches!(end, PastEnd::Done | PastEnd::Heard(_))), "langkah berhasil"),
            (count(|end| matches!(end, PastEnd::Followed | PastEnd::Passed)), "langkah ditunjukkan"),
            (count(|end| matches!(end, PastEnd::Unproven)), "langkah belum terbukti hasilnya"),
            (count(|end| matches!(end, PastEnd::NotDone(_))), "langkah tidak terjadi"),
            (count(|end| matches!(end, PastEnd::Refused(_))), "langkah ditolak aturan COSMUS"),
            (count(|end| matches!(end, PastEnd::Declined)), "langkah tidak diizinkan pengguna"),
        ];
        let parts: Vec<_> = parts
            .into_iter()
            .enumerate()
            .filter(|(index, (count, _))| *index == 0 || *count > 0)
            .map(|(_, (count, name))| format!("{count} {name}"))
            .collect();
        format!("Catatan COSMUS: di {app}, {}.", parts.join(", "))
    }
}

impl AppService {
    /// Mengerjakan satu sesi sampai selesai, dihentikan, atau mencapai batasnya.
    pub(crate) async fn steer(
        &self,
        workspace_id: &str,
        job: &Job,
        control: &ControlJob,
        stop: &Notify,
        on_change: &(dyn Fn() + Send + Sync),
    ) -> (Outcome, Option<Settling>) {
        let drive = Drive { workspace_id, job, control, stop, on_change };
        let mut state = State::default();
        let end = match self.wait_for_turn(&drive).await {
            Err(end) => end,
            Ok(()) => {
                let work = async {
                    loop {
                        if let Err(end) = self.round(&drive, &mut state).await {
                            break end;
                        }
                    }
                };
                select! {
                    end = work => end,
                    () = self.film(&drive) => unreachable!("rekaman tidak mengakhiri sesinya"),
                }
            }
        };
        state.closed(end, &control.mandate.target.name)
    }

    /// Langkah workflow yang sudah berjalan diselesaikan dulu. Sesudah itu tidak ada workflow yang maju sampai sesi ini
    /// berakhir.
    async fn wait_for_turn(&self, drive: &Drive<'_>) -> Result<(), End> {
        let since = self.now_ms();
        loop {
            let others =
                self.within(drive.workspace_id, |open, _| open.workspace.other_hands(&drive.job.run_id));
            match others {
                Ok(0) => return Ok(()),
                Ok(_) if self.now_ms() - since <= TURN_MS => rest(drive, LOOK_AGAIN).await?,
                Ok(_) => return Err(End::Broke(Denied::RunActive.code())),
                Err(_) => return Err(End::Broke(UNSAVED)),
            }
        }
    }

    /// Satu kali melihat, bertanya, dan bertindak.
    async fn round(&self, drive: &Drive<'_>, state: &mut State) -> Result<(), End> {
        let mandate = &drive.control.mandate;
        let sees = self.may_steer(drive, state)?;
        let allowed = picks(&sees, mandate.manner);
        let view = select! {
            biased;
            () = drive.stop.notified() => return Err(End::Cancelled),
            view = self.view(&mandate.target, &sees, &allowed) => view.map_err(|error| End::Broke(error.code()))?,
        };
        let answer = self.think(drive, state, &allowed, &view).await?;
        state.rounds += 1;
        let turn = match view.turn(&allowed, &answer) {
            Ok(turn) => turn,
            Err(trouble) => {
                state.unreadable += 1;
                state.trouble = Some(trouble);
                return if state.unreadable < TRIES { Ok(()) } else { Err(End::Broke(UNREADABLE)) };
            }
        };
        (state.unreadable, state.trouble) = (0, None);
        let actions = match turn {
            Turn::Done { report } => return Err(End::Report(report)),
            Turn::Stuck { reason } => return Err(End::Stuck(reason)),
            Turn::Steps { actions, .. } => actions,
        };
        for action in actions {
            if state.started >= usize::from(mandate.steps) {
                return Err(End::Broke(LIMIT));
            }
            let is_done = match mandate.manner {
                Manner::Acts => self.take_step(drive, state, &view, action).await?,
                Manner::Points => self.show_step(drive, state, &sees, &view, action).await?,
            };
            if !is_done {
                // Langkah berikutnya disusun modelnya sebelum tahu yang ini tidak terjadi.
                break;
            }
        }
        Ok(())
    }

    /// Yang harus tetap benar di awal tiap putaran. Gerbangnya memeriksa lagi sebelum tiap langkah, dan ini mencegah
    /// layarnya dibaca atau dikirim sesudah izinnya berakhir.
    fn may_steer(&self, drive: &Drive<'_>, state: &State) -> Result<Vec<ActionKey>, End> {
        let ControlJob { mandate, epoch, .. } = drive.control;
        if self.automation_stop() != (Stop { is_engaged: false, epoch: *epoch }) {
            return Err(End::Broke(Denied::Stopped.code()));
        }
        if !self.is_attended() {
            return Err(End::Broke(Denied::DeviceLocked.code()));
        }
        if mandate.guest.is_some() && !self.lobby().is_here(&drive.job.run_id, self.now_ms()) {
            return Err(End::Broke(GONE));
        }
        if state.rounds >= CONTROL_ROUNDS || self.time_left(drive.control, state).is_zero() {
            return Err(End::Broke(LIMIT));
        }
        let grant = self.within(drive.workspace_id, |open, _| grant_of(&open.workspace, &mandate.target.id));
        let grant = grant.map_err(|_| End::Broke(UNSAVED))?;
        if !grant.is_enabled {
            return Err(End::Broke(Denied::TargetDisabled.code()));
        }
        if grant.version != mandate.target.grant_version {
            return Err(End::Broke(Denied::TargetChanged.code()));
        }
        Ok(usable(&grant))
    }

    pub(crate) fn is_attended(&self) -> bool {
        self.desktop.session() == OsSession::Interactive
            && self.sessions.status().is_ok_and(|status| status.lock.is_none())
    }

    /// Menunggu jawaban orangnya tidak mengurangi waktu kerjanya, dan tidak memperpanjang batas terpanjangnya.
    fn time_left(&self, control: &ControlJob, state: &State) -> Duration {
        let since = self.now_ms() - control.approved_at_ms;
        let working = i64::from(control.mandate.minutes) * MINUTE_MS - (since - state.waited_ms);
        let whole = i64::from(*CONTROL_MINUTES.end()) * MINUTE_MS - since;
        Duration::from_millis(u64::try_from(working.min(whole)).unwrap_or(0))
    }

    /// Satu jawaban model. Isinya dicatat sebelum dikirim, dan pemakaiannya sesudah dijawab.
    async fn think(
        &self,
        drive: &Drive<'_>,
        state: &State,
        allowed: &[ActionKey],
        view: &View,
    ) -> Result<String, End> {
        let job = drive.job;
        let is_guest = drive.control.mandate.guest.is_some();
        // Batas token hanya untuk model yang dipanggil COSMUS sendiri.
        let limits = if is_guest { AWAY } else { job.limits.ok_or(End::Broke("INVALID_STATE"))? };
        let scene = Scene {
            run_id: &job.run_id,
            agent: &job.agent_name,
            mandate: &drive.control.mandate,
            allowed,
            view,
            output_tokens: limits.output_tokens,
        };
        let request_of = |room| state.request(&scene, room);
        if is_guest {
            return self.ask_guest(drive, state, &request_of(ROOMS[0])).await;
        }
        let patience = self.time_left(drive.control, state);
        let (answer, settling) = match connection_of(job) {
            Some(connection) => self.ask_away(drive, &connection, limits, request_of, patience).await?,
            None => self.ask_here(drive, limits, request_of, patience).await?,
        };
        let settled = self.within(drive.workspace_id, |open, now_ms| {
            let (usage, id) = (settling.usage.as_ref(), settling.response_id.as_deref());
            open.workspace.settle_cloud_call(&settling.call, settling.end, usage, id, now_ms)
        });
        if settled.is_err() {
            return Err(End::Unsettled(settling));
        }
        answer
    }

    /// Menyerahkan layarnya ke agen codingnya, lalu menunggu pilihannya. Dicatat dulu, seperti pengiriman ke model.
    async fn ask_guest(&self, drive: &Drive<'_>, state: &State, request: &Request) -> Result<String, End> {
        let run_id = &drive.job.run_id;
        let text = Self::told_to_guest(&shown(request));
        self.noted(drive, |workspace, now_ms| workspace.hand_over(run_id, &text, now_ms))?;
        self.lobby().show(run_id, text);
        loop {
            rest(drive, LOOK_AGAIN).await?;
            self.may_steer(drive, state)?;
            if let Some(turn) = self.lobby().take_turn(run_id) {
                return Ok(turn);
            }
        }
    }

    async fn ask_here(
        &self,
        drive: &Drive<'_>,
        limits: Limits,
        request_of: impl Fn(usize) -> Request,
        patience: Duration,
    ) -> Result<(Result<String, End>, Settling), End> {
        let model_ref = drive.job.model_ref.as_ref().ok_or(End::Broke("INVALID_STATE"))?;
        let gateway: &dyn InferenceGateway =
            if LocalModels::owns(model_ref) { &self.local } else { &*self.gateway };
        let known = gateway.models().into_iter().find(|model| model.model_ref == *model_ref);
        let model = known.ok_or(End::Broke("RUNTIME_UNAVAILABLE"))?;
        let mut fitting = None;
        for room in ROOMS {
            let request = request_of(room);
            let counted = select! {
                biased;
                () = drive.stop.notified() => return Err(End::Cancelled),
                counted = gateway.count_tokens(model_ref, &request) => counted,
            };
            if counted.map_err(|error| End::Broke(error.code()))? <= limits.input_tokens {
                fitting = Some(request);
                break;
            }
        }
        let request = fitting.ok_or(End::Broke("INPUT_TOO_LONG"))?;
        let sent = self.within(drive.workspace_id, |open, now_ms| {
            open.workspace.send_control_round(&drive.job.run_id, &model.scope, &shown(&request), now_ms)
        });
        let call = sent.map_err(|_| End::Broke(UNSAVED))?;
        let (answer, end, usage) = select! {
            biased;
            () = drive.stop.notified() => (Err(End::Cancelled), CallEnd::Cancelled, None),
            () = sleep(patience) => (Err(End::Broke(LIMIT)), CallEnd::Failed, None),
            answer = gateway.generate(model_ref, &request) => {
                let end = if answer.text.is_ok() { CallEnd::Completed } else { CallEnd::Failed };
                (answer.text.map_err(|error| End::Broke(error.code())), end, answer.usage)
            }
        };
        Ok((answer, settling(call, end, usage.map(recorded), None)))
    }

    async fn ask_away(
        &self,
        drive: &Drive<'_>,
        connection: &Connection,
        limits: Limits,
        request_of: impl Fn(usize) -> Request,
        patience: Duration,
    ) -> Result<(Result<String, End>, Settling), End> {
        // Alamatnya bagian dari yang disetujui.
        let host = host_of(connection).map_err(|error| End::Broke(error.code()))?;
        if drive.control.mandate.host != Some(host) {
            return Err(End::Broke("EGRESS_CHANGED"));
        }
        let secret_ref = drive.job.secret_ref.as_ref().ok_or(End::Broke("INVALID_STATE"))?;
        let mut requests = ROOMS.into_iter().map(request_of);
        let request = requests.find(|request| cloud::input_ceiling(request) <= limits.input_tokens);
        let request = request.ok_or(End::Broke("INPUT_TOO_LONG"))?;
        let input_ceiling = cloud::input_ceiling(&request);
        let parcel = cloud::parcel(connection, &request);
        let parcel = parcel.map_err(|error| End::Broke(CloudError::from(error).code()))?;
        let key = self.provider_key(secret_ref).map_err(|error| End::Broke(error.code()))?;
        let scope = EgressScope { run_id: drive.job.run_id.clone(), digest: parcel.digest() };
        let text = shown(&request);
        let permitted = self.permit(drive.workspace_id, scope, input_ceiling, Some(Round::Control(&text)));
        let (permit, call) = permitted.map_err(End::Broke)?;
        self.keep_anchors().await;
        let (answer, end, usage, response_id) = select! {
            biased;
            () = drive.stop.notified() => (Err(End::Cancelled), CallEnd::Cancelled, None, None),
            () = sleep(patience) => (Err(End::Broke(LIMIT)), CallEnd::Failed, None, None),
            report = cloud::ask(&self.providers, permit, connection, &parcel, &key) => {
                let end = if report.result.is_ok() { CallEnd::Completed } else { CallEnd::Failed };
                let answer = report.result.map_err(|error| match error {
                    CloudError::RateLimited { wait_s } => {
                        let wait_ms = wait_s.and_then(|wait| i64::try_from(wait).ok()).map(|wait| wait * 1_000);
                        End::Limited(wait_ms.map(|wait| self.now_ms() + wait))
                    }
                    error => End::Broke(error.code()),
                });
                (answer, end, report.usage.map(recorded), report.response_id)
            }
        };
        Ok((answer, settling(call, end, usage, response_id)))
    }

    /// Satu langkah dari penilaian sampai akhirnya tercatat. `true` bila sudah dilakukan.
    async fn take_step(
        &self,
        drive: &Drive<'_>,
        state: &mut State,
        view: &View,
        action: Action,
    ) -> Result<bool, End> {
        state.try_once(&action, view)?;
        let target = drive.control.mandate.target.clone();
        let step = Step { target, action: action.clone(), wait_s: None, taken: None };
        let seen = self.find(&step).await;
        // Yang belum terlihat tetap lewat gerbang, supaya sebab yang tercatat adalah sebab yang sebenarnya.
        let weight = seen.element.as_ref().map_or(Ok(Weight::Runs), |element| weigh(&action, element));
        let begin = match weight {
            Ok(Weight::Runs) => Begin::Runs,
            Ok(Weight::Asks) => Begin::Asks,
            Err(denied) => Begin::Refused(denied),
        };
        let run_id = &drive.job.run_id;
        let asked_at = self.now_ms();
        let added =
            self.noted(drive, |workspace, now_ms| workspace.add_control_step(run_id, &step, begin, now_ms));
        let step_id = added?;
        if let Err(denied) = weight {
            return self.refuse(state, action, denied);
        }
        let (seen, asked_spot) = if weight == Ok(Weight::Asks) {
            let spot = seen.element.as_ref().and_then(|element| element.spot);
            if !self.is_allowed(drive, state, &step_id, asked_at).await? {
                state.past.push(Past { action, end: PastEnd::Declined });
                state.refusals += 1;
                return if state.refusals < TRIES { Ok(false) } else { Err(End::Broke(REFUSED)) };
            }
            self.point_first(drive, &step).await?;
            (self.find(&step).await, spot)
        } else if self.point_first(drive, &step).await? {
            // Selama tempatnya ditandai, layarnya bisa berubah. Gerbangnya menilai yang terlihat sesudahnya.
            (self.find(&step).await, None)
        } else {
            (seen, None)
        };
        let permit = match self.permit_control(drive, &step_id, seen, asked_spot) {
            Ok(permit) => permit,
            Err(denied) => {
                let end = ControlEnd::Refused(denied);
                self.noted(drive, |workspace, now_ms| workspace.end_control_step(&step_id, end, now_ms))?;
                return self.refuse(state, action, denied);
            }
        };
        state.started += 1;
        (drive.on_change)();
        // Seperti di workflow: persetujuan yang terpakai ditandai sebelum efeknya.
        self.keep_anchors().await;
        let (effect, is_cancelled) = self.carry_out_step(drive, &step_id, permit).await;
        let is_done = self.record_step(drive, state, &step_id, action, effect).await?;
        // Pembatalan yang datang tepat saat langkahnya selesai tetap mengakhiri sesinya.
        if is_cancelled { Err(End::Cancelled) } else { Ok(is_done) }
    }

    /// Menandai tempat sebuah langkah selama [`CALM`], supaya orangnya sempat melihat dan menghentikannya. `false` bila
    /// tidak ada jedanya: orangnya tidak memilih tenang, atau langkahnya hanya membaca.
    async fn point_first(&self, drive: &Drive<'_>, step: &Step) -> Result<bool, End> {
        let is_calm = self.device_settings().is_ok_and(|settings| settings.is_calm);
        if !is_calm || step.action.is_reading() {
            return Ok(false);
        }
        // Tandanya hilang sebelum langkahnya dinilai, supaya tidak menutupi tempat yang akan ditekan.
        let _marker = Marker(&*self.desktop);
        let (app, action) = (step.target.app.clone(), step.action.clone());
        let _ = self.on_desktop(move |desktop| desktop.point(&app, &action)).await;
        rest(drive, CALM).await?;
        Ok(true)
    }

    /// Mode penunjuk: menandai tempatnya di layar, lalu menunggu orangnya melakukannya. Selalu `false`, karena petunjuk
    /// berikutnya disusun dari layar yang baru. Tidak ada [`ApprovedStep`] di sini, dan gerbangnya menolak membuatnya.
    async fn show_step(
        &self,
        drive: &Drive<'_>,
        state: &mut State,
        sees: &[ActionKey],
        view: &View,
        action: Action,
    ) -> Result<bool, End> {
        state.try_once(&action, view)?;
        let target = drive.control.mandate.target.clone();
        let step = Step { target, action: action.clone(), wait_s: None, taken: None };
        let element = self.find(&step).await.element;
        let judged = match &element {
            Some(element) if element.is_secret => Err(Denied::SecretField),
            Some(element) if element.matches == 1 => weigh(&action, element).map(|_| ()),
            Some(element) if element.matches > 1 => Err(Denied::ElementAmbiguous),
            _ => Err(Denied::ElementMissing),
        };
        let run_id = &drive.job.run_id;
        let begin = judged.map_or_else(Begin::Refused, |()| Begin::Shows);
        let step_id =
            self.noted(drive, |workspace, now_ms| workspace.add_control_step(run_id, &step, begin, now_ms))?;
        if let Err(denied) = judged {
            return self.refuse(state, action, denied);
        }
        state.started += 1;
        let _marker = Marker(&*self.desktop);
        let (app, shown) = (step.target.app.clone(), action.clone());
        let pointed = self.on_desktop(move |desktop| desktop.point(&app, &shown)).await;
        let pointed = pointed.unwrap_or(Err(BridgeError::TargetUnavailable));
        // Tanda di layar hanya bantuan. Petunjuknya juga tertulis di panel dan di halaman sesinya.
        if let Err(error @ (BridgeError::Forbidden | BridgeError::AppChanged)) = pointed {
            let end = ControlEnd::Failed(undone(error));
            self.noted(drive, |workspace, now_ms| workspace.end_control_step(&step_id, end, now_ms))?;
            return Err(End::Broke(Denied::TargetChanged.code()));
        }
        let end = self.is_followed(drive, state, sees, view, &step_id).await;
        let (told, ended) = match end {
            Ok(true) => (PastEnd::Followed, ControlEnd::Done { read: None }),
            // Statusnya sudah ditulis saat orangnya minta lanjut.
            Ok(false) => {
                state.past.push(Past { action, end: PastEnd::Passed });
                return Ok(false);
            }
            Err(End::Broke(code)) => {
                let end = ControlEnd::Failed(code);
                self.noted(drive, |workspace, now_ms| workspace.end_control_step(&step_id, end, now_ms))?;
                return Err(End::Broke(code));
            }
            Err(end) => return Err(end),
        };
        self.noted(drive, |workspace, now_ms| workspace.end_control_step(&step_id, ended, now_ms))?;
        state.past.push(Past { action, end: told });
        Ok(false)
    }

    /// `true` bila layarnya berubah lalu diam, dan `false` bila orangnya minta lanjut.
    async fn is_followed(
        &self,
        drive: &Drive<'_>,
        state: &State,
        sees: &[ActionKey],
        view: &View,
        step_id: &str,
    ) -> Result<bool, End> {
        let (mut last, mut changes) = (view.digest(), 0);
        loop {
            rest(drive, FOLLOW).await?;
            let status =
                self.within(drive.workspace_id, |open, _| open.workspace.control_step_status(step_id));
            match status.map_err(|_| End::Broke(UNSAVED))? {
                Some(ControlStatus::Shown) => {}
                Some(ControlStatus::Unproven) => return Ok(false),
                _ => return Err(End::Cancelled),
            }
            self.may_steer(drive, state)?;
            // Jendela yang sebentar tidak terbaca, misalnya saat berganti, bukan akhir langkahnya.
            let allowed = picks(sees, Manner::Points);
            let Ok(now) = self.view(&drive.control.mandate.target, sees, &allowed).await else { continue };
            let now = now.digest();
            if now != last {
                changes += 1;
                last = now;
                if changes >= RESTLESS {
                    return Ok(true);
                }
            } else if changes > 0 {
                // Kembali ke layar semula berarti belum ada yang dilakukan.
                if last != view.digest() {
                    return Ok(true);
                }
                changes = 0;
            }
        }
    }

    /// Orangnya minta petunjuk berikutnya, walaupun layarnya tidak berubah.
    pub fn follow_control(&self, step_id: &str) -> Result<(), AppError> {
        self.change(Ability::Automate, "control.follow", |workspace, by| {
            workspace.follow_control(by, step_id)
        })
    }

    /// Menolak langkahnya, atau mengakhiri sesinya bila yang berubah bukan langkahnya.
    fn refuse(&self, state: &mut State, action: Action, denied: Denied) -> Result<bool, End> {
        let end = match denied {
            Denied::Prohibited | Denied::ProhibitedHere | Denied::ImpactUnknown | Denied::SecretField => {
                state.refusals += 1;
                PastEnd::Refused(denied.to_string())
            }
            Denied::ElementMissing
            | Denied::ElementAmbiguous
            | Denied::TargetMissing
            | Denied::TargetMoved
            | Denied::StepChanged
            | Denied::ApprovalRequired => PastEnd::NotDone(denied.to_string()),
            Denied::BudgetExceeded => return Err(End::Broke(LIMIT)),
            denied => return Err(End::Broke(denied.code())),
        };
        state.past.push(Past { action, end });
        if state.refusals < TRIES { Ok(false) } else { Err(End::Broke(REFUSED)) }
    }

    /// Menunggu jawaban orangnya sejak `since`. `false` bila ia tidak mengizinkannya.
    async fn is_allowed(
        &self,
        drive: &Drive<'_>,
        state: &mut State,
        step_id: &str,
        since: i64,
    ) -> Result<bool, End> {
        loop {
            let status =
                self.within(drive.workspace_id, |open, _| open.workspace.control_step_status(step_id));
            let is_allowed = match status.map_err(|_| End::Broke(UNSAVED))? {
                Some(ControlStatus::Waiting) => None,
                Some(ControlStatus::Allowed) => Some(true),
                Some(ControlStatus::Declined) => Some(false),
                _ => return Err(End::Cancelled),
            };
            if let Some(is_allowed) = is_allowed {
                state.waited_ms += self.now_ms() - since;
                return Ok(is_allowed);
            }
            let denied = if self.automation_stop().epoch != drive.control.epoch {
                Some(Denied::Stopped)
            } else {
                (self.now_ms() - since > APPROVAL_MS).then_some(Denied::ApprovalExpired)
            };
            if let Some(denied) = denied {
                let end = ControlEnd::Refused(denied);
                self.noted(drive, |workspace, now_ms| workspace.end_control_step(step_id, end, now_ms))?;
                let is_unanswered = denied == Denied::ApprovalExpired;
                return Err(End::Broke(if is_unanswered { UNANSWERED } else { denied.code() }));
            }
            rest(drive, LOOK_AGAIN).await?;
        }
    }

    /// Gerbang Kendali AI, dengan catatan yang dibaca ulang.
    fn permit_control(
        &self,
        drive: &Drive<'_>,
        step_id: &str,
        seen: Seen,
        asked_spot: Option<Spot>,
    ) -> Result<ApprovedStep, Denied> {
        let now_ms = self.now_ms();
        let open = self.open();
        let open = open.as_ref().filter(|open| open.info.id == drive.workspace_id);
        let workspace = &open.ok_or(Denied::SessionNotFresh)?.workspace;
        let case = workspace.control_case(step_id).map_err(|_| Denied::StepChanged)?;
        let run_id = &drive.job.run_id;
        let room = Room { app: self, workspace, run_id, seen, asked_spot, now_ms, holder: Holder::Control };
        authorize_control(case, &room)
    }

    /// Akhir langkahnya, dan apakah orangnya membatalkan sesinya selama langkah itu berjalan.
    async fn carry_out_step(&self, drive: &Drive<'_>, step_id: &str, permit: ApprovedStep) -> (Effect, bool) {
        let is_cancelled = AtomicBool::new(false);
        let is_allowed = || {
            let status =
                || self.within(drive.workspace_id, |open, _| open.workspace.control_step_status(step_id));
            !is_cancelled.load(Ordering::Acquire)
                && self.is_attended()
                && status().is_ok_and(|status| status == Some(ControlStatus::Dispatching))
        };
        let mut effect = pin!(self.carry_to_end(permit, drive.control.epoch, false, &is_allowed));
        loop {
            select! {
                effect = &mut effect => break (effect, is_cancelled.load(Ordering::Acquire)),
                () = drive.stop.notified() => is_cancelled.store(true, Ordering::Release),
            }
        }
    }

    /// Mencatat akhir langkahnya, lalu memberi aplikasinya waktu untuk memperlihatkan akibatnya.
    async fn record_step(
        &self,
        drive: &Drive<'_>,
        state: &mut State,
        step_id: &str,
        action: Action,
        effect: Effect,
    ) -> Result<bool, End> {
        if let Effect::NotDone(error) = effect {
            self.note_unreadable(error);
        }
        let (end, told) = match &effect {
            Effect::Read(text) => (ControlEnd::Done { read: Some(text) }, PastEnd::Heard(text.clone())),
            Effect::Verified => (ControlEnd::Done { read: None }, PastEnd::Done),
            Effect::Uncertain | Effect::Partial => (ControlEnd::Unproven, PastEnd::Unproven),
            Effect::NotDone(error) => {
                (ControlEnd::Failed(undone(*error)), PastEnd::NotDone(unseen_or(*error).to_string()))
            }
        };
        let is_done = !matches!(effect, Effect::NotDone(_));
        let is_quiet = matches!(effect, Effect::Read(_)) || !is_done;
        self.noted(drive, |workspace, now_ms| workspace.end_control_step(step_id, end, now_ms))?;
        state.past.push(Past { action, end: told });
        match effect {
            Effect::NotDone(BridgeError::PersonActive) => return Err(End::Broke(PERSON)),
            Effect::NotDone(BridgeError::Withdrawn) => {
                let is_stopped = self.automation_stop().epoch != drive.control.epoch;
                return Err(match (is_stopped, self.is_attended()) {
                    (true, _) => End::Broke(Denied::Stopped.code()),
                    (_, false) => End::Broke(Denied::DeviceLocked.code()),
                    _ => End::Cancelled,
                });
            }
            Effect::NotDone(BridgeError::Forbidden | BridgeError::AppChanged) => {
                return Err(End::Broke(Denied::TargetChanged.code()));
            }
            _ => {}
        }
        if !is_quiet {
            rest(drive, SHOWS_UP).await?;
        }
        Ok(is_done)
    }

    /// Menulis ke catatan sesinya dan menyusun ulang layarnya.
    fn noted<T>(
        &self,
        drive: &Drive<'_>,
        write: impl FnOnce(&Workspace, i64) -> Result<T, StoreError>,
    ) -> Result<T, End> {
        let written = self.within(drive.workspace_id, |open, now_ms| {
            let written = write(&open.workspace, now_ms)?;
            let _ = self.refresh(open);
            Ok(written)
        });
        (drive.on_change)();
        written.map_err(|_| End::Broke(UNSAVED))
    }
}

/// Tandanya selalu dihapus, apa pun akhir langkahnya.
struct Marker<'a>(&'a dyn Desktop);

impl Drop for Marker<'_> {
    fn drop(&mut self) {
        self.0.unpoint();
    }
}

fn unseen_or(error: BridgeError) -> Denied {
    match error {
        BridgeError::NotFound | BridgeError::NotWritable => Denied::ElementMissing,
        BridgeError::Ambiguous => Denied::ElementAmbiguous,
        BridgeError::SecretField => Denied::SecretField,
        BridgeError::Covered => Denied::TargetCovered,
        BridgeError::Moved => Denied::TargetMoved,
        BridgeError::Unproven => Denied::FieldUnproven,
        BridgeError::Occupied => Denied::FieldOccupied,
        BridgeError::Altered => Denied::TextAltered,
        BridgeError::Unsent => Denied::NotSent,
        BridgeError::PersonActive => Denied::PersonActive,
        BridgeError::Refused => Denied::ProhibitedHere,
        error => unseen(error),
    }
}

/// Menunggu sebentar, kecuali orangnya membatalkan sesinya.
async fn rest(drive: &Drive<'_>, time: Duration) -> Result<(), End> {
    select! {
        biased;
        () = drive.stop.notified() => Err(End::Cancelled),
        () = sleep(time) => Ok(()),
    }
}

/// Seluruh isi permintaan, seperti yang disimpan untuk dilihat orangnya.
fn shown(Request { system, prompt, .. }: &Request) -> String {
    format!("{system}\n\n{prompt}")
}

const fn settling(call: String, end: CallEnd, usage: Option<Usage>, response_id: Option<String>) -> Settling {
    Settling { call, end, usage, response_id }
}

#[cfg(test)]
mod tests {
    use cosmus_approval::{App, Signer};
    use cosmus_domain::automation::Platform;

    use super::*;

    /// T141 dan T145: izin menulis di sebuah browser tidak sampai ke model, dan aksi baru tidak ikut di mana pun.
    #[test]
    fn a_session_never_receives_more_than_reading_in_a_browser() {
        let sees = |id: &str| {
            let app = App { platform: Platform::MacOs, id: id.into(), signer: Signer::Apple };
            let allowed = standing(&app, false).grantable().to_vec();
            usable(&AppGrant {
                id: "tg".into(),
                name: "Aplikasi".into(),
                app,
                allowed,
                version: 1,
                is_enabled: true,
                reads_on_request: false,
            })
        };
        assert_eq!(sees("com.apple.Safari"), [ActionKey::Read, ActionKey::ScreenRead]);
        assert_eq!(sees("com.contoh.editor").len(), ActionKey::CONTROL.len());
        assert_eq!(sees("com.apple.Terminal"), []);
    }
}
