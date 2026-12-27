//! Bot Telegram milik pengguna: token, pairing, perintah, dan laporan. Aturannya di `docs/06-security.md` bagian
//! "Notifikasi dan Telegram".
//!
//! Chat biasa hanya melapor, mengajukan run, dan menjawab run baca-saja bila pemiliknya menyalakan itu di desktop. Yang
//! boleh dilakukan chat yang mengelola tim ada di `team.rs`.

use std::{
    collections::{HashMap, VecDeque},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

use chrono::NaiveDate;
use cosmus_approval::{Denied, Digest, RelayGates, RelayPermit, RelayScope, authorize_relay};
use cosmus_domain::{
    SessionState,
    automation::{FlowStatus, Purpose, Risk, WorkflowState},
    new_id,
    telegram::{
        BlockReason, CODE_ATTEMPTS, CODE_MS, COMMAND_AGE_MS, COMMANDS_PER_MINUTE, ConnectionState, UpdateEnd,
    },
    work::{Ability, Role},
};
use cosmus_egress::{Ask, BotAnswer, BotToken, Button as Key, EgressError, Letter};
use cosmus_platform_bridge::OsSession;
use cosmus_presence::{Act, PROOF_LIFE};
use cosmus_sso_client::{Confirmation, LockReason, Need};
use cosmus_storage_sqlite::{
    Actor, BotLink, Button, ChatMessage, ChatPairing, EgressRefusal, Handled, Outgoing, ReportPolicy,
    SendEnd, StoreError, Workflow, Workspace,
};
use cosmus_telegram_bridge::{
    Bot, Command, Counts, Event, Misread, Refusal, Report, RunLine, Sender, TITLES_SHOWN, TaskLine, Team,
    Update, Why, answer, read_bot, read_sent, read_updates, reference, safe_title,
};
use secrecy::{ExposeSecret, SecretString};
use serde_json::Value;
use tokio::time::sleep;

use crate::{
    AppError, AppService, Open,
    flows::{active, plan_of, stored},
    inbox::local,
    orders::{Held, Unmet},
    scope::Part,
};

const SECOND_MS: i64 = 1_000;
const MINUTE_MS: i64 = 60 * SECOND_MS;
/// Lamanya satu `getUpdates` menunggu.
const POLL: Duration = Duration::from_secs(25);
const UPDATES_PER_POLL: u8 = 20;
/// Seberapa cepat `getUpdates` diputus setelah tidak boleh lagi.
const LOOK: Duration = Duration::from_millis(250);
/// Telegram menganjurkan paling banyak satu pesan per detik ke satu chat.
const PACE: Duration = Duration::from_secs(1);
const BACKOFF_MS: std::ops::RangeInclusive<i64> = 5 * SECOND_MS..=MINUTE_MS;
/// Konflik pertama bisa berasal dari `getUpdates` milik COSMUS sendiri yang belum ditutup Telegram.
const CONFLICT_WAIT_MS: i64 = 30 * SECOND_MS;
/// Jeda mencari ruang kerja yang melayani chat selama Keychain belum terbuka.
const RESUME_AGAIN_MS: i64 = 30 * SECOND_MS;
const CONFLICT_MEMORY_MS: i64 = 10 * MINUTE_MS;
const MESSAGES_SHOWN: usize = 10;
const RUNS_SHOWN: usize = 10;
const RUNS_READ: usize = 100;
const QUESTIONS_PER_ASK: usize = 3;
const CODE_CHARS: usize = 8;
/// Tanpa huruf dan angka yang mudah tertukar. Panjangnya 32, sehingga setiap byte acak terbagi rata.
const CODE_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum BotError {
    #[error("bentuk token bot tidak dikenal")]
    InvalidToken,
    #[error("Telegram menolak token ini")]
    Refused,
    #[error("jaringan dimatikan")]
    Offline,
    #[error("Telegram tidak bisa dihubungi")]
    Unreachable,
    #[error("Telegram meminta menunggu")]
    Busy,
    #[error("jawaban Telegram tidak dikenal")]
    Broken,
}

impl BotError {
    pub(crate) const fn code(self) -> &'static str {
        match self {
            Self::InvalidToken => "INVALID_INPUT",
            Self::Refused => "CREDENTIAL_REJECTED",
            Self::Offline => "NETWORK_DISABLED",
            Self::Unreachable => "PROVIDER_UNREACHABLE",
            Self::Busy => "RATE_LIMITED",
            Self::Broken => "PROVIDER_ERROR",
        }
    }
}

/// Yang tampil di Pengaturan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Telegram {
    pub bot: Option<BotLink>,
    pub pairing: Option<Pairing>,
    /// Yang terbaru lebih dulu.
    pub messages: Vec<ChatMessage>,
    pub reach: Reach,
    /// Izin yang ditunggu perintah dari chat, masing-masing satu kali.
    pub unmet: Vec<Unmet>,
}

/// Hasil terakhir membaca bot sejak ruang kerja ini dibuka.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reach {
    #[default]
    Untried,
    Connected,
    Unreachable,
}

/// Pairing yang sedang berjalan. Hanya ada di memori.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairing {
    pub code: String,
    /// Membuka chat dengan bot dan mengisi kodenya.
    pub link: String,
    pub expires_at_ms: i64,
    pub attempts_left: u8,
    /// Yang mengirim kode yang benar. Belum dilayani sampai pemiliknya mengonfirmasi.
    pub candidate: Option<Sender>,
}

impl Pairing {
    fn waits_for_code(&self, now_ms: i64) -> bool {
        self.candidate.is_none() && self.attempts_left > 0 && now_ms < self.expires_at_ms
    }
}

struct Challenge {
    shown: Pairing,
    connection_id: String,
    principal_id: String,
    started_at_ms: i64,
    proof: Confirmation,
}

/// Sambungan bot milik ruang kerja yang terbuka. Hilang bersama ruang kerjanya.
#[derive(Default)]
pub(crate) struct Line {
    challenge: Option<Challenge>,
    reach: Reach,
    listen_after_ms: i64,
    listen_failures: u32,
    send_after_ms: i64,
    /// Jawaban yang terlalu besar diminta lagi satu per satu.
    is_narrow: bool,
    conflict_at_ms: Option<i64>,
    /// Waktu perintah dalam satu menit terakhir.
    recent: VecDeque<i64>,
    is_flooded: bool,
    /// Perintah membaca yang belum bisa dikerjakan, menurut tugasnya.
    pub(crate) held: HashMap<String, Held>,
    summarized: Option<NaiveDate>,
}

impl Line {
    /// Menunggu lebih lama setiap kali gagal.
    fn retry_at(&mut self, now_ms: i64) -> i64 {
        let wait = BACKOFF_MS.start() << self.listen_failures.min(4);
        self.listen_failures += 1;
        now_ms + wait.min(*BACKOFF_MS.end())
    }

    /// Membuang pairing yang waktunya lewat, supaya kodenya tidak tampil terus. `true` bila ada yang dibuang.
    pub(crate) fn expire(&mut self, now_ms: i64) -> bool {
        self.challenge.take_if(|challenge| now_ms >= challenge.shown.expires_at_ms).is_some()
    }

    fn admits(&mut self, now_ms: i64) -> Admission {
        self.recent.retain(|at| now_ms - at < MINUTE_MS);
        if self.recent.len() < COMMANDS_PER_MINUTE {
            self.recent.push_back(now_ms);
            self.is_flooded = false;
            Admission::Served
        } else if std::mem::replace(&mut self.is_flooded, true) {
            Admission::Silent
        } else {
            Admission::Warned
        }
    }
}

#[derive(PartialEq, Eq)]
enum Admission {
    Served,
    Warned,
    /// Sudah diberi tahu, jadi tidak dijawab lagi.
    Silent,
}

impl Telegram {
    pub(crate) fn of(workspace: &Workspace, line: &Line) -> Result<Self, StoreError> {
        let bot = workspace.bot()?;
        let messages = if bot.is_some() { workspace.messages(MESSAGES_SHOWN)? } else { Vec::new() };
        let pairing = line.challenge.as_ref().map(|challenge| challenge.shown.clone());
        let mut unmet: Vec<Unmet> = Vec::new();
        // Tanpa chat yang mengelola tim, tidak ada perintah yang dilanjutkan sesudah diizinkan.
        let is_managed = bot.as_ref().and_then(|bot| bot.chat.as_ref()).is_some_and(|chat| chat.manages_team);
        for next in line.held.values().filter(|_| is_managed).filter_map(|held| held.unmet.as_ref()) {
            if !unmet.iter().any(|known| (known.needed, &known.app) == (next.needed, &next.app)) {
                unmet.push(next.clone());
            }
        }
        for draft in workspace.unoffered_drafts()?.into_iter().filter(|draft| is_managed && !draft.is_allowed)
        {
            let next = Unmet::to_send(draft);
            if !unmet.iter().any(|known| (known.needed, &known.app) == (next.needed, &next.app)) {
                unmet.push(next);
            }
        }
        unmet.sort_by(|a, b| a.app.cmp(&b.app));
        Ok(Self { bot, pairing, messages, reach: line.reach, unmet })
    }
}

// Bot

impl AppService {
    /// Menanyakan Telegram milik siapa token ini, menyimpannya ke vault, lalu mencatat botnya. Belum ada chat yang
    /// dilayani sesudahnya.
    pub async fn connect_bot(&self, token: &SecretString) -> Result<(), AppError> {
        const ACTION: &str = "telegram.connect";
        let text = SecretString::from(token.expose_secret().trim());
        let workspace_id = self.change_now(Ability::Connect, ACTION, |workspace, _| workspace.id())?;
        let token = BotToken::parse(text.expose_secret()).ok_or(BotError::InvalidToken)?;
        let bot = self.identify(&token).await?;
        self.change_line(Need::Fresh, ACTION, |open, by| {
            // Selama menunggu Telegram, ruang kerjanya bisa berganti.
            if open.info.id != workspace_id {
                return Err(StoreError::Missing);
            }
            self.attach(&open.workspace, by, &bot, &text)?;
            open.line = Line::default();
            Ok(())
        })?;
        self.wake_bot.notify_one();
        Ok(())
    }

    async fn identify(&self, token: &BotToken) -> Result<Bot, BotError> {
        let answered = self.bots.ask(token, &Ask::Me).await.map_err(|error| match error {
            EgressError::Offline => BotError::Offline,
            _ => BotError::Unreachable,
        })?;
        let result = answer(answered.status, &answered.body).map_err(|refusal| match refusal {
            Refusal::Token => BotError::Refused,
            Refusal::Busy { .. } => BotError::Busy,
            Refusal::Conflict | Refusal::Rejected | Refusal::Broken => BotError::Broken,
        })?;
        read_bot(&result).filter(|bot| bot.id == token.id()).ok_or(BotError::Broken)
    }

    /// Ikatan di registry lebih dulu, lalu tokennya, baru catatannya. Yang gagal di tengah tidak meninggalkan token.
    fn attach(
        &self,
        workspace: &Workspace,
        by: &Actor<'_>,
        bot: &Bot,
        token: &SecretString,
    ) -> Result<(), StoreError> {
        let id = workspace.known_bot(bot.id)?.unwrap_or_else(new_id);
        self.registry().bind_bot(&bot.id.to_string(), &workspace.id()?, &id, by.now_ms)?;
        let secret_ref = format!("telegram/{}", new_id());
        let connected = self
            .vault
            .write(&secret_ref, token.expose_secret().as_bytes())
            .map_err(|_| StoreError::VaultUnavailable)
            .and_then(|()| workspace.connect_bot(by, &id, bot, &secret_ref));
        let unused =
            if connected.is_ok() { connected.as_ref().ok().cloned().flatten() } else { Some(secret_ref) };
        if let Some(unused) = unused {
            let _ = self.vault.delete(&unused);
        }
        self.settle_bots(workspace, by.now_ms)?;
        connected.map(drop)
    }

    /// Menyamakan ikatan bot di registry dengan bot yang benar-benar terhubung di ruang kerja ini.
    pub(crate) fn settle_bots(&self, workspace: &Workspace, now_ms: i64) -> Result<(), StoreError> {
        let is_live = |bot: &BotLink| bot.state != ConnectionState::Disabled;
        let live = workspace.bot()?.filter(is_live).map(|bot| bot.account_id.to_string());
        self.registry().settle_bots(&workspace.id()?, live.as_deref(), now_ms)
    }

    /// Menghapus token dari vault dan memutus chat-nya.
    pub fn disconnect_bot(&self, id: &str) -> Result<(), AppError> {
        self.change_line(Need::Local, "telegram.disconnect", |open, by| {
            let bot = bot_of(&open.workspace, id)?;
            // Token dihapus lebih dulu. Koneksi tanpa token tidak berbahaya, token tanpa koneksi tidak terlihat.
            self.vault.delete(&bot.secret_ref).map_err(|_| StoreError::VaultUnavailable)?;
            open.workspace.disconnect_bot(by, id)?;
            open.line = Line::default();
            self.settle_bots(&open.workspace, by.now_ms)
        })
    }

    /// Menyalakan lagi bot yang berhenti sendiri.
    pub fn resume_bot(&self, id: &str) -> Result<(), AppError> {
        self.change_line(Need::Fresh, "telegram.unblock", |open, by| {
            open.workspace.unblock_bot(by, id)?;
            open.line = Line::default();
            Ok(())
        })?;
        self.wake_bot.notify_one();
        Ok(())
    }

    pub fn set_report_policy(&self, id: &str, policy: &ReportPolicy) -> Result<(), AppError> {
        self.change(Ability::Connect, "telegram.policy", |workspace, by| {
            workspace.set_report_policy(by, id, policy)
        })
    }

    pub fn send_test(&self) -> Result<(), AppError> {
        self.change(Ability::Connect, "telegram.test", |workspace, by| workspace.queue_test(by))?;
        self.wake_outbox.notify_one();
        Ok(())
    }

    /// Mengirim lagi pesan yang gagal atau tidak pasti. Pesan yang tidak pasti bisa sampai dua kali.
    pub fn resend_message(&self, id: &str) -> Result<(), AppError> {
        self.change(Ability::Connect, "telegram.resend", |workspace, by| workspace.resend_message(by, id))
    }

    fn change_line<T>(
        &self,
        need: Need,
        action: &str,
        body: impl FnOnce(&mut Open, &Actor<'_>) -> Result<T, StoreError>,
    ) -> Result<T, AppError> {
        self.change_open(need, Ability::Connect, action, body)
    }
}

fn bot_of(workspace: &Workspace, id: &str) -> Result<BotLink, StoreError> {
    workspace.bot()?.filter(|bot| bot.id == id).ok_or(StoreError::Missing)
}

// Pairing

impl AppService {
    /// Membuat kode sekali pakai untuk satu chat. Membutuhkan bukti kehadiran untuk koneksi itu.
    pub fn begin_pairing(&self, connection_id: &str, proof: Confirmation) -> Result<(), AppError> {
        self.confirmed(&proof, Act::on(Purpose::PairTelegram, connection_id))?;
        self.change_line(Need::Fresh, "telegram.pair", |open, by| {
            let bot = bot_of(&open.workspace, connection_id)?;
            if !matches!(bot.state, ConnectionState::Pairing | ConnectionState::Active) {
                return Err(StoreError::InvalidState);
            }
            let code = pairing_code()?;
            open.line.challenge = Some(Challenge {
                shown: Pairing {
                    link: format!("https://t.me/{}?start={code}", bot.name),
                    code,
                    expires_at_ms: by.now_ms + CODE_MS,
                    attempts_left: CODE_ATTEMPTS,
                    candidate: None,
                },
                connection_id: bot.id,
                principal_id: by.principal_id.into(),
                started_at_ms: by.now_ms,
                proof,
            });
            Ok(())
        })?;
        self.wake_bot.notify_one();
        Ok(())
    }

    pub fn cancel_pairing(&self) -> Result<(), AppError> {
        self.change_line(Need::Local, "telegram.pair", |open, _| {
            open.line.challenge = None;
            Ok(())
        })
    }

    /// Memasangkan orang yang identitasnya sedang tampil. `user_id` adalah ID yang dilihat pemiliknya.
    pub fn confirm_pairing(&self, user_id: i64) -> Result<(), AppError> {
        self.change_line(Need::Fresh, "telegram.pair", |open, by| {
            let is_meant = |challenge: &Challenge| {
                challenge.principal_id == by.principal_id
                    && by.now_ms < challenge.shown.expires_at_ms
                    && challenge.shown.candidate.as_ref().is_some_and(|person| person.user_id == user_id)
            };
            let challenge = open.line.challenge.as_ref().filter(|challenge| is_meant(challenge));
            let challenge = challenge.ok_or(StoreError::InvalidState)?;
            let person = challenge.shown.candidate.as_ref().ok_or(StoreError::InvalidState)?;
            open.workspace.pair_chat(by, &challenge.connection_id, person, &stored(&challenge.proof))?;
            open.line.challenge = None;
            Ok(())
        })?;
        self.wake_bot.notify_one();
        self.wake_outbox.notify_one();
        Ok(())
    }

    /// Memutus chat-nya. Bot-nya tetap terhubung.
    pub fn revoke_chat(&self, pairing_id: &str) -> Result<(), AppError> {
        self.change(Ability::Connect, "telegram.unpair", |workspace, by| {
            workspace.revoke_chat(by, pairing_id)
        })
    }

    /// Mengizinkan chat itu menjawab run baca-saja. Membutuhkan bukti kehadiran tersendiri.
    pub fn allow_chat_approval(&self, pairing_id: &str, proof: Confirmation) -> Result<(), AppError> {
        self.confirmed(&proof, Act::on(Purpose::PairTelegram, pairing_id))?;
        self.change_now(Ability::Connect, "telegram.allow_approval", |workspace, by| {
            workspace.allow_chat_approval(by, pairing_id, &stored(&proof))
        })
    }

    pub fn forbid_chat_approval(&self, pairing_id: &str) -> Result<(), AppError> {
        self.change(Ability::Connect, "telegram.forbid_approval", |workspace, by| {
            workspace.forbid_chat_approval(by, pairing_id)
        })
    }

    /// Mengizinkan chat itu mengelola tim. `proof` harus untuk [`managing_team`].
    pub fn allow_chat_team(&self, pairing_id: &str, proof: Confirmation) -> Result<(), AppError> {
        self.confirmed(&proof, managing_team(pairing_id))?;
        self.change_now(Ability::Connect, "telegram.allow_team", |workspace, by| {
            workspace.allow_team(by, pairing_id, &stored(&proof))
        })?;
        self.wake_outbox.notify_one();
        Ok(())
    }

    /// Berlaku seketika, juga untuk yang sudah disetujui dari chat dan belum berjalan.
    pub fn forbid_chat_team(&self, pairing_id: &str) -> Result<(), AppError> {
        self.change(Ability::Connect, "telegram.forbid_team", |workspace, by| {
            workspace.forbid_team(by, pairing_id)
        })
    }
}

/// Yang dibuktikan saat mengizinkan sebuah chat mengelola tim. Bukan izin untuk menjawab run baca-saja.
pub fn managing_team(pairing_id: &str) -> Act {
    Act::on(Purpose::PairTelegram, format!("{pairing_id}/team"))
}

fn random<const N: usize>() -> Result<[u8; N], StoreError> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| StoreError::InvalidState)?;
    Ok(bytes)
}

fn pairing_code() -> Result<String, StoreError> {
    let letter = |byte: u8| char::from(CODE_ALPHABET[usize::from(byte) % CODE_ALPHABET.len()]);
    Ok(random::<CODE_CHARS>()?.into_iter().map(letter).collect())
}

// Pendengar

/// Untuk siapa bot sedang dibaca. Bila berubah, pembacaannya diputus.
#[derive(PartialEq, Eq)]
pub(crate) struct Duty {
    pub(crate) workspace_id: String,
    connection_id: String,
    secret_ref: String,
    principal_id: String,
    session_id: String,
    /// Chat yang dilayani. Selama pairing pertama belum ada.
    pub(crate) pairing_id: Option<String>,
}

/// Orang yang sesinya baru saja dibenarkan ESAS, juga selama aplikasinya terkunci.
pub(crate) struct Present {
    principal_id: String,
    session_id: String,
    pub(crate) is_locked: bool,
}

impl Present {
    pub(crate) fn actor(&self, now_ms: i64) -> Actor<'_> {
        Actor { principal_id: &self.principal_id, session_id: &self.session_id, now_ms }
    }
}

impl AppService {
    pub(crate) fn present(&self) -> Option<Present> {
        let status = self.sessions.status().ok()?;
        if status.state != SessionState::Online {
            return None;
        }
        Some(Present {
            principal_id: status.account?.id,
            session_id: status.session_id?,
            is_locked: status.lock.is_some(),
        })
    }

    /// Sesudah COSMUS dibuka lagi, membuka ruang kerja yang chat-nya mengelola tim, supaya perintahnya tetap dilayani
    /// seperti selagi terkunci. Layarnya tidak ikut terbuka. Hanya selama komputernya terbuka, dan hanya sampai kuncinya
    /// dibuka orangnya untuk pertama kali. Bila ada beberapa ruang kerja seperti itu, orangnya yang memilih.
    fn resume_serving(&self) {
        let now_ms = self.sessions.now_ms();
        let is_waiting = self.present().is_some_and(|present| present.is_locked)
            && self.sessions.status().is_ok_and(|status| status.lock == Some(LockReason::Started));
        if !is_waiting
            || now_ms < self.resume_after_ms.load(Ordering::Acquire)
            || self.desktop.session() != OsSession::Interactive
            || self.open().is_some()
        {
            return;
        }
        let found = self.workspace_in_charge();
        let after_ms = match found {
            // Keychain yang belum terbuka dicoba lagi. Kegagalan lain menunggu orangnya, yang melihat sebabnya di layar.
            Err(AppError::Store(StoreError::VaultUnavailable)) => now_ms + RESUME_AGAIN_MS,
            Err(error) => {
                self.journal.failure(now_ms, "workspace.not_resumed", error.code());
                i64::MAX
            }
            Ok(has_opened) => {
                if has_opened {
                    self.journal.note(now_ms, "workspace.resumed");
                }
                i64::MAX
            }
        };
        self.resume_after_ms.store(after_ms, Ordering::Release);
    }

    /// `true` bila tepat satu ruang kerja melayani chat pengelola tim, dan sekarang sudah dibuka.
    fn workspace_in_charge(&self) -> Result<bool, AppError> {
        let session = self.sessions.authorize(Need::Away)?;
        let account = &session.principal().id;
        let entries = self.registry().workspaces(account)?;
        let mut found = None;
        for entry in entries.into_iter().filter(|entry| entry.is_ready && entry.has_access) {
            let binding = self.registry().workspace_binding(account, &entry.id)?;
            let bot = Workspace::open(&self.data_dir, &*self.vault, &binding)?.bot()?;
            let is_in_charge = bot.is_some_and(|bot| {
                bot.state == ConnectionState::Active
                    && bot.chat.is_some_and(|chat| {
                        chat.is_entitled && chat.manages_team && chat.principal_id == *account
                    })
            });
            if is_in_charge && found.replace(entry.id).is_some() {
                return Ok(false);
            }
        }
        let Some(id) = found else { return Ok(false) };
        self.open_for(&session, &id, false)?;
        self.wake_flow.notify_one();
        Ok(true)
    }

    /// `None` selama tidak ada yang boleh dilayani. Ini satu-satunya tempat yang menentukannya.
    fn duty(&self) -> Option<Duty> {
        let present = self.present()?;
        let now_ms = self.sessions.now_ms();
        let open = self.open();
        duty_in(open.as_ref()?, &present, now_ms).map(|(duty, _)| duty)
    }

    /// Kembali begitu `duty` tidak berlaku lagi.
    async fn relieved(&self, duty: &Duty) {
        while self.duty().as_ref() == Some(duty) {
            sleep(LOOK).await;
        }
    }

    /// Membaca dan menangani satu kumpulan update. `true` bila boleh langsung membaca lagi.
    pub(crate) async fn listen_once(&self, on_change: impl Fn()) -> bool {
        if !self.offers(Part::Telegram) {
            return false;
        }
        self.settle();
        self.resume_serving();
        let Some((duty, after, count)) = self.next_poll() else { return false };
        let Some(token) = self.bot_token(&duty) else {
            on_change();
            return false;
        };
        let (ask, since) = (Ask::Updates { after, count, wait: POLL }, Instant::now());
        let answered = tokio::select! {
            answered = self.bots.ask(&token, &ask) => answered,
            () = self.relieved(&duty) => return true,
        };
        let updates = match self.read_poll(&duty, answered) {
            Ok(updates) => updates,
            Err(()) => {
                on_change();
                return false;
            }
        };
        let (presses, is_complete) = self.take_updates(&duty, &updates);
        on_change();
        self.wake_outbox.notify_one();
        self.wake_flow.notify_one();
        for press_id in presses {
            // Hanya menghentikan tanda tunggu di tombolnya.
            let _ = self.bots.ask(&token, &Ask::Acknowledge { press_id }).await;
        }
        // Jawaban kosong yang datang terlalu cepat tidak dibalas dengan putaran yang lebih cepat lagi.
        is_complete && (!updates.is_empty() || since.elapsed() >= PACE)
    }

    fn next_poll(&self) -> Option<(Duty, Option<i64>, u8)> {
        let present = self.present()?;
        let now_ms = self.sessions.now_ms();
        let open = self.open();
        let open = open.as_ref()?;
        let (duty, bot) = duty_in(open, &present, now_ms)?;
        let is_due = now_ms >= open.line.listen_after_ms;
        let count = if open.line.is_narrow { 1 } else { UPDATES_PER_POLL };
        is_due.then(|| (duty, bot.offset(now_ms), count))
    }

    /// Token yang hilang atau rusak menghentikan integrasinya. Vault yang terkunci dicoba lagi.
    fn bot_token(&self, duty: &Duty) -> Option<BotToken> {
        let secret = self.vault.read(&duty.secret_ref);
        let token = match &secret {
            Ok(Some(secret)) => std::str::from_utf8(secret).ok().and_then(BotToken::parse),
            Ok(None) => None,
            Err(_) => {
                let _ = self.within(&duty.workspace_id, |open, now_ms| {
                    open.line.listen_after_ms = open.line.retry_at(now_ms);
                    open.line.send_after_ms = open.line.listen_after_ms;
                    Ok(())
                });
                return None;
            }
        };
        if token.is_none() {
            self.block(duty, BlockReason::Token);
        }
        token
    }

    fn block(&self, duty: &Duty, reason: BlockReason) {
        let _ = self.within(&duty.workspace_id, |open, now_ms| {
            open.workspace.block_bot(&duty.connection_id, reason, now_ms)?;
            open.line.challenge = None;
            self.refresh(open).map_err(|_| StoreError::Missing)
        });
    }

    /// Isi jawabannya, atau `Err` setelah menentukan kapan mencoba lagi.
    fn read_poll(&self, duty: &Duty, answered: Result<BotAnswer, EgressError>) -> Result<Vec<Update>, ()> {
        let is_large = matches!(answered, Err(EgressError::TooLarge));
        let read = answered
            .map_err(|_| Refusal::Broken)
            .and_then(|BotAnswer { status, body }| answer(status, &body))
            .and_then(|result: Value| read_updates(&result).ok_or(Refusal::Broken));
        let is_conflict = read.as_ref().is_err_and(|refusal| *refusal == Refusal::Conflict);
        let mut reason =
            read.as_ref().is_err_and(|refusal| *refusal == Refusal::Token).then_some(BlockReason::Token);
        let _ = self.within(&duty.workspace_id, |open, now_ms| {
            let line = &mut open.line;
            let before = line.reach;
            line.reach = if read.is_ok() { Reach::Connected } else { Reach::Unreachable };
            if read.is_ok() {
                (line.listen_failures, line.is_narrow) = (0, false);
            } else if is_conflict {
                if line.conflict_at_ms.is_some_and(|at| now_ms - at < CONFLICT_MEMORY_MS) {
                    reason = Some(BlockReason::Conflict);
                }
                line.conflict_at_ms = Some(now_ms);
                line.listen_after_ms = now_ms + CONFLICT_WAIT_MS;
            } else if let Err(Refusal::Busy { after_s }) = &read {
                line.listen_after_ms = now_ms.saturating_add_unsigned(after_s * 1000);
            } else {
                line.is_narrow |= is_large;
                line.listen_after_ms = line.retry_at(now_ms);
            }
            if before != open.line.reach {
                self.refresh(open).map_err(|_| StoreError::Missing)?;
            }
            Ok(())
        });
        if let Some(reason) = reason {
            self.block(duty, reason);
        }
        read.map_err(drop)
    }

    /// Menangani update menurut urutannya. Hasilnya ID tombol yang ditekan di chat yang dilayani, dan apakah semuanya
    /// selesai. Sisanya belum dikonfirmasi ke Telegram, jadi datang lagi pada pembacaan berikutnya.
    fn take_updates<'a>(&self, duty: &Duty, updates: &'a [Update]) -> (Vec<&'a str>, bool) {
        let mut presses = Vec::new();
        let mut has_told = false;
        for (index, update) in updates.iter().enumerate() {
            let Some(present) = self.present() else { return (presses, false) };
            let taken = self.within(&duty.workspace_id, |open, now_ms| {
                // Update yang sama bisa mengubah siapa yang dilayani, misalnya saat pairing.
                let (current, bot) = duty_in(open, &present, now_ms).ok_or(StoreError::Missing)?;
                if current != *duty {
                    return Err(StoreError::Missing);
                }
                let by = present.actor(now_ms);
                let served = Served { app: self, bot: &bot, by, is_locked: present.is_locked };
                served.take(open, update, &updates[index..], &mut has_told)
            });
            match taken {
                Ok(true) => {
                    if let Event::Press { id, .. } = &update.event {
                        presses.push(id.as_str());
                    }
                }
                Ok(false) => {}
                Err(_) => return (presses, false),
            }
        }
        (presses, true)
    }
}

pub(crate) fn duty_in(open: &Open, present: &Present, now_ms: i64) -> Option<(Duty, BotLink)> {
    let bot = open.workspace.bot().ok()??;
    let is_own = |chat: &&ChatPairing| chat.is_entitled && chat.principal_id == present.principal_id;
    let chat = bot.chat.as_ref().filter(is_own).filter(|_| bot.state == ConnectionState::Active);
    let is_pairing = matches!(bot.state, ConnectionState::Pairing | ConnectionState::Active)
        && open.line.challenge.as_ref().is_some_and(|challenge| {
            challenge.connection_id == bot.id
                && challenge.principal_id == present.principal_id
                && challenge.shown.waits_for_code(now_ms)
        });
    if chat.is_none() && !is_pairing {
        return None;
    }
    let duty = Duty {
        workspace_id: open.info.id.clone(),
        connection_id: bot.id.clone(),
        secret_ref: bot.secret_ref.clone(),
        principal_id: present.principal_id.clone(),
        session_id: present.session_id.clone(),
        pairing_id: chat.map(|chat| chat.id.clone()),
    };
    Some((duty, bot))
}

// Perintah

/// Satu update yang sedang ditangani, atas nama orang yang sesinya sedang dipakai.
pub(crate) struct Served<'a> {
    pub(crate) app: &'a AppService,
    pub(crate) bot: &'a BotLink,
    pub(crate) by: Actor<'a>,
    pub(crate) is_locked: bool,
}

/// Satu pesan yang diketik orangnya.
pub(crate) struct Said<'a> {
    pub(crate) text: &'a str,
    /// Nomor pesan yang dibalasnya.
    pub(crate) reply_to: Option<i64>,
    pub(crate) update_id: i64,
}

/// Jawaban satu perintah.
pub(crate) struct Reply {
    end: UpdateEnd,
    report: Option<Report>,
    /// Run yang dimaksud.
    run: Option<String>,
}

impl Reply {
    pub(crate) fn done(report: Report) -> Self {
        Self { end: UpdateEnd::Accepted, report: Some(report), run: None }
    }

    /// Akibatnya sudah diceritakan kabar tim.
    pub(crate) const fn silent() -> Self {
        Self { end: UpdateEnd::Accepted, report: None, run: None }
    }

    fn about(run: String, report: impl FnOnce(String) -> Report) -> Self {
        let report = report(reference(&run).into());
        Self { run: Some(run), ..Self::done(report) }
    }
}

impl From<Why> for Reply {
    fn from(why: Why) -> Self {
        Self { end: UpdateEnd::Rejected, report: Some(Report::Refused { why }), run: None }
    }
}

impl From<Misread> for Reply {
    fn from(misread: Misread) -> Self {
        Self::from(match misread {
            Misread::Unknown => Why::UnknownCommand,
            Misread::RunUsage => Why::RunUsage,
            Misread::CancelUsage => Why::CancelUsage,
            Misread::TaskUsage => Why::TaskUsage,
            Misread::CodeUsage => Why::CodeUsage,
            Misread::ReviseUsage => Why::ReviseUsage,
        })
    }
}

impl Served<'_> {
    /// `true` bila update-nya berasal dari chat yang dilayani. `rest` dimulai dari update ini. Pemberitahuan untuk
    /// semua perintah lama di dalamnya hanya dikirim satu kali.
    fn take(
        &self,
        open: &mut Open,
        update: &Update,
        rest: &[Update],
        has_told: &mut bool,
    ) -> Result<bool, StoreError> {
        let now_ms = self.by.now_ms;
        let from = match &update.event {
            Event::Message { from, text, at_ms, .. } => {
                if self.pair(open, from, text, *at_ms) {
                    open.workspace.skip_updates(&self.bot.id, update.id, now_ms)?;
                    self.refresh(open)?;
                    return Ok(false);
                }
                Some(from)
            }
            Event::Press { from, .. } => Some(from),
            Event::Other => None,
        };
        let chat =
            self.bot.chat.as_ref().filter(|chat| from.is_some_and(|from| from.user_id == chat.user_id));
        let is_new = !open.workspace.knows_update(&self.bot.id, update.id)?;
        let Some(chat) = chat.filter(|_| self.is_own(chat) && is_new) else {
            open.workspace.skip_updates(&self.bot.id, update.id, now_ms)?;
            return Ok(false);
        };
        let is_old = |update: &&Update| {
            matches!(&update.event, Event::Message { from, at_ms, .. }
                if from.user_id == chat.user_id && now_ms - at_ms > COMMAND_AGE_MS)
        };
        let (reply, digest) = match &update.event {
            Event::Message { text, .. } if is_old(&update) => {
                let count = rest.iter().filter(is_old).count();
                let report = (!std::mem::replace(has_told, true)).then_some(Report::Dropped { count });
                (Reply { end: UpdateEnd::Ignored, report, ..Reply::silent() }, Digest::of_text(text))
            }
            Event::Message { text, reply_to, .. } => {
                let said = Said { text, reply_to: *reply_to, update_id: update.id };
                (self.limited(open, |open| self.obey(open, chat, &said))?, Digest::of_text(text))
            }
            Event::Press { data, .. } => {
                (self.limited(open, |open| self.decide(open, chat, data))?, Digest::of_text(data))
            }
            Event::Other => unreachable!("sudah dilewati di atas"),
        };
        let lists_runs = matches!(reply.report, Some(Report::Approvals { .. }));
        let handled = Handled {
            connection_id: &self.bot.id,
            update_id: update.id,
            end: reply.end,
            digest: &digest.to_string(),
            result_ref: reply.run.as_deref(),
            replies: reply.report.as_slice(),
        };
        open.workspace.finish_update(&handled, now_ms)?;
        if lists_runs && (chat.can_approve || chat.manages_team) {
            self.ask_questions(&open.workspace, chat)?;
        }
        self.refresh(open)?;
        Ok(true)
    }

    fn is_own(&self, chat: Option<&ChatPairing>) -> bool {
        chat.is_some_and(|chat| chat.is_entitled && chat.principal_id == self.by.principal_id)
    }

    fn refresh(&self, open: &mut Open) -> Result<(), StoreError> {
        self.app.refresh(open).map_err(|_| StoreError::Missing)
    }

    /// `true` bila pesannya menyangkut pairing yang sedang berjalan.
    fn pair(&self, open: &mut Open, from: &Sender, text: &str, at_ms: i64) -> bool {
        let now_ms = self.by.now_ms;
        let Some(challenge) = &mut open.line.challenge else { return false };
        let Ok(Command::Start(Some(code))) = Command::parse(text, &self.bot.name) else { return false };
        if challenge.principal_id != self.by.principal_id || !challenge.shown.waits_for_code(now_ms) {
            return false;
        }
        if code.eq_ignore_ascii_case(&challenge.shown.code) {
            challenge.shown.candidate = Some(from.clone());
            // Selama itu buktinya masih berlaku.
            let life_ms = i64::try_from(PROOF_LIFE.as_millis()).unwrap_or(CODE_MS);
            let age_ms = i64::try_from(challenge.proof.age().as_millis()).unwrap_or(life_ms);
            challenge.shown.expires_at_ms = now_ms + (life_ms - age_ms).max(0);
        } else if at_ms >= challenge.started_at_ms - challenge.started_at_ms % SECOND_MS {
            // Yang dikirim sebelum kodenya ada tidak mungkin menebaknya.
            challenge.shown.attempts_left -= 1;
        }
        true
    }

    fn limited(
        &self,
        open: &mut Open,
        serve: impl FnOnce(&mut Open) -> Result<Reply, StoreError>,
    ) -> Result<Reply, StoreError> {
        match open.line.admits(self.by.now_ms) {
            Admission::Served => serve(open),
            Admission::Warned => Ok(Why::TooMany.into()),
            Admission::Silent => Ok(Reply { report: None, ..Why::TooMany.into() }),
        }
    }

    fn obey(&self, open: &mut Open, chat: &ChatPairing, said: &Said<'_>) -> Result<Reply, StoreError> {
        let workspace = &open.workspace;
        // Yang tersimpan tidak pernah diawali garis miring, jadi frasa hanya bisa menjadi kalimat biasa.
        let phrase = if chat.manages_team { workspace.phrase_for(said.text)? } else { None };
        let text = phrase.as_ref().map_or(said.text, |phrase| &phrase.meaning);
        let command = match Command::parse(text, &self.bot.name) {
            Ok(command) => command,
            Err(misread) => return Ok(misread.into()),
        };
        let done = match command {
            Command::Start(_) | Command::Help => {
                let help = if chat.manages_team { Report::Team { about: Team::Help } } else { Report::Help };
                Ok(Reply::done(help))
            }
            Command::Status => {
                let (counts, is_stopped) = (self.counts(workspace)?, self.app.automation_stop().is_engaged);
                Ok(Reply::done(Report::Status { counts, is_locked: self.is_locked, is_stopped }))
            }
            Command::Agents
            | Command::Tasks
            | Command::Task(_)
            | Command::Result(_)
            | Command::Accept(_)
            | Command::Work { .. }
            | Command::Revise { .. }
            | Command::Say(_)
                if chat.manages_team =>
            {
                let done = self.manage(workspace, command, said);
                // Yang ditulis orangnya bisa jadi yang ditunggu sebuah perintah, jadi semuanya dicoba lagi sekarang.
                open.line.held.values_mut().for_each(|held| held.hurry());
                done
            }
            Command::Agents
            | Command::Task(_)
            | Command::Result(_)
            | Command::Accept(_)
            | Command::Work { .. }
            | Command::Revise { .. } => Ok(Why::NotInCharge.into()),
            Command::Say(_) => Ok(Why::UnknownCommand.into()),
            Command::Tasks => {
                let tasks = if self.shows_titles() { Some(open_tasks(workspace)?) } else { None };
                Ok(Reply::done(Report::Tasks { counts: self.counts(workspace)?, tasks }))
            }
            Command::Approvals => self.approvals(workspace, chat),
            Command::Run(slug) => self.run(workspace, chat, &slug, said.update_id),
            Command::Cancel(code) => self.cancel(workspace, chat, &code),
        };
        explained(done)
    }

    fn counts(&self, workspace: &Workspace) -> Result<Counts, StoreError> {
        workspace.report_counts(self.by.now_ms)
    }

    fn shows_titles(&self) -> bool {
        self.bot.policy.titles && !self.is_locked
    }

    /// Semua yang lebih dari sekadar melapor: aplikasinya terbuka, dan role-nya mengizinkan.
    fn may(&self, workspace: &Workspace, ability: Ability, action: &str) -> Result<Option<Why>, StoreError> {
        if self.is_locked {
            return Ok(Some(Why::Locked));
        }
        self.is_entitled(workspace, ability, action)
    }

    /// Hanya role-nya. Cukup untuk menjawab dengan jumlah.
    pub(crate) fn is_entitled(
        &self,
        workspace: &Workspace,
        ability: Ability,
        action: &str,
    ) -> Result<Option<Why>, StoreError> {
        let role = workspace.role_of(self.by.principal_id)?;
        if role.as_deref().and_then(Role::parse).is_some_and(|role| role.can(ability)) {
            return Ok(None);
        }
        workspace.record_denial(&self.by, action)?;
        Ok(Some(Why::Role))
    }

    fn approvals(&self, workspace: &Workspace, chat: &ChatPairing) -> Result<Reply, StoreError> {
        if let Some(why) = self.is_entitled(workspace, Ability::Approve, "telegram.approvals")? {
            return Ok(why.into());
        }
        if self.is_locked {
            let Counts { waiting_runs, unsure_runs, .. } = self.counts(workspace)?;
            return Ok(Reply::done(Report::Waiting { approvals: waiting_runs, unsure: unsure_runs }));
        }
        let waiting = waiting(workspace)?;
        let line = |flow: &cosmus_storage_sqlite::Flow| RunLine {
            reference: reference(&flow.id).into(),
            risk: flow.risk,
            title: (self.shows_titles() || chat.manages_team).then(|| safe_title(&flow.title)),
        };
        let runs: Vec<_> = waiting.iter().take(RUNS_SHOWN).map(line).collect();
        let more = waiting.len() - runs.len();
        let unsure = self.counts(workspace)?.unsure_runs;
        Ok(Reply::done(Report::Approvals { runs, more, unsure, asks_all: chat.manages_team }))
    }

    /// Pertanyaan bertombol: semuanya untuk chat yang mengelola tim, dan hanya run baca-saja untuk yang lain. Yang
    /// sedang ditanyakan di desktop dibiarkan di sana.
    fn ask_questions(&self, workspace: &Workspace, chat: &ChatPairing) -> Result<(), StoreError> {
        if self.app.automation_stop().is_engaged {
            return Ok(());
        }
        let is_meant = |flow: &cosmus_storage_sqlite::Flow| chat.manages_team || flow.risk == Risk::ReadOnly;
        for flow in waiting(workspace)?.into_iter().filter(is_meant).take(QUESTIONS_PER_ASK) {
            match self.ask(workspace, &flow.id) {
                Ok(()) | Err(StoreError::InvalidState | StoreError::Denied(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    fn run(
        &self,
        workspace: &Workspace,
        chat: &ChatPairing,
        slug: &str,
        update_id: i64,
    ) -> Result<Reply, StoreError> {
        if let Some(why) = self.may(workspace, Ability::RequestRun, "telegram.run")? {
            return Ok(why.into());
        }
        let is_meant = |workflow: &Workflow| workflow.slug == slug && workflow.state == WorkflowState::Active;
        let (run, risk) = match self.request(workspace, is_meant, update_id)? {
            Ok(requested) => requested,
            Err(why) => return Ok(why.into()),
        };
        let can_answer = chat.can_approve && risk == Risk::ReadOnly;
        if chat.manages_team {
            // Pertanyaannya sendiri yang menjadi jawabannya.
            return Ok(Reply { run: Some(run), ..Reply::silent() });
        }
        Ok(Reply::about(run, |reference| Report::Requested { reference, can_answer }))
    }

    /// Mengajukan run sebuah workflow tanpa jawaban, sehingga workflow yang bertanya ditolak di sini.
    pub(crate) fn request(
        &self,
        workspace: &Workspace,
        is_meant: impl Fn(&Workflow) -> bool,
        update_id: i64,
    ) -> Result<Result<(String, Risk), Why>, StoreError> {
        let stop = self.app.automation_stop();
        if stop.is_engaged {
            return Ok(Err(Why::Stopped));
        }
        let workflow = match active(workspace, is_meant) {
            Err(StoreError::Missing) => return Ok(Err(Why::NoWorkflow)),
            found => found?,
        };
        let Ok(plan) = plan_of(workspace, &workflow, |_| Some(Vec::new()))? else {
            return Ok(Err(Why::NeedsDesktop));
        };
        let run = workspace.request_from_chat(&self.by, &plan, stop.epoch, update_id)?;
        Ok(Ok((run, plan.risk())))
    }

    fn cancel(&self, workspace: &Workspace, chat: &ChatPairing, code: &str) -> Result<Reply, StoreError> {
        if let Some(why) = self.may(workspace, Ability::RequestRun, "telegram.cancel")? {
            return Ok(why.into());
        }
        let Some(run) = workspace.flow_by_reference(code)? else { return Ok(Why::NoRun.into()) };
        workspace.cancel_flow(&self.by, &run)?;
        if chat.manages_team {
            return Ok(Reply { run: Some(run), ..Reply::silent() });
        }
        Ok(Reply::about(run, |reference| Report::Cancelled { reference }))
    }

    fn decide(&self, open: &mut Open, chat: &ChatPairing, data: &str) -> Result<Reply, StoreError> {
        let workspace = &open.workspace;
        if let Some((act, asked)) = workspace.work_button(&self.by, data)? {
            return explained(self.press(workspace, data, act, &asked));
        }
        // Dijawab juga selama COSMUS terkunci: tombolnya sudah tidak bisa melakukan apa pun.
        if workspace.is_spent_button(&self.by, data)? {
            return Ok(Why::OldButton.into());
        }
        let expired = if chat.manages_team { Why::OldButton } else { Why::Expired };
        if let Some(why) = self.may(workspace, Ability::Approve, "telegram.decide")? {
            return Ok(why.into());
        }
        if self.app.automation_stop().is_engaged {
            return Ok(Why::Stopped.into());
        }
        let (run, is_approved) = match workspace.decide_from_chat(&self.by, data) {
            Err(StoreError::Missing) => return Ok(expired.into()),
            decided => match explained_error(decided)? {
                Ok(decided) => decided,
                Err(Why::Expired) => return Ok(expired.into()),
                Err(why) => return Ok(why.into()),
            },
        };
        self.app.wake_flow.notify_one();
        if chat.manages_team && !is_approved {
            return Ok(Reply { run: Some(run), ..Reply::silent() });
        }
        Ok(Reply::about(run, |reference| Report::Decided { reference, is_approved }))
    }
}

/// Penolakan yang bisa dijelaskan menjadi jawaban. Kegagalan membaca database tetap menghentikan putarannya, supaya
/// update-nya dicoba lagi.
fn explained(done: Result<Reply, StoreError>) -> Result<Reply, StoreError> {
    Ok(explained_error(done)?.unwrap_or_else(Reply::from))
}

pub(crate) fn explained_error<T>(done: Result<T, StoreError>) -> Result<Result<T, Why>, StoreError> {
    Ok(Err(match done {
        Ok(done) => return Ok(Ok(done)),
        Err(StoreError::QueueFull) => Why::TooMany,
        Err(StoreError::Denied(denied)) => match denied {
            Denied::Stopped => Why::Stopped,
            Denied::RunActive => Why::RunActive,
            // `ApprovalRequired`: pertanyaannya sudah dijawab atau hangus, misalnya lewat tombol di sebelahnya.
            Denied::ApprovalRequired
            | Denied::ApprovalExpired
            | Denied::SessionChanged
            | Denied::ApproverNotAllowed => Why::Expired,
            _ => Why::NeedsDesktop,
        },
        Err(StoreError::Plan(_)) => Why::NeedsDesktop,
        Err(StoreError::Egress(EgressRefusal::Changed)) => Why::Changed,
        Err(StoreError::Egress(EgressRefusal::CloudOff)) => Why::NoModel,
        Err(StoreError::Egress(EgressRefusal::NoPrice)) => Why::NoPrice,
        Err(StoreError::Egress(EgressRefusal::DailyLimit | EgressRefusal::MonthlyLimit)) => Why::CostLimit,
        Err(StoreError::VersionConflict) => Why::WrongStage,
        Err(StoreError::InvalidText) => Why::BadText,
        Err(error) if error.is_storage_down() => return Err(error),
        Err(_) => Why::Failed,
    }))
}

fn waiting(workspace: &Workspace) -> Result<Vec<cosmus_storage_sqlite::Flow>, StoreError> {
    let mut flows = workspace.flows(RUNS_READ)?;
    flows.retain(|flow| flow.status == FlowStatus::PendingApproval);
    Ok(flows)
}

fn open_tasks(workspace: &Workspace) -> Result<Vec<TaskLine>, StoreError> {
    let tasks = workspace.open_tasks(TITLES_SHOWN)?.into_iter();
    Ok(tasks.map(|task| TaskLine { title: safe_title(&task.title), ..task }).collect())
}

// Pengirim

impl AppService {
    /// Mengirim paling banyak satu pesan. `true` bila ada yang dikirim.
    pub(crate) async fn relay_once(&self) -> bool {
        self.settle();
        if !self.offers(Part::Telegram) {
            return false;
        }
        self.brief_team();
        let Some((duty, message)) = self.next_letter() else { return false };
        let Some(token) = self.bot_token(&duty) else { return false };
        let Ok((letter, permit)) = self.permit_letter(&duty, &message) else { return false };
        let sent = self.bots.send(permit, &token, &letter).await;
        let (end, reason) = self.end_of(sent, &letter, message.attempts);
        let _ = self.within(&duty.workspace_id, |open, now_ms| {
            if let SendEnd::Later { at_ms } = end {
                open.line.send_after_ms = at_ms;
            }
            open.workspace.settle_message(&message.id, end, now_ms)?;
            self.refresh(open).map_err(|_| StoreError::Missing)
        });
        if let Some(reason) = reason {
            self.block(&duty, reason);
        }
        sleep(PACE).await;
        true
    }

    fn next_letter(&self) -> Option<(Duty, Outgoing)> {
        let present = self.present()?;
        let now_ms = self.sessions.now_ms();
        let mut open = self.open();
        let open = open.as_mut()?;
        let (duty, bot) = duty_in(open, &present, now_ms)?;
        duty.pairing_id.as_ref()?;
        summarize(open, &bot, now_ms).ok()?;
        if now_ms < open.line.send_after_ms {
            return None;
        }
        Some((duty, open.workspace.next_message(now_ms).ok()??))
    }

    /// Menyusun suratnya, lalu menandainya sedang dikirim. Sesinya dan pairing-nya diperiksa sekali lagi di sini.
    fn permit_letter(&self, duty: &Duty, message: &Outgoing) -> Result<(Letter, RelayPermit), Denied> {
        let mut keys = Vec::new();
        for does in &message.keys {
            let data = random::<16>().map_err(|_| Denied::ApprovalRequired)?;
            let data = data.iter().map(|byte| format!("{byte:02x}")).collect();
            keys.push(Key { label: does.label(), data });
        }
        let letter = Letter { chat_id: message.chat_id, text: message.text.clone(), buttons: keys };
        let session = |_: &RelayScope| {
            if self.duty().as_ref() == Some(duty) { Ok(()) } else { Err(Denied::SessionNotFresh) }
        };
        let dispatch = |scope: &RelayScope| {
            // Isinya disusun ulang di sini. Yang berubah sejak suratnya ditulis tidak dikirim.
            let mut buttons = Vec::with_capacity(letter.buttons.len());
            for (Key { data, .. }, does) in letter.buttons.iter().zip(&message.keys) {
                buttons.push(Button { data, does: *does });
            }
            let sent = self.within(&duty.workspace_id, |open, now_ms| {
                if scope.message_id != message.id {
                    return Err(StoreError::InvalidState);
                }
                open.workspace.dispatch_message(message, &buttons, now_ms)
            });
            sent.map_err(|_| Denied::ApprovalRequired)
        };
        let scope = RelayScope { message_id: message.id.clone(), digest: letter.digest() };
        let permit = authorize_relay(&RelayGates { session: &session, dispatch: &dispatch }, scope)?;
        Ok((letter, permit))
    }

    /// Hanya yang pasti belum diterima yang dicoba lagi sendiri.
    fn end_of(
        &self,
        sent: Result<BotAnswer, EgressError>,
        letter: &Letter,
        attempts: u32,
    ) -> (SendEnd, Option<BlockReason>) {
        let now_ms = self.sessions.now_ms();
        let BotAnswer { status, body } = match sent {
            Ok(answered) => answered,
            Err(EgressError::NotSent | EgressError::Offline | EgressError::Blocked) => {
                let wait = (BACKOFF_MS.start() << attempts.min(4)).min(*BACKOFF_MS.end());
                return (SendEnd::Later { at_ms: now_ms + wait }, None);
            }
            Err(EgressError::NotApproved | EgressError::Setup) => return (SendEnd::Failed, None),
            Err(_) => return (SendEnd::Unknown, None),
        };
        match answer(status, &body) {
            Ok(result) => match read_sent(&result, letter.chat_id) {
                Some(message_id) => (SendEnd::Sent { message_id }, None),
                None => (SendEnd::Unknown, None),
            },
            Err(Refusal::Busy { after_s }) => {
                (SendEnd::Later { at_ms: now_ms.saturating_add_unsigned(after_s * 1000) }, None)
            }
            Err(Refusal::Token) => (SendEnd::Failed, Some(BlockReason::Token)),
            Err(Refusal::Rejected) => (SendEnd::Failed, None),
            Err(Refusal::Conflict | Refusal::Broken) => (SendEnd::Unknown, None),
        }
    }
}

/// Mengantrekan ringkasan pada kesempatan pertama sesudah jamnya, satu kali per tanggal.
fn summarize(open: &mut Open, bot: &BotLink, now_ms: i64) -> Result<(), StoreError> {
    let Some(hour) = bot.policy.daily_hour.filter(|_| bot.policy.automatic) else { return Ok(()) };
    let Some((date, now)) = local(now_ms) else { return Ok(()) };
    if now < hour || open.line.summarized == Some(date) {
        return Ok(());
    }
    let report = Report::Daily { counts: open.workspace.report_counts(now_ms)? };
    open.workspace.queue_daily(&date.to_string(), &report, now_ms)?;
    open.line.summarized = Some(date);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_code_is_forty_random_bits_that_are_easy_to_type() {
        let codes: Vec<_> = (0..200).map(|_| pairing_code().unwrap()).collect();
        for code in &codes {
            assert_eq!(code.len(), CODE_CHARS);
            assert!(code.bytes().all(|byte| CODE_ALPHABET.contains(&byte)), "{code}");
        }
        let distinct: std::collections::HashSet<_> = codes.iter().collect();
        assert_eq!(distinct.len(), codes.len());
        assert_eq!(CODE_ALPHABET.iter().collect::<std::collections::HashSet<_>>().len(), 32);
    }

    #[test]
    fn waiting_grows_with_every_failure_up_to_a_minute() {
        let mut line = Line::default();
        let waits: Vec<_> = (0..6).map(|_| line.retry_at(0) / SECOND_MS).collect();
        assert_eq!(waits, [5, 10, 20, 40, 60, 60]);
    }

    /// Satu peringatan, lalu diam sampai satu menit lewat.
    #[test]
    fn commands_over_the_limit_are_told_once() {
        let mut line = Line::default();
        let served = (0..COMMANDS_PER_MINUTE).all(|_| line.admits(0) == Admission::Served);
        assert!(served);
        assert!(line.admits(1) == Admission::Warned && line.admits(2) == Admission::Silent);
        assert!(line.admits(MINUTE_MS) == Admission::Served);
    }
}
