//! Balasan yang ditulis agen untuk sebuah percakapan, atas perintah orangnya dari chat. Aturannya di
//! `docs/06-security.md` bagian "Membalas percakapan".

use cosmus_approval::{Action, Denied, Plan};
use cosmus_domain::{automation::ActionKey, crew, errand::wants_reply, work::Decision};
use cosmus_telegram_bridge::team::Act;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::{
    Actor, NewReview, StoreError, Workspace,
    automation::{Asker, targets},
    chat::{is_under_review, managing, queue_result, result_of, use_button},
    reports::report_of,
    telegram::live_chat,
    work::stored_task,
};

/// Sesudah ditekan, balasannya harus mulai dikirim dalam waktu ini. Database memeriksanya juga.
const SEND_MS: i64 = 5 * 60 * 1000;
/// Run yang masih mungkin mengirim, atau sudah.
const MAY_BE_OUT: &str = "SELECT 1 FROM chat_replies o JOIN workflow_runs r ON r.id = o.run_id \
                          WHERE o.result_run_id = ?1 AND r.status NOT IN ('failed','blocked','cancelled')";

/// Percakapan yang diminta dibalas, dan bacaannya yang menjadi bahan balasannya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Talk {
    pub(crate) app: String,
    pub(crate) target_id: String,
    pub(crate) window: Option<String>,
    pub(crate) name: String,
    pub(crate) was_read: bool,
}

/// Kosong bila tugas ini bukan permintaan orangnya sendiri untuk membalas tepat satu percakapan. Permintaan yang lahir
/// dari hasil agen tidak pernah menjadi balasan yang siap dikirim.
pub(crate) fn reply_to(conn: &Connection, task_id: &str) -> Result<Option<Talk>, StoreError> {
    let own = "SELECT r.plan_json FROM chat_orders o JOIN workflow_runs r ON r.id = o.run_id AND r.status = 'succeeded' \
               JOIN flow_reports f ON f.run_id = r.id AND f.task_id = o.task_id WHERE o.task_id = ?1 \
               AND NOT EXISTS (SELECT 1 FROM delegations d WHERE d.task_id = o.task_id)";
    let plan: Option<String> = conn.prepare_cached(own)?.query_row([task_id], |row| row.get(0)).optional()?;
    let Some(plan) = plan else { return Ok(None) };
    let task = stored_task(conn, task_id, None)?;
    if !wants_reply(&format!("{}\n{}", task.title, task.instructions)) {
        return Ok(None);
    }
    let plan = Plan::read(&plan).map_err(|_| StoreError::DamagedRow)?;
    let [step] = plan.steps.as_slice() else { return Ok(None) };
    let Action::ScreenTour { window, names, .. } = &step.action else { return Ok(None) };
    let [name] = names.as_slice() else { return Ok(None) };
    let readings = report_of(conn, task_id)?.map(|report| report.readings).unwrap_or_default();
    let was_read = !readings.is_empty()
        && readings.iter().all(|reading| {
            let text = reading.text.as_deref().unwrap_or_default();
            !text.trim().is_empty() && cosmus_domain::errand::unread_reason(text).is_none()
        });
    Ok(Some(Talk {
        app: step.target.name.clone(),
        target_id: step.target.id.clone(),
        window: window.clone(),
        name: name.clone(),
        was_read,
    }))
}

/// Balasan yang siap dikirim, persis seperti yang akan diketik.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub task_id: String,
    pub project_id: String,
    /// Yang menulisnya.
    pub agent_id: Option<String>,
    /// Hasil kerja yang memuatnya.
    pub result_run_id: String,
    /// Nama aplikasinya, untuk orangnya.
    pub app: String,
    pub target_id: String,
    pub window: Option<String>,
    /// Percakapan yang menerimanya.
    pub name: String,
    pub text: String,
    /// Mengirim balasan sudah diizinkan untuk aplikasi ini.
    pub is_allowed: bool,
}

impl Draft {
    pub fn action(&self) -> Action {
        let (window, name) = (self.window.clone(), self.name.clone());
        Action::ScreenReply { window, name, value: self.text.clone() }
    }
}

/// Kosong bila hasil ini bukan balasan yang menunggu keputusan orangnya, atau balasannya sudah atau mungkin terkirim.
pub(crate) fn draft_of(conn: &Connection, run_id: &str) -> Result<Option<Draft>, StoreError> {
    let Some(result) = result_of(conn, run_id)? else { return Ok(None) };
    if !is_under_review(conn, &result.task_id, run_id)?
        || conn.prepare_cached(MAY_BE_OUT)?.exists([run_id])?
    {
        return Ok(None);
    }
    let Some(talk) = reply_to(conn, &result.task_id)?.filter(|talk| talk.was_read) else { return Ok(None) };
    let Some(text) = crew::reply(&result.text) else { return Ok(None) };
    let is_allowed = targets(conn)?.iter().any(|grant| {
        grant.id == talk.target_id && grant.is_enabled && grant.allowed.contains(&ActionKey::ScreenReply)
    });
    let task = stored_task(conn, &result.task_id, None)?;
    let draft = Draft {
        project_id: task.project_id,
        agent_id: task.agent_id,
        task_id: result.task_id,
        result_run_id: run_id.to_owned(),
        app: talk.app,
        target_id: talk.target_id,
        window: talk.window,
        name: talk.name,
        text,
        is_allowed,
    };
    // Nama yang terpotong di daftar percakapan tidak cukup untuk memastikan penerimanya.
    Ok(draft.action().check().is_ok().then_some(draft))
}

/// Run ini mengirim sebuah balasan.
pub(crate) fn is_reply(conn: &Connection, run_id: &str) -> Result<bool, StoreError> {
    Ok(conn.prepare_cached("SELECT 1 FROM chat_replies WHERE run_id = ?1")?.exists([run_id])?)
}

/// Balasan dari hasil ini sedang dikirim, jadi hasilnya belum bisa ditinjau.
pub(crate) fn is_going_out(conn: &Connection, result_run_id: &str) -> Result<bool, StoreError> {
    let going = "SELECT 1 FROM chat_replies o JOIN workflow_runs r ON r.id = o.run_id WHERE o.result_run_id = ?1 \
                 AND r.status IN ('pending_approval','queued','running')";
    Ok(conn.prepare_cached(going)?.exists([result_run_id])?)
}

impl Workspace {
    pub fn draft(&self, result_run_id: &str) -> Result<Option<Draft>, StoreError> {
        draft_of(&self.conn, result_run_id)
    }

    /// Menekan **Kirim**. Satu run yang hanya mengirim balasan itu diajukan bersama pemakaian tombolnya, dan tekanannya
    /// menjadi persetujuannya. `plan` harus sama dengan yang tampil di pesannya.
    pub fn send_reply(
        &self,
        by: &Actor<'_>,
        data: &str,
        plan: &Plan,
        epoch: i64,
    ) -> Result<String, StoreError> {
        plan.check()?;
        let tx = self.conn.unchecked_transaction()?;
        let chat = managing(&tx, by)?;
        let used = use_button(&tx, &chat, data, by.now_ms)?;
        let draft = draft_of(&tx, &used.subject)?.filter(|draft| draft.is_allowed);
        let draft = draft.filter(|_| used.act == Act::SendReply).ok_or(Denied::PlanChanged)?;
        let action = draft.action();
        let is_same = matches!(plan.steps.as_slice(), [step]
            if step.action == action && step.target.id == draft.target_id);
        if !is_same || action.digest().to_string() != used.digest {
            return Err(Denied::StepChanged.into());
        }
        let run_id = self.insert_flow(&tx, by, plan, epoch, Asker::Chat)?;
        tx.execute(
            "INSERT INTO chat_replies (run_id, result_run_id, pairing_id, proof_id, pressed_at_ms) \
             SELECT ?1, ?2, pairing_id, proof_id, ?4 FROM chat_managers WHERE pairing_id = ?3",
            params![run_id, used.subject, chat, by.now_ms],
        )?;
        let details = json!({ "result_run_id": used.subject, "scope_digest": used.digest });
        self.allowed(&tx, by, "telegram.send_reply", ("flow", &run_id), details)?;
        tx.commit()?;
        Ok(run_id)
    }

    /// Balasan yang isinya sudah sampai ke chat yang mengelola tim, tetapi belum pernah ditawarkan dengan tombol karena
    /// izin mengirimnya belum ada saat itu.
    pub fn unoffered_drafts(&self) -> Result<Vec<Draft>, StoreError> {
        let Some(chat) = live_chat(&self.conn)?.filter(|chat| chat.is_in_charge) else {
            return Ok(Vec::new());
        };
        let mut statement = self.conn.prepare_cached(
            "SELECT w.id FROM chat_orders c JOIN tasks t ON t.id = c.task_id AND t.status = 'review' \
               AND t.deleted_at_ms IS NULL \
             JOIN chat_managers g ON g.pairing_id = c.pairing_id AND g.proof_id = c.proof_id \
             JOIN work_results w ON w.id = (SELECT id FROM work_results WHERE task_id = t.id \
               ORDER BY queued_at_ms DESC, id DESC LIMIT 1) \
             WHERE c.pairing_id = ?1 AND EXISTS (SELECT 1 FROM telegram_outbox o WHERE o.pairing_id = c.pairing_id AND o.status = 'sent' \
               AND o.report_redacted_json ->> '$.about.kind' = 'result' \
               AND o.report_redacted_json ->> '$.about.run_id' = w.id) \
             AND NOT EXISTS (SELECT 1 FROM chat_buttons b WHERE b.subject_id = w.id AND b.act IN ('send_reply','drop_reply')) \
             ORDER BY w.finished_at_ms, w.id",
        )?;
        let ids =
            statement.query_map([&chat.id], |row| row.get::<_, String>(0))?.collect::<Result<Vec<_>, _>>()?;
        let mut drafts = Vec::new();
        for id in ids {
            drafts.extend(draft_of(&self.conn, &id)?);
        }
        Ok(drafts)
    }

    /// Mengirim lagi pesan balasannya, sekarang dengan tombol. Satu kali untuk tiap izin. Isinya sudah ada di chat itu.
    pub fn offer_draft(&self, by: &Actor<'_>, draft: &Draft) -> Result<bool, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let chat = managing(&tx, by)?;
        let grant = targets(&tx)?.into_iter().find(|grant| grant.id == draft.target_id);
        let version = grant.ok_or(StoreError::Missing)?.version;
        let key = format!("draft:{}:{version}", draft.result_run_id);
        let is_new = queue_result(&tx, &chat, &draft.result_run_id, &key, true, by.now_ms)?;
        tx.commit()?;
        Ok(is_new)
    }

    /// Menyetujui hasil yang balasannya sudah terkirim, atas nama yang menekan tombolnya, dan mengarsipkan workflow
    /// yang mengirimnya supaya tidak bisa diajukan lagi. Tinjauan orangnya atas balasan yang belum pasti terkirim juga
    /// menjawab apakah balasan itu terkirim. `true` bila ada tugas yang ditutup.
    pub fn close_replies(&self, by: &Actor<'_>) -> Result<bool, StoreError> {
        let unsure = self
            .conn
            .prepare_cached(
                "SELECT o.run_id, v.decision = 'approved' FROM chat_replies o \
                 JOIN workflow_runs r ON r.id = o.run_id AND r.status = 'needs_confirmation' AND r.requested_by = ?1 \
                 JOIN task_reviews v ON v.run_id = o.result_run_id",
            )?
            .query_map([by.principal_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<(String, bool)>, _>>()?;
        for (run_id, was_sent) in &unsure {
            self.resolve_step(by, run_id, *was_sent)?;
        }
        let used = "SELECT v.workflow_id FROM chat_replies o \
                    JOIN workflow_runs r ON r.id = o.run_id AND r.finished_at_ms IS NOT NULL \
                    JOIN workflow_versions v ON v.id = r.workflow_version_id \
                    JOIN automation_workflows w ON w.id = v.workflow_id AND w.state = 'active'";
        if !self.conn.prepare_cached(used)?.exists([])? {
            return Ok(false);
        }
        let tx = self.conn.unchecked_transaction()?;
        let sent = tx
            .prepare_cached(
                "SELECT o.result_run_id, t.version FROM chat_replies o \
                 JOIN workflow_runs r ON r.id = o.run_id AND r.status = 'succeeded' AND r.requested_by = ?1 \
                 JOIN task_runs w ON w.id = o.result_run_id \
                 JOIN tasks t ON t.id = w.task_id AND t.status = 'review' AND t.deleted_at_ms IS NULL \
                 WHERE w.id = (SELECT id FROM work_results WHERE task_id = t.id \
                   ORDER BY queued_at_ms DESC, id DESC LIMIT 1)",
            )?
            .query_map([by.principal_id], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<Result<Vec<(String, i64)>, _>>()?;
        for (run_id, expected_version) in &sent {
            let (decision, note) = (Decision::Approved, "");
            let review =
                NewReview { run_id: run_id.as_str(), expected_version: *expected_version, decision, note };
            self.review_in(&tx, by, &review)?;
        }
        tx.execute(
            &format!(
                "UPDATE automation_workflows SET state = 'archived', active_version_id = NULL, version = version + 1, \
                 updated_at_ms = ?1 WHERE id IN ({used})"
            ),
            [by.now_ms],
        )?;
        tx.commit()?;
        Ok(!sent.is_empty())
    }

    /// Mengakhiri balasan yang tidak sempat mulai dikirim, atau yang izinnya berubah sesudah tombolnya ditekan.
    pub(crate) fn expire_replies(&self, now_ms: i64) -> Result<usize, StoreError> {
        let over = "id IN (SELECT o.run_id FROM chat_replies o WHERE o.pressed_at_ms < ?1 \
                      OR o.run_id NOT IN (SELECT run_id FROM button_replies)) \
                    AND NOT EXISTS (SELECT 1 FROM workflow_step_runs s \
                      WHERE s.workflow_run_id = workflow_runs.id AND s.status = 'dispatching')";
        self.end_all(over, [now_ms - SEND_MS], Denied::ApprovalExpired.as_str(), now_ms)
    }
}
