//! Agen coding: siapa yang tersambung, apa yang dimintanya, dan yang diserahkan kepadanya. Agennya hanya menggantikan
//! model di sesi Kendali AI, jadi tidak ada langkah yang dinilai atau dijalankan di sini. Aturannya di
//! `docs/06-security.md` bagian "Agen coding".
#![cfg_attr(not(unix), allow(dead_code, reason = "pintunya belum ada di sistem ini"))]

use std::{
    collections::HashMap,
    env::{current_exe, var_os},
    path::PathBuf,
    sync::{MutexGuard, PoisonError},
};

use cosmus_approval::{Denied, Manner};
use cosmus_domain::{
    automation::{APPROVAL_MS, ActionKey, USUAL_MINUTES, USUAL_STEPS},
    guest::{REST_MS, SILENT_MS},
    new_id,
    work::{Ability, Role},
};
use cosmus_guest_door::{Ask, PROGRAM, SOCKET};
use cosmus_sso_client::{Need, Refusal};
use cosmus_storage_sqlite::{AppGrant, Guest, StoreError};
use serde_json::json;

use crate::{
    AppError, AppService, Brain, ControlPreview, ControlRequest, Part, actor,
    control::{self, Chosen},
    worker::Outcome,
};

const LOCKED: &str = "COSMUS sedang terkunci. Minta orangnya membukanya, lalu coba lagi.";
const CLOSED: &str =
    "Belum ada ruang kerja yang terbuka di COSMUS. Minta orangnya membukanya, lalu coba lagi.";
const UNKNOWN: &str = "Sambungan ini tidak dikenal atau sudah dicabut di COSMUS. Orangnya bisa menghubungkan agen ini \
                       lagi di Pengaturan, bagian Agen coding.";
const FORBIDDEN: &str = "Akun yang masuk di COSMUS tidak boleh menjalankan otomasi.";
const STOPPED: &str = "Otomasi sedang dihentikan di COSMUS. Hanya orangnya yang bisa menjalankannya lagi.";
const BUSY: &str = "Sambungan ini sudah punya permintaan atau sesi. Lihat dengan session_status, atau akhiri dengan \
                    stop_session.";
const RESTING: &str = "Orangnya baru menolak permintaan dari sambungan ini. Tunggu 30 detik, dan pastikan ia memang menginginkannya.";
const NO_SESSION: &str = "Tidak ada sesi yang berjalan. Mulai dengan start_session.";
const EARLY: &str = "Layar berikutnya belum siap. Tunggu dengan session_status.";
const ASKED: &str =
    "Menunggu orangnya menyetujui sesi ini di COSMUS. Panggil session_status untuk menunggu lagi.";
const WORKING: &str = "COSMUS masih mengerjakannya, atau menunggu orangnya mengizinkan satu langkah. Panggil \
                       session_status untuk menunggu lagi.";
const DECLINED: &str = "Orangnya tidak menyetujui sesi ini. Jangan meminta lagi tanpa bertanya kepadanya.";
const UNANSWERED: &str = "Permintaannya tidak dijawab dalam lima menit, jadi sudah berakhir.";
const WITHDRAWN: &str = "Permintaannya ditarik.";
/// Mendahului aturan mainnya, karena agennya menjawab lewat alat dan bukan dengan teks.
const GUIDE: &str = "Sesi COSMUS sedang berjalan. Jawab dengan memanggil take_steps. Isiannya adalah objek JSON yang \
                     dijelaskan di bawah ini.";

/// Yang diminta sebuah agen coding. Belum ada yang dibaca atau berjalan sebelum orangnya menyetujuinya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestRequest {
    pub id: String,
    pub guest_id: String,
    /// Nama yang diberikan orangnya, bukan pengakuan agennya.
    pub guest: String,
    pub target_id: String,
    pub app: String,
    pub goal: String,
    pub steps: u8,
    pub minutes: u8,
    pub asked_at_ms: i64,
}

/// Isi bagian Agen coding di Pengaturan.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Guests {
    pub known: Vec<Guest>,
    /// ID yang sedang tersambung.
    pub here: Vec<String>,
    /// Yang menunggu jawaban, dari yang paling lama.
    pub requests: Vec<GuestRequest>,
    /// Kosong bila COSMUS tidak bisa menerima agen coding di sistem ini.
    pub door: Option<GuestDoor>,
}

/// Bahan perintah yang ditempel orangnya di agennya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GuestDoor {
    /// Kosong bila programnya tidak ada di samping aplikasinya, atau tempatnya hanya sementara.
    pub program: Option<PathBuf>,
    pub socket: PathBuf,
    /// Pintunya tidak bisa dibuka walaupun ada yang terhubung.
    pub is_stuck: bool,
}

impl GuestDoor {
    /// Bentuk `mcpServers`, yang dikenal hampir semua agen. Kosong tanpa programnya.
    pub fn config(&self, guest_id: &str) -> Option<String> {
        let server = json!({ "command": self.program.as_ref()?, "args": [self.socket, guest_id] });
        serde_json::to_string_pretty(&json!({ "mcpServers": { "cosmus": server } })).ok()
    }
}

/// Semua sambungan yang sedang terbuka. Hanya di memori, jadi permintaan dan sesinya berakhir bersama COSMUS.
#[derive(Default)]
pub(crate) struct Lobby {
    last: u64,
    seats: Vec<Seat>,
    /// Kapan permintaan sebuah sambungan terakhir ditolak.
    declined: HashMap<String, i64>,
    /// Banyaknya permintaan sejak COSMUS dibuka.
    asked: u64,
    pub(crate) is_stuck: bool,
}

struct Seat {
    number: u64,
    guest_id: String,
    heard_at_ms: i64,
    stage: Stage,
}

enum Stage {
    Idle,
    Asked(GuestRequest),
    Live {
        run_id: String,
        /// Layar terakhir, sampai agennya menjawab.
        shown: Option<String>,
        turn: Option<String>,
    },
    /// Kabar terakhirnya, tanpa isi aplikasi.
    Over(String),
}

/// Jawaban untuk satu panggilan alat.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Reply {
    Said(String),
    Refused(String),
    /// Menunggu orangnya, atau langkah yang sedang berjalan.
    Later,
}

impl From<&str> for Reply {
    fn from(why: &str) -> Self {
        Self::Refused(why.into())
    }
}

impl Lobby {
    pub(crate) fn sit(&mut self, guest_id: &str, now_ms: i64) -> u64 {
        self.last += 1;
        let guest_id = guest_id.to_owned();
        self.seats.push(Seat { number: self.last, guest_id, heard_at_ms: now_ms, stage: Stage::Idle });
        self.last
    }

    /// Agennya pergi. Mengembalikan sesi yang harus ikut berakhir.
    pub(crate) fn leave(&mut self, number: u64) -> Option<String> {
        let index = self.seats.iter().position(|seat| seat.number == number)?;
        match self.seats.swap_remove(index).stage {
            Stage::Live { run_id, .. } => Some(run_id),
            _ => None,
        }
    }

    fn seat(&mut self, number: u64) -> Option<&mut Seat> {
        self.seats.iter_mut().find(|seat| seat.number == number)
    }

    fn live(&mut self, run_id: &str) -> Option<&mut Seat> {
        let is_live =
            |seat: &&mut Seat| matches!(&seat.stage, Stage::Live { run_id: id, .. } if id == run_id);
        self.seats.iter_mut().find(is_live)
    }

    fn ask(&mut self, number: u64, request: GuestRequest) -> Result<(), &'static str> {
        let (guest_id, now_ms) = (&request.guest_id, request.asked_at_ms);
        let is_taken = |seat: &Seat| {
            seat.guest_id == *guest_id && matches!(seat.stage, Stage::Asked(_) | Stage::Live { .. })
        };
        if self.seats.iter().any(is_taken) {
            return Err(BUSY);
        }
        if self.declined.get(guest_id).is_some_and(|at_ms| now_ms - at_ms < REST_MS) {
            return Err(RESTING);
        }
        self.seat(number).ok_or(UNKNOWN)?.stage = Stage::Asked(request);
        self.asked += 1;
        Ok(())
    }

    fn requests(&self) -> Vec<GuestRequest> {
        let asked = self.seats.iter().filter_map(|seat| match &seat.stage {
            Stage::Asked(request) => Some(request.clone()),
            _ => None,
        });
        let mut asked: Vec<_> = asked.collect();
        asked.sort_by(|a, b| (a.asked_at_ms, &a.id).cmp(&(b.asked_at_ms, &b.id)));
        asked
    }

    fn asking(&mut self, request_id: &str) -> Option<&mut Seat> {
        let is_meant =
            |seat: &&mut Seat| matches!(&seat.stage, Stage::Asked(asked) if asked.id == request_id);
        self.seats.iter_mut().find(is_meant)
    }

    /// Permintaan yang tidak dijawab berakhir. `true` bila ada yang berubah.
    pub(crate) fn expire(&mut self, now_ms: i64) -> bool {
        let mut has_changed = false;
        for seat in &mut self.seats {
            if matches!(&seat.stage, Stage::Asked(request) if now_ms - request.asked_at_ms > APPROVAL_MS) {
                seat.stage = Stage::Over(UNANSWERED.into());
                has_changed = true;
            }
        }
        has_changed
    }

    /// `false` bila permintaannya sudah tidak ada.
    pub(crate) fn begin(&mut self, request_id: &str, run_id: &str, now_ms: i64) -> bool {
        let Some(seat) = self.asking(request_id) else { return false };
        seat.heard_at_ms = now_ms;
        seat.stage = Stage::Live { run_id: run_id.into(), shown: None, turn: None };
        true
    }

    /// Agennya masih tersambung dan tidak diam terlalu lama.
    pub(crate) fn is_here(&mut self, run_id: &str, now_ms: i64) -> bool {
        self.live(run_id).is_some_and(|seat| now_ms - seat.heard_at_ms <= SILENT_MS)
    }

    pub(crate) fn show(&mut self, run_id: &str, text: String) {
        if let Some(Seat { stage: Stage::Live { shown, turn, .. }, .. }) = self.live(run_id) {
            (*shown, *turn) = (Some(text), None);
        }
    }

    pub(crate) fn take_turn(&mut self, run_id: &str) -> Option<String> {
        match &mut self.live(run_id)?.stage {
            Stage::Live { turn, .. } => turn.take(),
            _ => None,
        }
    }

    /// Sesinya berakhir, dan agennya mendengar sebabnya.
    pub(crate) fn end(&mut self, run_id: &str, outcome: &Outcome) {
        if let Some(seat) = self.live(run_id) {
            seat.stage = Stage::Over(farewell(outcome));
        }
    }

    /// Yang ditunggu sebuah panggilan. `None` bila belum ada.
    pub(crate) fn progress(&mut self, number: u64) -> Option<Reply> {
        match &self.seat(number)?.stage {
            Stage::Idle => Some(NO_SESSION.into()),
            Stage::Asked(_) => None,
            Stage::Live { shown, .. } => shown.clone().map(Reply::Said),
            Stage::Over(text) => Some(Reply::Said(text.clone())),
        }
    }

    /// Dikatakan bila yang ditunggu belum ada sampai batas satu panggilan.
    pub(crate) fn still(&mut self, number: u64) -> Reply {
        let is_asked = self.seat(number).is_some_and(|seat| matches!(seat.stage, Stage::Asked(_)));
        Reply::Said(if is_asked { ASKED } else { WORKING }.into())
    }

    /// Sambungannya dicabut. Mengembalikan sesi yang harus ikut berakhir.
    fn remove(&mut self, guest_id: &str) -> Vec<String> {
        self.declined.remove(guest_id);
        let mut runs = Vec::new();
        for seat in self.seats.iter_mut().filter(|seat| seat.guest_id == guest_id) {
            if let Stage::Live { run_id, .. } = &seat.stage {
                runs.push(run_id.clone());
            } else {
                seat.stage = Stage::Over(UNKNOWN.into());
            }
        }
        runs
    }
}

/// Akhir sesi untuk agennya. Isi aplikasi tidak pernah disebut di sini, karena hanya yang tercatat yang diserahkan.
fn farewell(outcome: &Outcome) -> String {
    let why = match outcome {
        Outcome::Text(_) => {
            return "Sesinya selesai. Hasilnya menunggu tinjauan orangnya di COSMUS.".into();
        }
        Outcome::Cancelled => "dihentikan",
        Outcome::Limited(_) => "dibatasi",
        Outcome::Failed(code) | Outcome::Partial(code, _) => control::why(code).unwrap_or(code),
    };
    format!(
        "Sesinya berakhir: {why}. Yang sudah terjadi tercatat di COSMUS. Laporkan ini ke orangnya sebelum meminta sesi \
         baru."
    )
}

impl AppService {
    pub(crate) fn lobby(&self) -> MutexGuard<'_, Lobby> {
        self.lobby.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Yang tampil di halamannya.
    pub fn guests(&self) -> Result<Guests, AppError> {
        self.settle();
        self.sessions.authorize(Need::Local)?;
        let known = self.open().as_ref().ok_or(StoreError::Missing)?.workspace.guests()?;
        let mut lobby = self.lobby();
        lobby.expire(self.now_ms());
        let mut here: Vec<_> = lobby.seats.iter().map(|seat| seat.guest_id.clone()).collect();
        here.sort_unstable();
        here.dedup();
        let door = cfg!(unix).then(|| GuestDoor {
            program: program(),
            socket: self.data_dir.join(SOCKET),
            is_stuck: lobby.is_stuck,
        });
        Ok(Guests { known, here, requests: lobby.requests(), door })
    }

    /// Menghubungkan satu agen. Yang terhubung hanya bisa meminta. Mengembalikan ID untuk konfigurasinya.
    pub fn add_guest(&self, name: &str, request_key: &str) -> Result<String, AppError> {
        self.change_now(Ability::Automate, "guest.add", |workspace, by| {
            workspace.add_guest(by, name, request_key)
        })
    }

    /// Mencabut sambungannya. Permintaan dan sesinya ikut berakhir.
    pub fn remove_guest(&self, id: &str) -> Result<(), AppError> {
        self.change(Ability::Automate, "guest.remove", |workspace, by| workspace.remove_guest(by, id))?;
        let runs = self.lobby().remove(id);
        runs.iter().for_each(|run_id| self.stop_running(run_id));
        Ok(())
    }

    /// Persetujuan untuk satu permintaan. Tujuan, aplikasi, dan batasnya persis yang diminta agennya.
    pub async fn preview_guest(
        &self,
        request_id: &str,
        project_id: &str,
        agent_id: &str,
    ) -> Result<ControlPreview, AppError> {
        let request = self.guest_request(request_id).ok_or(Denied::GuestRemoved)?;
        let brain = Brain::Guest { request_id: request.id };
        let request = ControlRequest {
            project_id,
            agent_id,
            target_id: &request.target_id,
            goal: &request.goal,
            brain: &brain,
            manner: Manner::Acts,
            steps: request.steps,
            minutes: request.minutes,
        };
        self.preview_control(&request).await
    }

    pub fn decline_guest(&self, request_id: &str) -> Result<(), AppError> {
        let now_ms = self.now_ms();
        self.change(Ability::Automate, "guest.decline", |_, _| {
            let mut lobby = self.lobby();
            let seat = lobby.asking(request_id).ok_or(StoreError::Missing)?;
            seat.stage = Stage::Over(DECLINED.into());
            let guest_id = seat.guest_id.clone();
            lobby.declined.insert(guest_id, now_ms);
            Ok(())
        })
    }

    pub(crate) fn guest_request(&self, request_id: &str) -> Option<GuestRequest> {
        let mut lobby = self.lobby();
        lobby.expire(self.now_ms());
        match &lobby.asking(request_id)?.stage {
            Stage::Asked(request) => Some(request.clone()),
            _ => None,
        }
    }

    /// Permintaan yang menunggu sekarang, dan yang pernah datang sejak COSMUS dibuka.
    pub(crate) fn guests_asking(&self) -> (usize, u64) {
        let mut lobby = self.lobby();
        lobby.expire(self.now_ms());
        (lobby.requests().len(), lobby.asked)
    }

    /// Tulisan persis yang akan diterima agennya, untuk satu layar.
    pub(crate) fn told_to_guest(rules: &str) -> String {
        format!("{GUIDE}\n\n{rules}")
    }

    /// Yang diminta satu panggilan alat.
    pub(crate) fn guest_asks(&self, seat: u64, guest_id: &str, ask: Ask) -> Reply {
        let now_ms = self.now_ms();
        if let Some(seat) = self.lobby().seat(seat) {
            seat.heard_at_ms = now_ms;
        }
        match ask {
            Ask::ListApps {} => match self.guest_apps(guest_id) {
                Ok((_, apps)) => Reply::Said(listed(&apps)),
                Err(why) => why.into(),
            },
            Ask::StartSession { app, goal, steps, minutes } => {
                let limits = (steps.unwrap_or(USUAL_STEPS), minutes.unwrap_or(USUAL_MINUTES));
                match self.guest_starts(seat, guest_id, (&app, goal.trim()), limits, now_ms) {
                    Ok(()) => Reply::Later,
                    Err(why) => Reply::Refused(why),
                }
            }
            Ask::TakeSteps { turn } => {
                let mut lobby = self.lobby();
                match lobby.seat(seat).map(|seat| &mut seat.stage) {
                    Some(Stage::Live { shown, turn: taken, .. }) if shown.is_some() => {
                        (*shown, *taken) = (None, Some(turn.to_string()));
                        Reply::Later
                    }
                    Some(Stage::Live { .. }) => EARLY.into(),
                    _ => NO_SESSION.into(),
                }
            }
            Ask::SessionStatus {} => Reply::Later,
            Ask::SessionEvents { after } => {
                let run_id = match self.lobby().seat(seat).map(|seat| &seat.stage) {
                    Some(Stage::Live { run_id, .. }) => run_id.clone(),
                    _ => return NO_SESSION.into(),
                };
                self.guest_events(guest_id, &run_id, after).map_or_else(Into::into, Reply::Said)
            }
            Ask::StopSession {} => {
                let run_id = {
                    let mut lobby = self.lobby();
                    let Some(seat) = lobby.seat(seat) else { return UNKNOWN.into() };
                    match &mut seat.stage {
                        Stage::Live { run_id, shown, turn } => {
                            // Yang ditunggu sesudah ini hanya akhir sesinya.
                            (*shown, *turn) = (None, None);
                            run_id.clone()
                        }
                        Stage::Asked(_) => {
                            seat.stage = Stage::Over(WITHDRAWN.into());
                            return Reply::Said(WITHDRAWN.into());
                        }
                        Stage::Idle | Stage::Over(_) => return NO_SESSION.into(),
                    }
                };
                self.stop_running(&run_id);
                Reply::Later
            }
        }
    }

    fn guest_starts(
        &self,
        seat: u64,
        guest_id: &str,
        (app, goal): (&str, &str),
        (steps, minutes): (u8, u8),
        now_ms: i64,
    ) -> Result<(), String> {
        let (guest, apps) = self.guest_apps(guest_id)?;
        if self.automation_stop().is_engaged {
            return Err(STOPPED.into());
        }
        let wanted = app.trim().to_lowercase();
        let mut named = apps.iter().filter(|grant| grant.name.to_lowercase() == wanted);
        let (Some(grant), None) = (named.next(), named.next()) else {
            return Err(format!("Tidak ada satu aplikasi bernama itu yang diizinkan.\n\n{}", listed(&apps)));
        };
        let chosen = Chosen::guest(&guest);
        let mandate = chosen.mandate(grant, goal, Manner::Acts, steps, minutes);
        mandate.check().map_err(|error| error.to_string())?;
        let request = GuestRequest {
            id: new_id(),
            guest_id: guest.id,
            guest: guest.name,
            target_id: grant.id.clone(),
            app: grant.name.clone(),
            goal: mandate.goal,
            steps,
            minutes,
            asked_at_ms: now_ms,
        };
        let mut lobby = self.lobby();
        lobby.expire(now_ms);
        Ok(lobby.ask(seat, request)?)
    }

    /// Aplikasi yang bisa dipakai sebuah sesi. Hanya nama dan izinnya, dan hanya selama COSMUS terbuka.
    fn guest_apps(&self, guest_id: &str) -> Result<(Guest, Vec<AppGrant>), &'static str> {
        self.settle();
        let session = self.sessions.authorize(Need::Local).map_err(|refusal| match refusal {
            Refusal::Locked => LOCKED,
            _ => CLOSED,
        })?;
        let open = self.open();
        let workspace = &open.as_ref().ok_or(CLOSED)?.workspace;
        let guest = workspace.guest(guest_id).ok().flatten().ok_or(UNKNOWN)?;
        let role = workspace.role_of(actor(&session).principal_id).ok().flatten();
        if !role.and_then(|role| Role::parse(&role)).is_some_and(|role| role.can(Ability::Automate)) {
            return Err(FORBIDDEN);
        }
        let _ = workspace.saw_guest(guest_id, self.now_ms());
        let known = workspace.targets().map_err(|_| CLOSED)?.into_iter();
        let is_open = |grant: &AppGrant| grant.is_enabled && !control::usable(grant).is_empty();
        Ok((guest, known.filter(is_open).collect()))
    }

    /// Hanya bentuk langkahnya. Nama kontrol dan tulisannya tidak pernah ikut.
    fn guest_events(&self, guest_id: &str, run_id: &str, after: usize) -> Result<String, &'static str> {
        self.guest_apps(guest_id)?;
        let open = self.open();
        let run = open.as_ref().ok_or(CLOSED)?.workspace.control_run(run_id).ok().flatten().ok_or(CLOSED)?;
        let events: Vec<_> = run
            .steps
            .iter()
            .filter(|step| step.number > after)
            .map(|step| {
                json!({
                    "nomor": step.number,
                    "aksi": step.action.as_ref().map(|action| action.key().as_str()),
                    "keadaan": step.status.as_str(),
                    "sebab": step.code,
                    "waktu_ms": step.created_at_ms,
                })
            })
            .collect();
        Ok(json!({ "langkah": events }).to_string())
    }

    /// Ruang kerja yang pintunya harus terbuka sekarang.
    fn wants_door(&self) -> Option<String> {
        if !self.offers(Part::Guests) {
            return None;
        }
        let open = self.open();
        let open = open.as_ref()?;
        let has_guests = open.workspace.guests().is_ok_and(|guests| !guests.is_empty());
        has_guests.then(|| open.info.id.clone())
    }
}

/// Programnya di samping aplikasi yang sedang berjalan.
fn program() -> Option<PathBuf> {
    let beside = current_exe().ok()?.with_file_name(PROGRAM);
    // macOS menjalankan aplikasi yang belum dipindahkan dari unduhan di folder acak yang hilang sesudahnya. AppImage
    // selalu begitu.
    let is_lasting = !beside.components().any(|part| part.as_os_str() == "AppTranslocation")
        && var_os("APPIMAGE").is_none();
    (is_lasting && beside.is_file()).then_some(beside)
}

fn listed(apps: &[AppGrant]) -> String {
    if apps.is_empty() {
        return "Belum ada aplikasi yang diizinkan. Orangnya memilihnya di COSMUS, halaman Otomasi.".into();
    }
    let lines: Vec<_> = apps
        .iter()
        .map(|grant| {
            let only_reads = control::usable(grant).iter().all(|key| ActionKey::READING.contains(key));
            let what = if only_reads { "hanya dibaca" } else { "dibaca dan diubah" };
            format!("- {} ({what})", grant.name)
        })
        .collect();
    format!("Aplikasi yang diizinkan:\n{}", lines.join("\n"))
}

#[cfg(unix)]
mod door {
    use std::{sync::Arc, time::Duration};

    use cosmus_domain::guest::{DOORS_OPEN, MESSAGE_BYTES};
    use cosmus_guest_door::{Answer, Call, Door, Ear, Hello, Mouth, SOCKET};
    use tokio::{
        io::{AsyncRead, AsyncWrite},
        select,
        task::JoinSet,
        time::{interval, sleep, timeout},
    };

    use super::{Reply, UNKNOWN};
    use crate::{AppService, duties::Changed};

    const SECOND: Duration = Duration::from_secs(1);
    const GREETING: Duration = Duration::from_secs(5);
    /// Seberapa sering yang ditunggu sebuah panggilan diperiksa.
    const LOOK_AGAIN: Duration = Duration::from_millis(100);
    /// Lebih singkat dari batas waktu alat di agen mana pun yang dikenal, supaya jawabannya selalu sampai.
    const PATIENCE_MS: i64 = 45_000;
    const CALLS_WAITING: usize = 4;

    /// Meninggalkan kursinya saat dilepas, apa pun sebabnya.
    struct Seated<'a> {
        app: &'a AppService,
        number: u64,
    }

    impl Drop for Seated<'_> {
        fn drop(&mut self) {
            let run_id = self.app.lobby().leave(self.number);
            if let Some(run_id) = run_id {
                self.app.stop_running(&run_id);
            }
        }
    }

    impl AppService {
        /// Membuka pintunya selama ada ruang kerja yang terbuka dan agen yang terhubung.
        pub(crate) async fn keep_door(self: &Arc<Self>, on_change: &Changed, beat: impl Fn()) {
            let wanted = self.wants_door();
            let door = wanted.as_ref().map(|_| Door::open(&self.data_dir.join(SOCKET)));
            let is_stuck = matches!(door, Some(Err(_)));
            let was_stuck = std::mem::replace(&mut self.lobby().is_stuck, is_stuck);
            if is_stuck != was_stuck {
                on_change();
            }
            let Some(Ok(door)) = door else { return };
            let (mut seats, mut check) = (JoinSet::new(), interval(SECOND));
            loop {
                select! {
                    came = door.next(MESSAGE_BYTES), if seats.len() < DOORS_OPEN => match came {
                        Ok((ear, mouth)) => {
                            seats.spawn(self.clone().serve_guest(ear, mouth, on_change.clone()));
                        }
                        Err(_) => sleep(SECOND).await,
                    },
                    Some(_) = seats.join_next() => on_change(),
                    _ = check.tick() => {
                        beat();
                        if self.wants_door() != wanted {
                            return;
                        }
                        if self.lobby().expire(self.now_ms()) {
                            on_change();
                        }
                    }
                }
            }
        }

        /// Satu sambungan, sampai agennya pergi atau mengirim yang tidak dikenal.
        async fn serve_guest(
            self: Arc<Self>,
            mut ear: Ear<impl AsyncRead + Unpin>,
            mut mouth: Mouth<impl AsyncWrite + Unpin>,
            on_change: Changed,
        ) {
            let Ok(Ok(Some(Hello { guest }))) = timeout(GREETING, ear.hear()).await else { return };
            let is_known = {
                let open = self.open();
                open.as_ref().is_some_and(|open| matches!(open.workspace.guest(&guest), Ok(Some(_))))
            };
            if !is_known {
                if let Ok(Ok(Some(Call { id, .. }))) = timeout(GREETING, ear.hear()).await {
                    let _ = mouth.say(&Answer { id, text: UNKNOWN.into(), is_error: true }).await;
                }
                return;
            }
            let number = self.lobby().sit(&guest, self.now_ms());
            let _seated = Seated { app: &self, number };
            on_change();
            let mut waiting: Vec<(u64, i64)> = Vec::new();
            loop {
                let call = select! {
                    call = ear.hear::<Call>() => match call {
                        Ok(Some(call)) => Some(call),
                        _ => return,
                    },
                    () = sleep(LOOK_AGAIN), if !waiting.is_empty() => None,
                };
                let mut answers = Vec::new();
                if let Some(Call { id, what }) = call {
                    match self.guest_asks(number, &guest, what) {
                        Reply::Later if waiting.len() < CALLS_WAITING => waiting.push((id, self.now_ms())),
                        Reply::Later => answers.push((id, self.lobby().still(number))),
                        reply => answers.push((id, reply)),
                    }
                    on_change();
                }
                let now_ms = self.now_ms();
                self.lobby().expire(now_ms);
                waiting.retain(|(id, since)| {
                    let mut lobby = self.lobby();
                    let is_late = now_ms - since > PATIENCE_MS;
                    let reply = lobby.progress(number).or_else(|| is_late.then(|| lobby.still(number)));
                    let is_waiting = reply.is_none();
                    answers.extend(reply.map(|reply| (*id, reply)));
                    is_waiting
                });
                for (id, reply) in answers {
                    let (text, is_error) = match reply {
                        Reply::Said(text) => (text, false),
                        Reply::Refused(text) => (text, true),
                        Reply::Later => continue,
                    };
                    if mouth.say(&Answer { id, text, is_error }).await.is_err() {
                        return;
                    }
                }
            }
        }
    }
}
