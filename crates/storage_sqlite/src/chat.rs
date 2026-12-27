//! Chat yang mengelola tim: kabar pekerjaan, hasil, pertanyaan, dan tombolnya. Aturannya di `docs/06-security.md`
//! bagian "Mengelola tim dari Telegram".
//!
//! Antreannya hanya menyimpan ID. Judul, hasil, dan nilai langkah dibaca tepat sebelum dikirim, sehingga yang sudah
//! dihapus atau berubah tidak ikut terkirim.

use cosmus_approval::{Action, Denied, Plan};
use cosmus_domain::{
    automation::{FlowStatus, Purpose, Risk, VigilStatus},
    crew::{Order, orders, stuck},
    errand::{ADDED, wants_reply},
    new_id,
    schedule::FireOutcome,
    work::{
        Decision, ExecutionKind, INSTRUCTION_CHARS, NOTE_CHARS, Priority, RunStatus, TITLE_CHARS, TaskStatus,
        Template, is_note,
    },
};
use cosmus_telegram_bridge::{
    Report, Team, reference, steps,
    team::{
        self, Act, AgentLine, Choices, ConsentFacts, CrewFacts, DraftFacts, FlowEvent, Missing, OfficeEvent,
        ReplyEvent, TaskEvent, TaskFacts, TaskRow,
    },
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

use crate::{
    Actor, EgressRefusal, How, NewProof, NewReview, RunRequest, Source, StoreError, TaskDraft, Terms,
    Workspace,
    automation::{asking, write_proof},
    connectors::GAVE_REPLIES,
    control::GAVE_MATERIAL,
    crew::{BETWEEN, Checked, checked, staff},
    hex_digest,
    orders::is_asked_instead,
    replies::{Draft, draft_of, is_reply},
    reports::{lack_of, unread_source},
    telegram::{Button, connection_of, live_chat, own_chat, queue},
    word,
    work::{LAST_WORDS, approve_egress, insert_task, is_stuck, stored_task},
};

const MINUTE_MS: i64 = 60 * 1000;
const DAY_MS: i64 = 24 * 60 * MINUTE_MS;
/// Kabar yang lebih lama dari ini tidak menyusul. Hasil dan kegagalan tetap disampaikan sampai sehari.
const NEWS_MS: i64 = 15 * MINUTE_MS;
const NEWS_READ: usize = 200;
const CLOUD_BUTTON_MS: i64 = 5 * MINUTE_MS;
const BUTTON_MS: i64 = DAY_MS;
const TASKS_SHOWN: usize = 15;
const HANDED_TITLE_CHARS: usize = 80;
/// Awal judul dan instruksi tugas yang melanjutkan hasil yang disetujui.
const GOING_ON: &str = "Kerjakan: ";
const GO_ON: &str = "Hasil yang sudah disetujui ada di bahan. Kerjakan yang direncanakan di sana sekarang, lalu tulis hasil \
                     akhirnya, bukan rencana baru.";
/// Catatan revisi saat aplikasinya baru dibaca sesudah hasil pertamanya.
const READ_NOW: &str = "Aplikasinya dibaca dulu sebelum tugas ini dikerjakan lagi. Tulis hasil lengkapnya dari isi yang \
                        dibaca itu, bukan rencana atau daftar yang kurang.";

/// Yang dilakukan sebuah tombol di chat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Does {
    Approve,
    Reject,
    Act(Act),
}

impl Does {
    pub const fn label(self) -> &'static str {
        match self {
            Self::Approve => "Setujui",
            Self::Reject => "Tolak",
            Self::Act(act) => act.label(),
        }
    }
}

/// Tugas yang disebut dengan kode pendeknya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundTask {
    pub id: String,
    pub version: i64,
    pub status: TaskStatus,
    pub kind: ExecutionKind,
    pub has_agent: bool,
    /// Run terakhir yang selesai dengan hasil.
    pub result_of: Option<String>,
    /// Run terakhir memakai model cloud.
    pub was_cloud: bool,
    /// Sumber run terakhir, supaya pengulangannya memakai bahan yang sama.
    pub sources: Vec<Source>,
    /// Jawaban terakhirnya bukan hasil, dan agennya menunggu keterangan.
    pub is_stuck: bool,
}

/// Isi satu pesan, dan yang diikat tombol-tombolnya.
pub(crate) struct Composed {
    pub(crate) text: String,
    pub(crate) keys: Vec<Does>,
    /// ID dan digest untuk tombol kerja.
    subject: Option<(String, String)>,
}

impl Composed {
    fn plain(text: String) -> Self {
        Self { text, keys: Vec::new(), subject: None }
    }
}

// Izin

impl Workspace {
    /// Mengizinkan chat itu mengelola tim: menerima semua kabar dan hasil, memberi tugas, dan menjawab semua
    /// persetujuan. Buktinya khusus untuk izin ini.
    pub fn allow_team(
        &self,
        by: &Actor<'_>,
        pairing_id: &str,
        proof: &NewProof<'_>,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let connection_id = connection_of(&tx, pairing_id)?;
        let subject = format!("{pairing_id}/team");
        let proof_id = write_proof(&tx, by, proof, Purpose::PairTelegram, &subject)?;
        end_managing(&tx, "pairing_id = ?1", pairing_id)?;
        tx.execute(
            "INSERT INTO chat_managers (pairing_id, proof_id, since_ms, told_sequence) \
             SELECT ?1, ?2, ?3, coalesce(max(sequence), 0) FROM event_journal",
            params![pairing_id, proof_id, by.now_ms],
        )?;
        queue(&tx, pairing_id, &format!("team:{proof_id}"), &about(Team::Welcome), by.now_ms)?;
        let details = json!({ "pairing_id": pairing_id, "method": proof.method });
        self.note(&tx, Some(by), by.now_ms, "telegram.allow_team", ("telegram", &connection_id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Yang sudah disetujui dari chat dan belum berjalan ikut batal, karena gerbangnya memeriksa izin ini lagi.
    pub fn forbid_team(&self, by: &Actor<'_>, pairing_id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let connection_id = connection_of(&tx, pairing_id)?;
        end_managing(&tx, "pairing_id = ?1", pairing_id)?;
        let details = json!({ "pairing_id": pairing_id });
        self.note(&tx, Some(by), by.now_ms, "telegram.forbid_team", ("telegram", &connection_id), details)?;
        tx.commit()?;
        Ok(())
    }
}

/// Mencabut izin mengelola dari chat yang dipilih `filter`, sebuah syarat dengan `?1`. Semua tombolnya ikut mati.
pub(crate) fn end_managing(tx: &Connection, filter: &str, id: &str) -> Result<(), StoreError> {
    tx.execute(&format!("DELETE FROM chat_orders WHERE {filter}"), [id])?;
    tx.execute(&format!("DELETE FROM chat_managers WHERE {filter}"), [id])?;
    tx.execute(&format!("DELETE FROM chat_buttons WHERE {filter}"), [id])?;
    tx.execute(
        &format!(
            "DELETE FROM telegram_callback_grants WHERE {filter} \
             AND approval_id IN (SELECT approval_id FROM chat_approvals)"
        ),
        [id],
    )?;
    Ok(())
}

// Kabar

impl Workspace {
    /// Mengantrekan kabar dari semua yang terjadi sejak kabar terakhir. `true` bila ada yang baru.
    pub fn tell_team(&self, now_ms: i64) -> Result<bool, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let Some(chat) = live_chat(&tx)?.filter(|chat| chat.is_in_charge) else { return Ok(false) };
        let told: i64 = tx.query_row(
            "SELECT told_sequence FROM chat_managers WHERE pairing_id = ?1",
            [&chat.id],
            |row| row.get(0),
        )?;
        let last: i64 =
            tx.query_row("SELECT coalesce(max(sequence), 0) FROM event_journal", [], |row| row.get(0))?;
        if last <= told {
            return Ok(false);
        }
        let news = tx
            .prepare_cached(
                "SELECT sequence, event_type, subject_id, payload_json, created_at_ms FROM event_journal \
                 WHERE sequence > ?1 AND event_type IN ('task.status_changed','step.dispatch','flow.end', \
                 'agent.create','agent.pause','agent.resume','agent.dismiss','schedule.fire','vigil.end') \
                 ORDER BY sequence LIMIT ?2",
            )?
            .query_map(params![told, NEWS_READ], News::at)?
            .collect::<Result<Vec<_>, _>>()?;
        let read = if news.len() < NEWS_READ { last } else { news.last().map_or(last, |news| news.sequence) };
        let mut has_news = false;
        for event in &news {
            has_news |= tell(&tx, &chat.id, event, now_ms)?;
        }
        tx.execute(
            "UPDATE chat_managers SET told_sequence = ?2 WHERE pairing_id = ?1",
            params![chat.id, read],
        )?;
        tx.commit()?;
        Ok(has_news)
    }

    /// Mengantrekan satu kabar untuk chat yang mengelola tim, satu kali untuk tiap `key`.
    pub fn tell_chat(&self, key: &str, team: Team, now_ms: i64) -> Result<bool, StoreError> {
        let Some(chat) = live_chat(&self.conn)?.filter(|chat| chat.is_in_charge) else { return Ok(false) };
        Ok(queue(&self.conn, &chat.id, key, &about(team), now_ms)?.is_some())
    }

    /// Mengirim lagi hasil sebuah run. Yang bahannya dari aplikasi lain tetap menunggu tombolnya.
    pub fn resend_result(&self, by: &Actor<'_>, run_id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let chat = managing(&tx, by)?;
        queue_result(&tx, &chat, run_id, &format!("again:{}", new_id()), false, by.now_ms)?;
        tx.commit()?;
        Ok(())
    }

    /// Run yang menunggu persetujuan dan belum pernah ditanyakan di chat ini. Yang sedang dibuka di desktop dibiarkan.
    pub fn unasked_flows(&self, now_ms: i64) -> Result<Vec<String>, StoreError> {
        let Some(chat) = live_chat(&self.conn)?.filter(|chat| chat.is_in_charge) else {
            return Ok(Vec::new());
        };
        let mut statement = self.conn.prepare_cached(
            "SELECT r.id FROM workflow_runs r WHERE r.status = 'pending_approval' \
             AND r.id NOT IN (SELECT run_id FROM chat_replies) \
             AND NOT EXISTS (SELECT 1 FROM approval_requests a WHERE a.workflow_run_id = r.id \
               AND a.state = 'pending' AND a.expires_at_ms > ?2) \
             AND NOT EXISTS (SELECT 1 FROM telegram_outbox o WHERE o.pairing_id = ?1 \
               AND o.dedupe_key = 'ask:' || r.id || ':' || coalesce((SELECT s.ordinal FROM workflow_step_runs s \
                 WHERE s.workflow_run_id = r.id AND s.status = 'awaiting_approval'), 0)) \
             ORDER BY r.created_at_ms, r.id",
        )?;
        let rows = statement.query_map(params![chat.id, now_ms], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Memberi tahu bahwa ada yang menunggu, tetapi belum bisa dijawab. Satu kali untuk tiap pertanyaan dan alasan.
    pub fn tell_waiting(&self, run_id: &str, event: FlowEvent, now_ms: i64) -> Result<bool, StoreError> {
        let key = format!("{}:{}", event.as_str(), question(&self.conn, run_id)?);
        let news = Team::Flow { run_id: run_id.into(), event, code: None };
        self.tell_chat(&key, news, now_ms)
    }
}

struct News {
    sequence: i64,
    event: String,
    subject_id: String,
    payload: Value,
    at_ms: i64,
}

impl News {
    fn at(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            sequence: row.get(0)?,
            event: row.get(1)?,
            subject_id: row.get(2)?,
            payload: word(row, 3, |text| serde_json::from_str(text).ok())?,
            at_ms: row.get(4)?,
        })
    }

    fn word(&self, name: &str) -> &str {
        self.payload[name].as_str().unwrap_or_default()
    }
}

fn about(team: Team) -> Report {
    Report::Team { about: team }
}

/// Kunci pertanyaan yang sedang ditunggu sebuah run: rencananya, atau langkahnya.
pub(crate) fn question(tx: &Connection, run_id: &str) -> Result<String, StoreError> {
    let ordinal: i64 = tx.query_row(
        "SELECT coalesce((SELECT ordinal FROM workflow_step_runs WHERE workflow_run_id = ?1 \
         AND status = 'awaiting_approval'), 0)",
        [run_id],
        |row| row.get(0),
    )?;
    Ok(format!("{run_id}:{ordinal}"))
}

fn tell(tx: &Connection, chat: &str, news: &News, now_ms: i64) -> Result<bool, StoreError> {
    let age_ms = now_ms - news.at_ms;
    let id = news.subject_id.clone();
    let key = format!("feed:{}", news.sequence);
    let is_fresh = age_ms < NEWS_MS;
    let told = match news.event.as_str() {
        "task.status_changed" => {
            let last = |status: RunStatus| -> Result<Option<(String, Option<String>)>, StoreError> {
                let run = "SELECT id, error_code FROM task_runs WHERE task_id = ?1 AND status = ?2 \
                           ORDER BY queued_at_ms DESC, id DESC LIMIT 1";
                Ok(tx
                    .query_row(run, [&id, status.as_str()], |row| Ok((row.get(0)?, row.get(1)?)))
                    .optional()?)
            };
            let (event, code) = match news.word("reason") {
                "run.succeeded" | "check.passed" | "check.noted" | "check.skipped" | "check.failed"
                | "check.kept"
                    if age_ms < DAY_MS =>
                {
                    let work = "SELECT id FROM work_results WHERE task_id = ?1 \
                                ORDER BY queued_at_ms DESC, id DESC LIMIT 1";
                    let work: Option<String> = tx.query_row(work, [&id], |row| row.get(0)).optional()?;
                    let Some(run_id) = work else { return Ok(false) };
                    return queue_result(tx, chat, &run_id, &format!("result:{run_id}"), false, now_ms);
                }
                "run.failed" if age_ms < DAY_MS => {
                    (TaskEvent::Failed, last(RunStatus::Failed)?.and_then(|(_, code)| code))
                }
                "run.interrupted" if age_ms < DAY_MS => (TaskEvent::Failed, Some("INTERRUPTED".to_owned())),
                "task.created" | "schedule.created" if is_fresh => (TaskEvent::Given, None),
                "run.started" if is_fresh => (TaskEvent::Started, None),
                "work.handed" if is_fresh => (TaskEvent::Checking, None),
                "check.returned" if is_fresh => (TaskEvent::Returned, None),
                "run.cancelled" if is_fresh => (TaskEvent::Stopped, None),
                // Kabar terkirimnya sudah menyebut tugasnya selesai.
                "review.approved" if is_fresh && !was_sent(tx, &id)? => (TaskEvent::Accepted, None),
                "review.revision_requested" if is_fresh => (TaskEvent::Revising, None),
                "task.edited" if is_fresh => (TaskEvent::Edited, None),
                "task.archived" if is_fresh => (TaskEvent::Archived, None),
                _ => return Ok(false),
            };
            Team::Task { task_id: id, event, code }
        }
        "step.dispatch" | "flow.end" if age_ms < DAY_MS && is_reply(tx, &id)? => {
            return tell_reply(tx, chat, news, now_ms);
        }
        "step.dispatch" if is_fresh => {
            let step = "SELECT number FROM workflow_step_runs WHERE id = ?1";
            let number: Option<i64> =
                tx.query_row(step, [news.word("step_id")], |row| row.get(0)).optional()?;
            Team::Flow { run_id: id, event: FlowEvent::Step, code: number.map(|number| number.to_string()) }
        }
        "flow.end" if age_ms < DAY_MS && !is_asked_instead(tx, &id, news.word("code"))? => {
            let event = match FlowStatus::parse(news.word("status")) {
                Some(FlowStatus::Succeeded) => FlowEvent::Done,
                Some(FlowStatus::NeedsConfirmation) => FlowEvent::Unsure,
                Some(FlowStatus::Cancelled) => FlowEvent::Cancelled,
                _ => FlowEvent::Ended,
            };
            Team::Flow { run_id: id, event, code: news.payload["code"].as_str().map(str::to_owned) }
        }
        "schedule.fire" if age_ms < DAY_MS => {
            let event = match FireOutcome::parse(news.word("outcome")) {
                Some(FireOutcome::Missed | FireOutcome::Skipped | FireOutcome::Failed) => {
                    OfficeEvent::ScheduleHeld
                }
                Some(FireOutcome::Drafted) => OfficeEvent::ScheduleDrafted,
                // Yang berjalan sudah diceritakan tugas atau pertanyaannya.
                _ => return Ok(false),
            };
            let code = news.payload["code"].as_str().map(str::to_owned);
            Team::Office { event, subject_id: Some(id), code }
        }
        "vigil.end" if age_ms < DAY_MS && news.word("code") != "cancelled" => {
            let event = if news.word("status") == VigilStatus::Met.as_str() {
                OfficeEvent::VigilMet
            } else {
                OfficeEvent::VigilEnded
            };
            let code = news.payload["code"].as_str().map(str::to_owned);
            Team::Office { event, subject_id: Some(id), code }
        }
        agent if is_fresh => {
            let event = match agent {
                "agent.create" => OfficeEvent::AgentJoined,
                "agent.pause" => OfficeEvent::AgentPaused,
                "agent.resume" => OfficeEvent::AgentResumed,
                "agent.dismiss" => OfficeEvent::AgentLeft,
                _ => return Ok(false),
            };
            Team::Office { event, subject_id: Some(id), code: None }
        }
        _ => return Ok(false),
    };
    Ok(queue(tx, chat, &key, &about(told), now_ms)?.is_some())
}

/// Balasan yang sedang dikirim, dan satu akhir untuk tiap tekanan tombol. Yang pasti tidak terkirim langsung ditawarkan
/// lagi dengan tombol baru.
fn tell_reply(tx: &Connection, chat: &str, news: &News, now_ms: i64) -> Result<bool, StoreError> {
    let run_id = news.subject_id.as_str();
    let (event, stage) = match (news.event.as_str(), FlowStatus::parse(news.word("status"))) {
        ("step.dispatch", _) => (ReplyEvent::Sending, "sending"),
        (_, Some(FlowStatus::Succeeded)) => (ReplyEvent::Sent, "end"),
        (_, Some(FlowStatus::NeedsConfirmation)) => (ReplyEvent::Unsure, "end"),
        (_, Some(FlowStatus::Cancelled)) => (ReplyEvent::Cancelled, "end"),
        _ => (ReplyEvent::Unsent, "end"),
    };
    let code = news.payload["code"].as_str().map(str::to_owned);
    let about_it = about(Team::Reply { run_id: run_id.into(), event, code });
    let is_new = queue(tx, chat, &format!("reply:{run_id}:{stage}"), &about_it, now_ms)?.is_some();
    if is_new && event == ReplyEvent::Unsent {
        let result = "SELECT result_run_id FROM chat_replies WHERE run_id = ?1";
        let result: String = tx.query_row(result, [run_id], |row| row.get(0))?;
        if draft_of(tx, &result)?.is_some() {
            queue_result(tx, chat, &result, &format!("again:{run_id}"), true, now_ms)?;
        }
    }
    Ok(is_new)
}

/// Tugas ini ditutup karena balasannya terkirim.
fn was_sent(tx: &Connection, task_id: &str) -> Result<bool, StoreError> {
    let sent = "SELECT 1 FROM chat_replies o JOIN workflow_runs r ON r.id = o.run_id AND r.status = 'succeeded' \
                JOIN task_runs w ON w.id = o.result_run_id WHERE w.task_id = ?1";
    Ok(tx.prepare_cached(sent)?.exists([task_id])?)
}

/// Seluruh hasil sebuah run, atau pengumumannya saja bila bahannya dari aplikasi lain dan belum diminta orangnya.
/// Perintah untuk langsung membaca juga meminta isinya.
pub(crate) fn queue_result(
    tx: &Connection,
    chat: &str,
    run_id: &str,
    key: &str,
    is_asked: bool,
    now_ms: i64,
) -> Result<bool, StoreError> {
    let Some(result) = result_of(tx, run_id)? else { return Ok(false) };
    if is_plan(tx, &result.task_id)? {
        let news = Team::Task { task_id: result.task_id, event: TaskEvent::Planned, code: None };
        return Ok(queue(tx, chat, key, &about(news), now_ms)?.is_some());
    }
    if !is_asked && is_from_an_app(tx, run_id)? && !is_all_ordered(tx, run_id)? {
        let held = Team::Held { run_id: run_id.into() };
        return Ok(queue(tx, chat, &format!("{key}:held"), &about(held), now_ms)?.is_some());
    }
    let mut is_new = false;
    // Balasan ditampilkan sendiri, tanpa catatan agennya, supaya yang tampil persis yang dikirim.
    let parts = if draft_of(tx, run_id)?.is_some() { 1 } else { team::parts(&result.text).len() };
    for part in 1..=parts {
        let part_of = Team::Result { run_id: run_id.into(), part };
        is_new |= queue(tx, chat, &format!("{key}:{part}"), &about(part_of), now_ms)?.is_some();
    }
    Ok(is_new)
}

// Isi pesan

pub(crate) struct Finished {
    pub(crate) task_id: String,
    pub(crate) text: String,
    checksum: String,
}

pub(crate) fn result_of(tx: &Connection, run_id: &str) -> Result<Option<Finished>, StoreError> {
    let found = tx.query_row(
        "SELECT r.task_id, s.result_text, s.checksum_sha256 FROM task_runs r JOIN task_results s ON s.run_id = r.id \
         JOIN tasks t ON t.id = r.task_id AND t.deleted_at_ms IS NULL WHERE r.id = ?1 AND r.status = 'succeeded'",
        [run_id],
        |row| Ok(Finished { task_id: row.get(0)?, text: row.get(1)?, checksum: row.get(2)? }),
    );
    Ok(found.optional()?)
}

/// Tugas yang hasilnya usulan langkah, bukan laporan.
pub(crate) fn is_plan(tx: &Connection, task_id: &str) -> Result<bool, StoreError> {
    Ok(tx.prepare_cached("SELECT 1 FROM plan_offers WHERE task_id = ?1")?.exists([task_id])?)
}

/// Apakah bahan run ini pernah berasal dari aplikasi lain, juga lewat hasil tugas sebelumnya, revisinya, atau agen yang
/// menugaskannya. Run yang isinya sudah dihapus tidak bisa ditelusuri lagi, jadi dianggap iya.
fn is_from_an_app(tx: &Connection, run_id: &str) -> Result<bool, StoreError> {
    has_behind(tx, run_id, &traced("true", "true"))
}

/// Seperti [`is_from_an_app`], tanpa sesi kendali dan pekerjaan dengan connector yang berhenti sebelum membaca apa pun.
pub(crate) fn has_app_material(tx: &Connection, run_id: &str) -> Result<bool, StoreError> {
    has_behind(tx, run_id, &traced(GAVE_MATERIAL, GAVE_REPLIES))
}

fn traced(session: &str, mission: &str) -> String {
    format!(
        "r.snapshot_json = '{{}}' OR EXISTS (SELECT 1 FROM flow_reports f WHERE f.task_id = r.task_id) \
         OR EXISTS (SELECT 1 FROM plan_offers o WHERE o.task_id = r.task_id) \
         OR EXISTS (SELECT 1 FROM control_sessions c JOIN task_runs k ON k.id = c.run_id \
           WHERE k.task_id = r.task_id AND {session}) \
         OR EXISTS (SELECT 1 FROM connector_missions c JOIN task_runs k ON k.id = c.run_id \
           WHERE k.task_id = r.task_id AND {mission})"
    )
}

/// Semua bacaan di belakang run ini diperintahkan orangnya dari chat ini, dan izin aplikasinya belum berubah.
fn is_all_ordered(tx: &Connection, run_id: &str) -> Result<bool, StoreError> {
    let other = "r.snapshot_json = '{}' OR EXISTS (SELECT 1 FROM plan_offers o WHERE o.task_id = r.task_id) \
                 OR EXISTS (SELECT 1 FROM control_sessions c JOIN task_runs k ON k.id = c.run_id \
                   WHERE k.task_id = r.task_id) \
                 OR EXISTS (SELECT 1 FROM connector_missions c JOIN task_runs k ON k.id = c.run_id \
                   WHERE k.task_id = r.task_id) \
                 OR EXISTS (SELECT 1 FROM flow_reports f WHERE f.task_id = r.task_id \
                   AND f.run_id NOT IN (SELECT run_id FROM ordered_reads))";
    Ok(!has_behind(tx, run_id, other)?)
}

/// Apakah run ini atau salah satu yang menjadi bahannya memenuhi `what`, sebuah syarat untuk `task_runs r`.
fn has_behind(tx: &Connection, run_id: &str, what: &str) -> Result<bool, StoreError> {
    let sql = format!(
        "WITH RECURSIVE up(run) AS ( \
           SELECT ?1 \
           UNION SELECT i.value ->> '$.run_id' FROM up JOIN task_runs r ON r.id = up.run, \
             json_each(r.snapshot_json, '$.inputs') i \
           UNION SELECT r.snapshot_json ->> '$.revises' FROM up JOIN task_runs r ON r.id = up.run \
             WHERE r.snapshot_json ->> '$.revises' IS NOT NULL \
           UNION SELECT g.run_id FROM up JOIN task_runs r ON r.id = up.run \
             JOIN delegations g ON g.task_id = r.task_id) \
         SELECT 1 FROM up JOIN task_runs r ON r.id = up.run WHERE {what} LIMIT 1"
    );
    Ok(tx.prepare_cached(&sql)?.exists([run_id])?)
}

/// Kosong bila tugasnya sudah dihapus. Judul yang ditulis agen lain dari bahan aplikasi tidak ikut.
fn facts(tx: &Connection, task_id: &str) -> Result<Option<TaskFacts>, StoreError> {
    let found: Option<(TaskFacts, Option<String>)> = tx
        .query_row(
            "SELECT t.title, a.display_name, r.display_name, b.display_name, g.run_id, n.display_name, \
             c.display_name, o.display_name, t.instructions FROM tasks t LEFT JOIN crew_tasks k ON k.task_id = t.id \
             LEFT JOIN agents n ON n.id = k.planner_id LEFT JOIN agents c ON c.id = k.checker_id \
             LEFT JOIN agents o ON o.id = k.told_id AND k.told_id <> k.checker_id \
             LEFT JOIN agents a ON a.id = t.agent_id LEFT JOIN agent_roles r ON r.role_key = a.role_key \
             LEFT JOIN delegations g ON g.task_id = t.id LEFT JOIN task_runs u ON u.id = g.run_id \
             LEFT JOIN agents b ON b.id = u.agent_id AND b.id IS NOT t.agent_id WHERE t.id = ?1 AND t.deleted_at_ms IS NULL",
            [task_id],
            |row| {
                let (agent, role): (Option<String>, Option<String>) = (row.get(1)?, row.get(2)?);
                let text = format!("{}\n{}", row.get::<_, String>(0)?, row.get::<_, String>(8)?);
                let crew = match (row.get::<_, Option<String>>(5)?, row.get(6)?, &agent) {
                    (Some(planner), Some(checker), Some(worker)) => Some(CrewFacts {
                        planner,
                        checker,
                        told: row.get(7)?,
                        worker: worker.clone(),
                        is_reply: wants_reply(&text),
                        reads: false,
                    }),
                    _ => None,
                };
                let facts = TaskFacts {
                    reference: reference(task_id).into(),
                    title: row.get(0)?,
                    sign: agent.map(|agent| match role {
                        Some(role) => format!("{agent} · {role}"),
                        None => agent,
                    }),
                    asked_by: row.get(3)?,
                    crew,
                };
                Ok((facts, row.get(4)?))
            },
        )
        .optional()?;
    let Some((mut facts, handed_by)) = found else { return Ok(None) };
    if let Some(crew) = &mut facts.crew {
        let was_read = "SELECT 1 FROM flow_reports WHERE task_id = ?1";
        crew.reads = lack_of(tx, task_id)?.is_some() || tx.prepare_cached(was_read)?.exists([task_id])?;
    }
    if let Some(run_id) = handed_by
        && is_from_an_app(tx, &run_id)?
    {
        facts.title = None;
    }
    Ok(Some(facts))
}

/// Teks dan tombol sebuah pesan. `None` bila yang dibicarakannya sudah dihapus, sudah selesai, atau sudah berubah.
pub(crate) fn composed(
    tx: &Connection,
    report: &Report,
    now_ms: i64,
) -> Result<Option<Composed>, StoreError> {
    let Some(about) = report.team() else {
        let keys = if report.approval().is_some() { vec![Does::Approve, Does::Reject] } else { Vec::new() };
        return Ok(Some(Composed { text: report.text(), keys, subject: None }));
    };
    let plain = |text| Ok(Some(Composed::plain(text)));
    match about {
        Team::Welcome => plain(team::welcome()),
        Team::Refused { why } => plain(team::refused(*why)),
        Team::Help => plain(team::help()),
        Team::Agents => plain(team::agents(&crew(tx)?)),
        Team::Tasks => {
            let (rows, more) = open_tasks(tx)?;
            plain(team::tasks(&rows, more))
        }
        Team::Task { task_id, event, code } => {
            let Some(facts) = facts(tx, task_id)? else { return Ok(None) };
            // Draf belum diberikan kepada siapa pun.
            if *event == TaskEvent::Given && facts.sign.is_none() {
                return Ok(None);
            }
            plain(team::task(&facts, *event, code.as_deref()))
        }
        Team::Result { run_id, part } => {
            let Some(result) = result_of(tx, run_id)? else { return Ok(None) };
            let Some(facts) = facts(tx, &result.task_id)? else { return Ok(None) };
            let can_review = is_under_review(tx, &result.task_id, run_id)?;
            let draft = if can_review { draft_of(tx, run_id)? } else { None };
            // Tombolnya terikat pada penerima dan isi yang tampil, bukan hanya pada hasilnya.
            let digest =
                draft.as_ref().map_or(result.checksum.clone(), |draft| draft.action().digest().to_string());
            let choices = if can_review { Some(choices_of(tx, run_id, &result, draft)?) } else { None };
            let Some(text) = team::result(&facts, &result.text, *part, choices.as_ref()) else {
                return Ok(None);
            };
            let is_last =
                |choices: &Choices| choices.draft.is_some() || *part == team::parts(&result.text).len();
            let keys = choices.filter(is_last).map(|choices| choices.acts()).unwrap_or_default();
            let keys = keys.into_iter().map(Does::Act).collect();
            Ok(Some(Composed { text, keys, subject: Some((run_id.clone(), digest)) }))
        }
        Team::Held { run_id } => {
            let Some(result) = result_of(tx, run_id)? else { return Ok(None) };
            let Some(facts) = facts(tx, &result.task_id)? else { return Ok(None) };
            Ok(Some(Composed {
                text: team::held(&facts, stuck(&result.text).is_some()),
                keys: vec![Does::Act(Act::ShowResult)],
                subject: Some((run_id.clone(), result.checksum)),
            }))
        }
        Team::Cloud(asked) => {
            let is_same: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM tasks WHERE id = ?1 AND version = ?2 AND deleted_at_ms IS NULL)",
                params![asked.task_id, asked.task_version],
                |row| row.get(0),
            )?;
            let Some(facts) = facts(tx, &asked.task_id)?.filter(|_| is_same) else { return Ok(None) };
            Ok(Some(Composed {
                text: team::cloud(&facts, asked),
                keys: vec![Does::Act(Act::SendCloud), Does::Act(Act::DeclineCloud)],
                subject: Some((asked.run_id.clone(), asked.digest.clone())),
            }))
        }
        Team::Consent { approval_id, .. } => {
            let Some(facts) = consent_of(tx, approval_id, now_ms)? else { return Ok(None) };
            let text = team::consent(&facts);
            Ok(text.map(|text| Composed { text, keys: vec![Does::Approve, Does::Reject], subject: None }))
        }
        Team::AtDesk { run_id } => plain(team::at_desk(reference(run_id))),
        Team::Flow { run_id, event, code } => {
            let found: Option<(String, String, FlowStatus)> = tx
                .query_row(
                    "SELECT w.title, r.plan_json, r.status FROM workflow_runs r \
                     JOIN workflow_versions v ON v.id = r.workflow_version_id \
                     JOIN automation_workflows w ON w.id = v.workflow_id WHERE r.id = ?1",
                    [run_id],
                    |row| Ok((row.get(0)?, row.get(1)?, word(row, 2, FlowStatus::parse)?)),
                )
                .optional()?;
            let Some((title, plan, status)) = found else { return Ok(None) };
            let is_waiting =
                matches!(event, FlowEvent::Waiting | FlowEvent::WaitingLocked | FlowEvent::WaitingStopped);
            if is_waiting && status != FlowStatus::PendingApproval {
                return Ok(None);
            }
            let steps = Plan::read(&plan).map(|plan| plan.total()).unwrap_or_default();
            plain(team::flow(reference(run_id), &title, *event, code.as_deref(), steps))
        }
        Team::Reply { run_id, event, code } => {
            let found: Option<(String, String)> = tx
                .query_row(
                    "SELECT w.task_id, r.plan_json FROM chat_replies o JOIN workflow_runs r ON r.id = o.run_id \
                     JOIN task_runs w ON w.id = o.result_run_id WHERE o.run_id = ?1",
                    [run_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()?;
            let Some((task_id, plan)) = found else { return Ok(None) };
            let Some(facts) = facts(tx, &task_id)? else { return Ok(None) };
            let plan = Plan::read(&plan)?;
            let Some(Action::ScreenReply { name, .. }) = plan.step(1).map(|step| &step.action) else {
                return Ok(None);
            };
            let (name, app) = (cosmus_domain::plain(name), cosmus_domain::plain(&plan.steps[0].target.name));
            plain(team::reply(&facts, (&name, &app), *event, code.as_deref()))
        }
        Team::Office { event, subject_id, code } => {
            let name = match subject_id {
                None => None,
                Some(id) => {
                    let Some(name) = named(tx, *event, id)? else { return Ok(None) };
                    Some(name)
                }
            };
            plain(team::office(*event, name.as_deref(), code.as_deref()))
        }
    }
}

/// Nama agen dengan perannya, judul jadwalnya, atau aplikasi yang dipantau. Kosong bila sudah tidak ada.
fn named(tx: &Connection, event: OfficeEvent, id: &str) -> Result<Option<String>, StoreError> {
    let query = match event {
        OfficeEvent::ScheduleHeld | OfficeEvent::ScheduleDrafted => {
            "SELECT title FROM schedules WHERE id = ?1"
        }
        OfficeEvent::VigilMet | OfficeEvent::VigilEnded => {
            "SELECT a.display_name FROM vigils g JOIN automation_targets a ON a.id = g.target_id WHERE g.id = ?1"
        }
        _ => {
            "SELECT a.display_name || coalesce(' · ' || r.display_name, '') FROM agents a \
             LEFT JOIN agent_roles r ON r.role_key = a.role_key WHERE a.id = ?1"
        }
    };
    Ok(tx.query_row(query, [id], |row| row.get(0)).optional()?)
}

fn choices_of(
    tx: &Connection,
    run_id: &str,
    result: &Finished,
    draft: Option<Draft>,
) -> Result<Choices, StoreError> {
    let missing = lack_of(tx, &result.task_id)?
        .map(|lack| Missing { app: lack.app, is_allowed: lack.target_id.is_some() });
    // Usulan yang ditulis tanpa isi aplikasinya hanya melahirkan tugas lain yang juga tanpa bahan.
    let orders = if missing.is_some() { 0 } else { orders_in(tx, &result.text)?.len() };
    let can_go_on = is_plain(tx, &result.task_id)?;
    let check = checked(tx, run_id)?.map(|Checked { by, is_good, notes }| team::Check { by, is_good, notes });
    let draft = draft.map(|draft| DraftFacts {
        name: cosmus_domain::plain(&draft.name),
        app: cosmus_domain::plain(&draft.app),
        text: draft.text,
        is_allowed: draft.is_allowed,
    });
    Ok(Choices { orders, can_go_on, missing, is_stuck: stuck(&result.text).is_some(), check, draft })
}

/// Semua yang diikat sebuah pertanyaan yang masih terbuka.
fn consent_of(tx: &Connection, approval_id: &str, now_ms: i64) -> Result<Option<ConsentFacts>, StoreError> {
    let open: Option<(String, Option<usize>, Risk)> = tx
        .query_row(
            "SELECT a.workflow_run_id, s.ordinal, a.risk FROM approval_requests a \
             JOIN chat_approvals q ON q.approval_id = a.id JOIN chat_managers g ON g.proof_id = q.proof_id \
             LEFT JOIN workflow_step_runs s ON s.id = a.step_run_id \
             WHERE a.id = ?1 AND a.state = 'pending' AND a.expires_at_ms > ?2",
            params![approval_id, now_ms],
            |row| Ok((row.get(0)?, row.get(1)?, word(row, 2, Risk::parse)?)),
        )
        .optional()?;
    let Some((run_id, ordinal, risk)) = open else { return Ok(None) };
    let Some(asking) = asking(tx, &run_id)? else { return Ok(None) };
    let plan = &asking.plan;
    let shown = match ordinal {
        Some(ordinal) => ordinal..=ordinal,
        None => 1..=plan.steps.len(),
    };
    let lines = shown.map(|at| plan.step(at).map(|step| steps::step(plan.number(at), step)));
    Ok(Some(ConsentFacts {
        reference: reference(&run_id).into(),
        title: asking.title,
        step: ordinal.map(|ordinal| (plan.number(ordinal), plan.total())),
        lines: lines.collect::<Option<_>>().ok_or(StoreError::DamagedRow)?,
        risk: steps::risk(risk),
        can_be_direct: ordinal.is_none() && {
            let own = "SELECT 1 FROM chat_orders o WHERE o.run_id = ?1 \
                       AND NOT EXISTS (SELECT 1 FROM delegations d WHERE d.task_id = o.task_id)";
            tx.prepare_cached(own)?.exists([&run_id])?
        },
        report: asking.report.filter(|_| ordinal.is_none()).map(|report| (report.agent, report.instructions)),
    }))
}

fn crew(tx: &Connection) -> Result<Vec<AgentLine>, StoreError> {
    type Found = (AgentLine, Option<String>);
    let found: Vec<Found> = tx
        .prepare(
            "WITH open AS (SELECT t.id, t.agent_id, t.status, t.updated_at_ms FROM tasks t \
               JOIN projects p ON p.id = t.project_id AND p.status = 'active' WHERE t.deleted_at_ms IS NULL) \
             SELECT a.display_name, coalesce(r.display_name, 'Tanpa peran'), a.active, \
             (SELECT count(*) FROM open WHERE agent_id = a.id AND status IN ('ready','queued','revision_requested')), \
             (SELECT count(*) FROM open WHERE agent_id = a.id AND status = 'review'), \
             (SELECT id FROM open WHERE agent_id = a.id AND status = 'running' ORDER BY updated_at_ms DESC LIMIT 1) \
             FROM agents a LEFT JOIN agent_roles r ON r.role_key = a.role_key WHERE a.archived_at_ms IS NULL \
             ORDER BY a.active DESC, a.display_name, a.id",
        )?
        .query_map([], |row| {
            let line = AgentLine {
                name: row.get(0)?,
                role: row.get(1)?,
                is_active: row.get(2)?,
                working_on: None,
                waiting: row.get(3)?,
                in_review: row.get(4)?,
            };
            Ok((line, row.get(5)?))
        })?
        .collect::<Result<_, _>>()?;
    let mut lines = Vec::with_capacity(found.len());
    for (mut line, task) in found {
        if let Some(task) = task {
            line.working_on = facts(tx, &task)?;
        }
        lines.push(line);
    }
    Ok(lines)
}

fn open_tasks(tx: &Connection) -> Result<(Vec<TaskRow>, usize), StoreError> {
    let found: Vec<(String, TaskStatus, bool)> = tx
        .prepare(&format!(
            "SELECT t.id, t.status, {LAST_WORDS} FROM tasks t JOIN projects p ON p.id = t.project_id AND p.status = 'active' \
             WHERE t.status NOT IN ('approved','archived') AND t.deleted_at_ms IS NULL ORDER BY CASE t.status \
             WHEN 'review' THEN 0 WHEN 'running' THEN 1 WHEN 'queued' THEN 2 ELSE 3 END, t.updated_at_ms DESC, t.id"
        ))?
        .query_map([], |row| Ok((row.get(0)?, word(row, 1, TaskStatus::parse)?, is_stuck(row, 2)?)))?
        .collect::<Result<_, _>>()?;
    let more = found.len().saturating_sub(TASKS_SHOWN);
    let mut rows = Vec::new();
    for (id, status, is_stuck) in found.into_iter().take(TASKS_SHOWN) {
        if let Some(facts) = facts(tx, &id)? {
            rows.push(TaskRow { facts, status, is_stuck });
        }
    }
    Ok((rows, more))
}

/// Hasil terakhir sebuah tugas yang sedang menunggu tinjauan.
pub(crate) fn is_under_review(tx: &Connection, task_id: &str, run_id: &str) -> Result<bool, StoreError> {
    let latest = "SELECT 1 FROM tasks t WHERE t.id = ?1 AND t.status = 'review' AND ?2 = (SELECT id FROM work_results \
                  WHERE task_id = t.id ORDER BY queued_at_ms DESC, id DESC LIMIT 1)";
    Ok(tx.prepare_cached(latest)?.exists([task_id, run_id])?)
}

// Tombol

/// Menulis tombol sebuah pesan kerja. Yang disimpan hanya digest isinya yang acak.
pub(crate) fn write_buttons(
    tx: &Connection,
    (chat, message_id): (&str, &str),
    composed: &Composed,
    buttons: &[Button<'_>],
    now_ms: i64,
) -> Result<(), StoreError> {
    for button in buttons {
        let (Does::Act(act), Some((subject, digest))) = (button.does, &composed.subject) else {
            return Err(StoreError::InvalidState);
        };
        let life_ms = if act == Act::SendCloud { CLOUD_BUTTON_MS } else { BUTTON_MS };
        tx.execute(
            "INSERT INTO chat_buttons (opaque_id_digest, pairing_id, message_id, act, subject_id, subject_digest, \
             created_at_ms, expires_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                hex_digest(button.data),
                chat,
                message_id,
                act.as_str(),
                subject,
                digest,
                now_ms,
                now_ms + life_ms
            ],
        )?;
    }
    Ok(())
}

pub(crate) struct Used {
    pub(crate) act: Act,
    pub(crate) subject: String,
    pub(crate) digest: String,
}

/// Memakai sebuah tombol. Tombol lain di pesan yang sama ikut mati.
pub(crate) fn use_button(tx: &Connection, chat: &str, data: &str, now_ms: i64) -> Result<Used, StoreError> {
    let id = hex_digest(data);
    let (used, message_id, expires_at_ms) = tx
        .query_row(
            "SELECT act, subject_id, subject_digest, message_id, expires_at_ms FROM chat_buttons \
             WHERE opaque_id_digest = ?1 AND pairing_id = ?2 AND used_at_ms IS NULL",
            [&id, chat],
            |row| {
                let used = Used { act: word(row, 0, Act::parse)?, subject: row.get(1)?, digest: row.get(2)? };
                Ok((used, row.get::<_, String>(3)?, row.get::<_, i64>(4)?))
            },
        )
        .optional()?
        .ok_or(StoreError::Missing)?;
    if now_ms >= expires_at_ms {
        return Err(Denied::ApprovalExpired.into());
    }
    tx.execute("UPDATE chat_buttons SET used_at_ms = ?2 WHERE opaque_id_digest = ?1", params![id, now_ms])?;
    tx.execute(
        "DELETE FROM chat_buttons WHERE message_id = ?1 AND opaque_id_digest <> ?2",
        [&message_id, &id],
    )?;
    Ok(used)
}

/// Chat milik orang ini, selama masih boleh mengelola tim.
pub(crate) fn managing(tx: &Connection, by: &Actor<'_>) -> Result<String, StoreError> {
    let chat = own_chat(tx, by)?;
    if chat.is_in_charge { Ok(chat.id) } else { Err(Denied::ApproverNotAllowed.into()) }
}

impl Workspace {
    /// Yang dilakukan sebuah tombol kerja, dan pesan tempatnya. Belum memakainya.
    pub fn work_button(&self, by: &Actor<'_>, data: &str) -> Result<Option<(Act, Report)>, StoreError> {
        let chat = own_chat(&self.conn, by)?;
        let found = self.conn.query_row(
            "SELECT b.act, o.report_redacted_json FROM chat_buttons b JOIN telegram_outbox o ON o.id = b.message_id \
             WHERE b.opaque_id_digest = ?1 AND b.pairing_id = ?2 AND b.used_at_ms IS NULL",
            [&hex_digest(data), &chat.id],
            |row| Ok((word(row, 0, Act::parse)?, row.get::<_, String>(1)?)),
        );
        Ok(found.optional()?.and_then(|(act, asked)| Some((act, Report::read(&asked)?))))
    }

    /// Apakah itu tombol kerja di chat ini yang sudah pernah ditekan.
    pub fn is_spent_button(&self, by: &Actor<'_>, data: &str) -> Result<bool, StoreError> {
        let chat = own_chat(&self.conn, by)?;
        Ok(self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM chat_buttons \
             WHERE opaque_id_digest = ?1 AND pairing_id = ?2 AND used_at_ms IS NOT NULL)",
            [&hex_digest(data), &chat.id],
            |row| row.get(0),
        )?)
    }

    /// Menekan tombol kerja selain pengiriman ke cloud dan balasan. Keputusannya dan pemakaian tombolnya ditulis bersama-sama.
    /// Hasilnya tugas yang sekarang dilanjutkan, bila ada.
    pub fn press(&self, by: &Actor<'_>, data: &str) -> Result<Vec<String>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let chat = managing(&tx, by)?;
        let used = use_button(&tx, &chat, data, by.now_ms)?;
        if matches!(used.act, Act::DeclineCloud | Act::DropReply) {
            tx.commit()?;
            return Ok(Vec::new());
        }
        let mut made = Vec::new();
        let result = result_of(&tx, &used.subject)?.filter(|result| result.checksum == used.digest);
        let result = result.ok_or(StoreError::Missing)?;
        match used.act {
            Act::ShowResult => {
                let key = format!("shown:{}", new_id());
                queue_result(&tx, &chat, &used.subject, &key, true, by.now_ms)?;
                self.allowed(&tx, by, "telegram.show_result", ("run", &used.subject), json!({}))?;
            }
            Act::AcceptResult => self.accept(&tx, by, &used.subject, &result)?,
            Act::AcceptAndDelegate => {
                self.accept(&tx, by, &used.subject, &result)?;
                made = self.hand_out(&tx, by, &used.subject, &result)?;
            }
            Act::AcceptAndGoOn => {
                self.accept(&tx, by, &used.subject, &result)?;
                made.push(self.continue_from(&tx, by, &used.subject, &result)?);
            }
            Act::ReadAndGoOn => {
                self.reopen(&tx, by, &result.task_id, "")?;
                made.push(result.task_id);
            }
            Act::SendCloud | Act::DeclineCloud | Act::SendReply | Act::DropReply => {
                return Err(StoreError::InvalidState);
            }
        }
        tx.commit()?;
        Ok(made)
    }

    fn accept(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        run_id: &str,
        result: &Finished,
    ) -> Result<(), StoreError> {
        let version = "SELECT version FROM tasks WHERE id = ?1";
        let expected_version = tx.query_row(version, [&result.task_id], |row| row.get(0))?;
        let review = NewReview { run_id, expected_version, decision: Decision::Approved, note: "" };
        self.review_in(tx, by, &review).map(drop)
    }

    /// Seperti [`Workspace::start_cloud_run`], dengan tombol di chat sebagai persetujuannya. Tombolnya hanya berlaku untuk
    /// run dan isi yang ditanyakan di pesan itu.
    pub fn start_cloud_from_chat(
        &self,
        by: &Actor<'_>,
        request: &RunRequest<'_>,
        data: &str,
    ) -> Result<String, StoreError> {
        let How::Cloud { run_id, digest, .. } = request.how else { return Err(StoreError::InvalidState) };
        let tx = self.conn.unchecked_transaction()?;
        let chat = managing(&tx, by)?;
        let used = use_button(&tx, &chat, data, by.now_ms)?;
        if used.act != Act::SendCloud || used.subject != run_id || used.digest != digest {
            return Err(EgressRefusal::Changed.into());
        }
        let id = self.enqueue(&tx, by, request, None)?;
        approve_egress(&tx, by, &id, digest, None)?;
        let details = json!({
            "task_id": request.task_id, "sources": request.sources.len(), "channel": "telegram",
        });
        self.allowed(&tx, by, "run.start", ("run", &id), details)?;
        tx.commit()?;
        Ok(id)
    }
}

// Tugas dari agen lain

/// Yang diusulkan sebuah hasil, bersama ID agennya.
pub(crate) fn orders_in(tx: &Connection, text: &str) -> Result<Vec<(String, Order)>, StoreError> {
    let agents: Vec<(String, String)> = tx
        .prepare_cached(
            "SELECT id, display_name FROM agents WHERE active = 1 AND archived_at_ms IS NULL ORDER BY id",
        )?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let names: Vec<&str> = agents.iter().map(|(_, name)| name.as_str()).collect();
    Ok(orders(text, &names).into_iter().map(|order| (agents[order.agent].0.clone(), order)).collect())
}

impl Workspace {
    /// Berapa tugas untuk agen lain yang diusulkan hasil ini.
    pub fn proposed_orders(&self, text: &str) -> Result<usize, StoreError> {
        Ok(orders_in(&self.conn, text)?.len())
    }

    /// Menyetujui sebuah hasil dan membuat tugas yang diusulkannya. Hasilnya ID tugas-tugas itu.
    pub fn accept_and_delegate(
        &self,
        by: &Actor<'_>,
        review: &NewReview<'_>,
    ) -> Result<Vec<String>, StoreError> {
        if review.decision != Decision::Approved {
            return Err(StoreError::InvalidState);
        }
        let tx = self.conn.unchecked_transaction()?;
        let result = result_of(&tx, review.run_id)?.ok_or(StoreError::Missing)?;
        self.review_in(&tx, by, review)?;
        let made = self.hand_out(&tx, by, review.run_id, &result)?;
        tx.commit()?;
        Ok(made)
    }

    /// Tiap tugasnya menunggu hasil yang mengusulkannya, dan mulai sendiri hanya di perangkat ini dan bila bahannya ada.
    fn hand_out(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        run_id: &str,
        result: &Finished,
    ) -> Result<Vec<String>, StoreError> {
        let project: String =
            tx.query_row("SELECT project_id FROM tasks WHERE id = ?1", [&result.task_id], |row| row.get(0))?;
        let orders = orders_in(tx, &result.text)?;
        let waits_for = [result.task_id.clone()];
        let mut made = Vec::with_capacity(orders.len());
        for (agent_id, order) in &orders {
            let title: String = order.text.chars().take(HANDED_TITLE_CHARS.min(TITLE_CHARS)).collect();
            let is_lacking = unread_source(tx, &order.text, Some(run_id))?.is_some();
            let draft = TaskDraft {
                title: &title,
                instructions: &order.text,
                agent_id: Some(agent_id),
                template: Template::General,
                waits_for: &waits_for,
                terms: Terms { starts_itself: !is_lacking, due_on: None, priority: Priority::Normal },
            };
            let id = insert_task(tx, &project, &draft, "task.created", by)?;
            tx.execute(
                "INSERT INTO delegations (task_id, run_id, created_at_ms) VALUES (?1, ?2, ?3)",
                params![id, run_id, by.now_ms],
            )?;
            staff(tx, by, &id, agent_id)?;
            self.allowed(tx, by, "task.delegate", ("task", &id), json!({ "run_id": run_id }))?;
            made.push(id);
        }
        Ok(made)
    }
}

// Melanjutkan tugas

/// Tugas umum yang hasilnya bukan laporan dari aplikasi dan bukan usulan langkah.
fn is_plain(tx: &Connection, task_id: &str) -> Result<bool, StoreError> {
    let plain = "SELECT 1 FROM tasks t WHERE t.id = ?1 AND t.template_key = 'general' AND t.deleted_at_ms IS NULL \
                 AND NOT EXISTS (SELECT 1 FROM flow_reports f WHERE f.task_id = t.id) \
                 AND NOT EXISTS (SELECT 1 FROM plan_offers o WHERE o.task_id = t.id)";
    Ok(tx.prepare_cached(plain)?.exists([task_id])?)
}

/// Hasilnya sudah disetujui, dan belum melahirkan tugas lain.
pub(crate) fn can_go_on(tx: &Connection, task_id: &str) -> Result<bool, StoreError> {
    let is_open = "SELECT 1 FROM task_reviews v WHERE v.task_id = ?1 AND v.decision = 'approved' AND NOT EXISTS ( \
                   SELECT 1 FROM delegations g JOIN tasks n ON n.id = g.task_id AND n.deleted_at_ms IS NULL \
                   WHERE g.run_id = v.run_id)";
    Ok(tx.prepare_cached(is_open)?.exists([task_id])? && is_plain(tx, task_id)?)
}

impl Workspace {
    /// Menyetujui sebuah hasil dan membuat tugas yang mengerjakan isinya. Hasilnya ID tugas itu.
    pub fn accept_and_go_on(&self, by: &Actor<'_>, review: &NewReview<'_>) -> Result<String, StoreError> {
        if review.decision != Decision::Approved {
            return Err(StoreError::InvalidState);
        }
        let tx = self.conn.unchecked_transaction()?;
        let result = result_of(&tx, review.run_id)?.ok_or(StoreError::Missing)?;
        self.review_in(&tx, by, review)?;
        let id = self.continue_from(&tx, by, review.run_id, &result)?;
        tx.commit()?;
        Ok(id)
    }

    /// Seperti [`Self::accept_and_go_on`], untuk hasil yang sudah disetujui sebelumnya.
    pub fn go_on(&self, by: &Actor<'_>, run_id: &str) -> Result<String, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let result = result_of(&tx, run_id)?.ok_or(StoreError::Missing)?;
        let id = self.continue_from(&tx, by, run_id, &result)?;
        tx.commit()?;
        Ok(id)
    }

    /// Tugasnya milik agen yang sama, dengan hasil tadi sebagai bahan. Mulai sendiri hanya di perangkat ini, dan hanya
    /// bila bahannya ada. Jejak aplikasi dari hasil itu ikut terbawa lewat `delegations`.
    fn continue_from(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        run_id: &str,
        result: &Finished,
    ) -> Result<String, StoreError> {
        if !can_go_on(tx, &result.task_id)? {
            return Err(StoreError::InvalidState);
        }
        let task = stored_task(tx, &result.task_id, None)?;
        let subject = task.title.strip_prefix(GOING_ON).unwrap_or(&task.title);
        let title: String = format!("{GOING_ON}{subject}").chars().take(TITLE_CHARS).collect();
        let wanted = task.instructions.strip_prefix(GO_ON).unwrap_or(&task.instructions).trim();
        let instructions: String = format!("{GO_ON}\n\n{wanted}").chars().take(INSTRUCTION_CHARS).collect();
        let is_lacking = unread_source(tx, &format!("{title}\n{instructions}"), Some(run_id))?.is_some();
        let draft = TaskDraft {
            title: &title,
            instructions: instructions.trim_end(),
            agent_id: task.agent_id.as_deref(),
            template: Template::General,
            waits_for: std::slice::from_ref(&result.task_id),
            terms: Terms { starts_itself: !is_lacking, due_on: None, priority: Priority::Normal },
        };
        let id = insert_task(tx, &task.project_id, &draft, "task.created", by)?;
        tx.execute(
            "INSERT INTO delegations (task_id, run_id, created_at_ms) VALUES (?1, ?2, ?3)",
            params![id, run_id, by.now_ms],
        )?;
        if let Some(agent_id) = &task.agent_id {
            staff(tx, by, &id, agent_id)?;
        }
        self.allowed(tx, by, "task.go_on", ("task", &id), json!({ "run_id": run_id }))?;
        Ok(id)
    }

    /// Menyiapkan sebuah tugas untuk dikerjakan lagi dengan isi aplikasinya. Hasil yang sedang ditinjau dikembalikan
    /// sebagai revisi, dengan `note` dari orangnya.
    pub fn reopen_for_reading(&self, by: &Actor<'_>, task_id: &str, note: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        self.reopen(&tx, by, task_id, note)?;
        tx.commit()?;
        Ok(())
    }

    fn reopen(&self, tx: &Connection, by: &Actor<'_>, task_id: &str, note: &str) -> Result<(), StoreError> {
        // Hanya tugas yang bahannya memang belum ada.
        lack_of(tx, task_id)?.ok_or(StoreError::InvalidState)?;
        if stored_task(tx, task_id, None)?.status != TaskStatus::Review {
            return Ok(());
        }
        let (run_id, expected_version): (String, i64) = tx.query_row(
            "SELECT r.id, t.version FROM tasks t JOIN work_results r ON r.task_id = t.id WHERE t.id = ?1 \
             ORDER BY r.queued_at_ms DESC, r.id DESC LIMIT 1",
            [task_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        let room = NOTE_CHARS - READ_NOW.chars().count() - 2;
        let own: String = note.trim().chars().take(room).collect();
        let note = format!("{own}\n\n{READ_NOW}");
        let decision = Decision::RevisionRequested;
        let review = NewReview { run_id: &run_id, expected_version, decision, note: note.trim() };
        self.review_in(tx, by, &review).map(drop)
    }
}

// Mencari tugas

impl Workspace {
    /// Tugas dengan kode pendek itu di proyek yang aktif. Kode yang cocok dengan dua tugas tidak dipakai.
    pub fn task_by_reference(&self, code: &str) -> Result<Option<FoundTask>, StoreError> {
        let mut found = self.find_tasks("substr(t.id, -8) = ?1", &[&code])?;
        Ok(if found.len() == 1 { found.pop() } else { None })
    }

    pub fn found_task(&self, id: &str) -> Result<Option<FoundTask>, StoreError> {
        Ok(self.find_tasks("t.id = ?1", &[&id])?.pop())
    }

    /// Tugas yang dibicarakan pesan bot dengan nomor itu di chat orang ini.
    pub fn task_of_message(&self, by: &Actor<'_>, message_id: i64) -> Result<Option<FoundTask>, StoreError> {
        let chat = own_chat(&self.conn, by)?;
        let sent = "SELECT report_redacted_json FROM telegram_outbox WHERE pairing_id = ?1 \
                    AND telegram_message_id = ?2 ORDER BY created_at_ms DESC LIMIT 1";
        let report: Option<String> = self
            .conn
            .prepare_cached(sent)?
            .query_row([&chat.id, &message_id.to_string()], |row| row.get(0))
            .optional()?;
        let report = report.as_deref().and_then(Report::read);
        let one = |query: &str, id: &str| -> Result<Option<String>, StoreError> {
            Ok(self.conn.prepare_cached(query)?.query_row([id], |row| row.get(0)).optional()?)
        };
        let task_id = match report.as_ref().and_then(Report::team) {
            Some(Team::Task { task_id, .. }) => Some(task_id.clone()),
            Some(Team::Cloud(question)) => Some(question.task_id.clone()),
            Some(Team::Result { run_id, .. } | Team::Held { run_id }) => {
                one("SELECT task_id FROM task_runs WHERE id = ?1", run_id)?
            }
            Some(Team::Reply { run_id, .. }) => one(
                "SELECT w.task_id FROM chat_replies o JOIN task_runs w ON w.id = o.result_run_id WHERE o.run_id = ?1",
                run_id,
            )?,
            Some(Team::Consent { run_id, .. } | Team::AtDesk { run_id } | Team::Flow { run_id, .. }) => {
                one("SELECT task_id FROM chat_orders WHERE run_id = ?1", run_id)?
            }
            _ => None,
        };
        task_id.map_or(Ok(None), |id| self.found_task(&id))
    }

    /// Tugas yang terakhir menunggu kata-kata orang ini dalam sehari: agennya tidak bisa menyelesaikannya, balasannya
    /// belum dikirim, atau perintahnya belum menyebut percakapan yang jelas.
    pub fn waiting_for_words(
        &self,
        by: &Actor<'_>,
        agent_id: Option<&str>,
    ) -> Result<Option<FoundTask>, StoreError> {
        let mut statement = self.conn.prepare_cached(
            "SELECT t.id, s.result_text, r.id, r.finished_at_ms AS at_ms FROM tasks t \
             JOIN projects j ON j.id = t.project_id AND j.status = 'active' \
             JOIN work_results r ON r.id = (SELECT id FROM work_results WHERE task_id = t.id \
               ORDER BY queued_at_ms DESC, id DESC LIMIT 1) AND r.requested_by = ?1 \
             JOIN task_results s ON s.run_id = r.id \
             WHERE t.status = 'review' AND t.deleted_at_ms IS NULL AND r.finished_at_ms > ?2 \
               AND (?3 IS NULL OR t.agent_id = ?3) \
             UNION ALL SELECT t.id, NULL, NULL, m.created_at_ms FROM chat_orders o \
             JOIN tasks t ON t.id = o.task_id AND t.deleted_at_ms IS NULL \
               AND t.status IN ('ready','revision_requested') \
             JOIN projects j ON j.id = t.project_id AND j.status = 'active' \
             JOIN telegram_pairings p ON p.id = o.pairing_id AND p.principal_id = ?1 \
             JOIN telegram_outbox m ON m.pairing_id = o.pairing_id AND m.created_at_ms > ?2 \
               AND m.dedupe_key IN ('held:' || o.task_id || ':' || o.ordered_at_ms || ':which_chat', \
                 'held:' || o.task_id || ':' || o.ordered_at_ms || ':chat_missing', \
                 'held:' || o.task_id || ':' || o.ordered_at_ms || ':many_chats') \
             WHERE (o.run_id IS NULL OR EXISTS (SELECT 1 FROM workflow_runs w WHERE w.id = o.run_id \
               AND w.status IN ('failed','blocked'))) AND (?3 IS NULL OR t.agent_id = ?3) \
             ORDER BY at_ms DESC, 1 DESC",
        )?;
        let rows = statement
            .query_map(params![by.principal_id, by.now_ms - DAY_MS, agent_id], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<Result<Vec<(String, Option<String>, Option<String>)>, _>>()?;
        for (id, result, run_id) in rows {
            let is_stuck = result.is_none_or(|text| stuck(&text).is_some());
            let is_waiting = is_stuck
                || match run_id {
                    Some(run_id) => draft_of(&self.conn, &run_id)?.is_some(),
                    None => false,
                };
            if is_waiting {
                return self.found_task(&id);
            }
        }
        Ok(None)
    }

    /// Menambahkan kata-kata orangnya ke tugas yang belum dikerjakan. Isi sebelumnya tidak berubah.
    pub fn add_to_task(&self, by: &Actor<'_>, task_id: &str, words: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let task = stored_task(&tx, task_id, None)?;
        if !matches!(task.status, TaskStatus::Ready | TaskStatus::RevisionRequested) {
            return Err(StoreError::InvalidState);
        }
        let instructions = format!("{}\n\n{ADDED}{}", task.instructions, words.trim());
        if !is_note(&instructions, INSTRUCTION_CHARS) {
            return Err(StoreError::InvalidText);
        }
        tx.execute(
            "UPDATE tasks SET instructions = ?2, version = version + 1, updated_at_ms = ?3 WHERE id = ?1",
            params![task_id, instructions, by.now_ms],
        )?;
        self.allowed(&tx, by, "task.update", ("task", task_id), json!({ "version": task.version + 1 }))?;
        tx.commit()?;
        Ok(())
    }

    /// Tugas yang seharusnya mulai sendiri sejak chat ini mengelola tim, atau yang baru mendapat bacaan, tetapi belum
    /// ditawarkan ke cloud. Untuk perangkat yang tidak punya model lokal.
    pub fn unoffered_tasks(&self, by: &Actor<'_>) -> Result<Vec<FoundTask>, StoreError> {
        let Some(chat) = own_chat(&self.conn, by).ok().filter(|chat| chat.is_in_charge) else {
            return Ok(Vec::new());
        };
        let filter = format!(
            "t.status IN ('ready','revision_requested') AND t.execution_kind = 'model' AND t.agent_id IS NOT NULL \
             AND (t.starts_for = ?1 AND NOT EXISTS (SELECT 1 FROM task_runs r WHERE r.task_id = t.id) \
               OR {BETWEEN} \
               OR EXISTS (SELECT 1 FROM flow_reports f JOIN workflow_runs w ON w.id = f.run_id \
                 WHERE f.task_id = t.id AND w.requested_by = ?1 AND NOT EXISTS (SELECT 1 FROM task_runs r \
                   WHERE r.task_id = t.id AND r.queued_at_ms >= f.created_at_ms))) \
             AND NOT EXISTS (SELECT 1 FROM task_dependencies d WHERE d.task_id = t.id AND NOT EXISTS ( \
               SELECT 1 FROM task_reviews v WHERE v.task_id = d.prerequisite_task_id AND v.decision = 'approved')) \
             AND t.updated_at_ms >= (SELECT since_ms FROM chat_managers WHERE pairing_id = ?2) \
             AND NOT EXISTS (SELECT 1 FROM telegram_outbox o WHERE o.pairing_id = ?2 \
               AND o.dedupe_key = 'offer:' || t.id || ':' || t.version)"
        );
        self.find_tasks(&filter, &[&by.principal_id, &chat.id])
    }

    pub(crate) fn find_tasks(
        &self,
        filter: &str,
        values: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<FoundTask>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT t.id, t.version, t.status, t.template_key, t.agent_id IS NOT NULL, \
             (SELECT id FROM work_results WHERE task_id = t.id \
              ORDER BY queued_at_ms DESC, id DESC LIMIT 1), \
             (SELECT id FROM task_runs WHERE task_id = t.id ORDER BY queued_at_ms DESC, id DESC LIMIT 1), {LAST_WORDS} \
             FROM tasks t JOIN projects p ON p.id = t.project_id AND p.status = 'active' \
             WHERE t.deleted_at_ms IS NULL AND t.status <> 'archived' AND {filter} ORDER BY t.created_at_ms, t.id"
        ))?;
        let rows = statement.query_map(values, |row| {
            let task = FoundTask {
                id: row.get(0)?,
                version: row.get(1)?,
                status: word(row, 2, TaskStatus::parse)?,
                kind: word(row, 3, Template::parse)?.kind(),
                has_agent: row.get(4)?,
                result_of: row.get(5)?,
                was_cloud: false,
                sources: Vec::new(),
                is_stuck: is_stuck(row, 7)?,
            };
            Ok((task, row.get::<_, Option<String>>(6)?))
        })?;
        let mut found = Vec::new();
        for row in rows {
            let (mut task, last) = row?;
            if let Some(last) = last {
                task.was_cloud = self.conn.query_row(
                    "SELECT route = 'cloud' FROM task_runs WHERE id = ?1",
                    [&last],
                    |row| row.get(0),
                )?;
                let mut sources = self.conn.prepare_cached(
                    "SELECT version_id, start_scalar, end_scalar FROM run_context WHERE run_id = ?1 ORDER BY ordinal",
                )?;
                let rows = sources.query_map([&last], |row| {
                    Ok(Source { version_id: row.get(0)?, start: row.get(1)?, end: row.get(2)? })
                })?;
                task.sources = rows.collect::<Result<_, _>>()?;
            }
            found.push(task);
        }
        Ok(found)
    }
}
