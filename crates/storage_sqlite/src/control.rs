//! Sesi Kendali AI: persetujuannya, yang dikirim ke modelnya di tiap putaran, dan langkah yang dipilihnya. Aturannya di
//! `docs/06-security.md` bagian "Kendali AI".

use cosmus_approval::{
    Action, Consent, ControlCase, Denied, Digest, Grant, Mandate, Proof, Standing, Step, StepScope,
    control_digest, standing,
};
use cosmus_domain::{
    automation::{APPROVAL_MS, ControlStatus, Purpose, SEEN_TEXT_MS},
    is_readable, new_id,
    work::{RunStatus, Template},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::json;

use crate::{
    Actor, Film, How, Input, InputKind, NewProof, RunRequest, StoreError, TaskDraft, Terms, Workspace,
    automation::{targets, write_proof},
    crew::staff,
    guests::guest,
    hex_digest,
    ledger::call_row,
    word,
    work::{insert_task, stored_task},
};

const TITLE_CHARS: usize = 80;
/// Bacaan yang ikut ke pemeriksanya, dari yang terbaru.
const READINGS_CHARS: usize = 40_000;

/// Run `k` memberi bahan: sesinya selesai, atau ada bacaannya yang masih tersimpan.
pub(crate) const GAVE_MATERIAL: &str = "(k.status = 'succeeded' OR EXISTS ( \
                                        SELECT 1 FROM control_steps s WHERE s.run_id = k.id AND s.seen_text <> ''))";

/// Sesi yang baru disetujui orangnya.
#[derive(Debug, Clone, Copy)]
pub struct NewControl<'a> {
    pub project_id: &'a str,
    pub agent_id: &'a str,
    pub mandate: &'a Mandate,
    /// Untuk cloud, digest-nya harus digest persetujuannya. Untuk agen coding, sambungannya disebut di persetujuannya.
    pub how: How<'a>,
    /// ID run yang ditampilkan dan dibuktikan orangnya.
    pub run_id: &'a str,
    pub epoch: i64,
}

/// Sesi yang sedang dikerjakan, seperti yang disetujui.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlJob {
    pub mandate: Mandate,
    pub epoch: i64,
    pub approved_at_ms: i64,
}

/// Bagaimana sebuah langkah dimulai.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Begin {
    Runs,
    /// Menunggu jawaban orangnya.
    Asks,
    /// Ditandai di layar, dan orangnya yang melakukannya.
    Shows,
    Refused(Denied),
}

/// Akhir sebuah langkah.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlEnd<'a> {
    Done {
        read: Option<&'a str>,
    },
    /// Sudah dilakukan, dan akibatnya hanya terlihat di layar.
    Unproven,
    Failed(&'a str),
    Refused(Denied),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlStep {
    pub id: String,
    pub number: usize,
    /// Kosong bila tugasnya sudah dihapus.
    pub action: Option<Action>,
    pub status: ControlStatus,
    pub code: Option<String>,
    /// Teks yang dibacanya masih tersimpan, dan ada di [`Workspace::control_text`].
    pub has_text: bool,
    pub created_at_ms: i64,
}

/// Yang dikirim ke model, atau diserahkan ke agen coding, di satu putaran. Teksnya ada di [`Workspace::control_text`] sampai masa simpannya lewat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SentRound {
    pub id: String,
    pub at_ms: i64,
    pub has_text: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlRun {
    pub run_id: String,
    pub project_id: String,
    pub task_id: String,
    /// Kosong bila tugasnya sudah dihapus.
    pub mandate: Option<Mandate>,
    pub approved_at_ms: i64,
    pub is_running: bool,
    pub status: RunStatus,
    /// Mengapa sesinya berhenti sebelum selesai.
    pub code: Option<String>,
    pub steps: Vec<ControlStep>,
    pub rounds: Vec<SentRound>,
    /// Hasil yang ditulis agennya. Kosong selama berjalan, dan bila sesinya berhenti sebelum selesai.
    pub report: Option<String>,
    pub film: Option<Film>,
}

impl Workspace {
    /// Membuat tugasnya dan memasukkan runnya ke antrean, bersama persetujuan yang baru dibuktikan orangnya. Mengembalikan
    /// ID tugasnya.
    pub fn start_control(
        &self,
        by: &Actor<'_>,
        new: &NewControl<'_>,
        proof: &NewProof<'_>,
    ) -> Result<String, StoreError> {
        new.mandate.check().map_err(|_| StoreError::InvalidText)?;
        let digest = new.mandate.digest().to_string();
        let guest_id = new.mandate.guest.as_deref();
        match new.how {
            How::Local { .. } if guest_id.is_none() => {}
            How::Guest if guest_id.is_some() => {}
            How::Cloud { run_id, digest: sent, .. } if run_id == new.run_id && sent == digest => {}
            _ => return Err(StoreError::InvalidState),
        }
        let tx = self.conn.unchecked_transaction()?;
        let begin = || {
            let wanted = &new.mandate.target;
            let target = targets(&tx)?.into_iter().find(|target| target.id == wanted.id);
            let target = target.filter(|target| target.is_enabled).ok_or(Denied::TargetDisabled)?;
            if target.version != wanted.grant_version || target.app != wanted.app {
                return Err(Denied::TargetChanged.into());
            }
            if standing(&target.app, false) == Standing::Blocked {
                return Err(Denied::TargetBlocked.into());
            }
            if active_control(&tx)?.is_some() || self.is_automating()? {
                return Err(Denied::RunActive.into());
            }
            if let Some(id) = guest_id
                && guest(&tx, id)?.is_none()
            {
                return Err(Denied::GuestRemoved.into());
            }
            let goal = new.mandate.goal.trim();
            let title = title_of(goal, &wanted.name);
            let draft = TaskDraft {
                title: &title,
                instructions: goal,
                agent_id: Some(new.agent_id),
                template: Template::General,
                waits_for: &[],
                terms: Terms::default(),
            };
            let task_id = insert_task(&tx, new.project_id, &draft, "task.created", by)?;
            staff(&tx, by, &task_id, new.agent_id)?;
            let request = RunRequest {
                task_id: &task_id,
                expected_version: stored_task(&tx, &task_id, None)?.version,
                how: new.how,
                sources: &[],
                request_key: new.run_id,
            };
            let run_id = self.enqueue_as(&tx, by, &request, Some(proof), new.run_id)?;
            // Yang keluar dari perangkat hanya yang disebut persetujuannya, jadi pengetahuan proyeknya tidak ikut.
            tx.execute("DELETE FROM run_context WHERE run_id = ?1", [&run_id])?;
            let proof_id = write_proof(&tx, by, proof, Purpose::AutomationRun, &run_id)?;
            tx.execute(
                "INSERT INTO control_sessions (run_id, target_id, mandate_json, mandate_digest, proof_id, \
                 kill_switch_epoch, approved_at_ms, guest_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    run_id,
                    wanted.id,
                    new.mandate.to_json(),
                    digest,
                    proof_id,
                    new.epoch,
                    by.now_ms,
                    guest_id
                ],
            )?;
            let details = json!({
                "task_id": task_id, "target_id": wanted.id, "mandate_digest": digest,
                "steps": new.mandate.steps, "minutes": new.mandate.minutes, "guest_id": guest_id,
                "is_recorded": new.mandate.is_recorded,
            });
            self.allowed(&tx, by, "control.start", ("run", &run_id), details)?;
            Ok(task_id)
        };
        let task_id = self.once(&tx, by, "control.start", new.run_id, &[&digest, new.project_id], begin)?;
        tx.commit()?;
        Ok(task_id)
    }

    /// Sesi yang sedang antre atau berjalan. Paling banyak satu.
    pub fn active_control(&self) -> Result<Option<String>, StoreError> {
        active_control(&self.conn)
    }

    /// Mencatat isi satu putaran untuk model di perangkat ini, sebelum modelnya dipanggil.
    pub fn send_control_round(
        &self,
        run_id: &str,
        scope: &str,
        text: &str,
        now_ms: i64,
    ) -> Result<String, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let call = call_row(&tx, run_id, Some(scope), now_ms)?;
        write_round(&tx, (&call, run_id), &hex_digest(text), text, now_ms)?;
        dispatched(&tx, &call, now_ms)?;
        tx.commit()?;
        Ok(call)
    }

    /// Seperti [`Self::dispatch_cloud_call`] untuk satu putaran. Yang disetujui adalah sesinya: tujuan, aplikasi, model,
    /// alamat, dan batasnya. `digest` adalah digest permintaannya, `text` isinya, dan `input_tokens` batas atas token
    /// masukannya.
    pub fn dispatch_control_round(
        &self,
        by: &Actor<'_>,
        run_id: &str,
        digest: &str,
        text: &str,
        input_tokens: i64,
    ) -> Result<String, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let mandate = mandate_of(&tx, run_id)?.to_string();
        let call = self.admit(&tx, by, (run_id, &mandate), input_tokens, false)?;
        write_round(&tx, (&call, run_id), digest, text, by.now_ms)?;
        dispatched(&tx, &call, by.now_ms)?;
        self.note_sent(&tx, by, run_id, &call, digest)?;
        tx.commit()?;
        Ok(call)
    }

    /// Mencatat langkah yang dipilih modelnya. Mengembalikan ID-nya.
    pub fn add_control_step(
        &self,
        run_id: &str,
        step: &Step,
        begin: Begin,
        now_ms: i64,
    ) -> Result<String, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let id = new_id();
        let (status, code) = match begin {
            Begin::Runs => (ControlStatus::Ready, None),
            Begin::Asks => (ControlStatus::Waiting, None),
            Begin::Shows => (ControlStatus::Shown, None),
            Begin::Refused(denied) => (ControlStatus::Refused, Some(denied.as_str())),
        };
        let mandate = mandate_of(&tx, run_id)?;
        let key = step.action.key().as_str();
        let text = serde_json::to_string(step).expect("langkah hanya berisi teks");
        let digest = control_digest(&mandate, &id, step).to_string();
        tx.execute(
            "INSERT INTO control_steps (id, run_id, ordinal, action_key, step_json, step_digest, status, code, \
             created_at_ms, ended_at_ms) SELECT ?1, ?2, count(*) + 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9 \
             FROM control_steps WHERE run_id = ?2",
            params![id, run_id, key, text, digest, status.as_str(), code, now_ms, code.map(|_| now_ms)],
        )?;
        let details = json!({ "step_id": id, "action": key, "status": status.as_str(), "code": code });
        self.note(&tx, None, now_ms, "control.choose", ("run", run_id), details)?;
        tx.commit()?;
        Ok(id)
    }

    /// Jawaban orangnya atas satu langkah. Menolak tidak membutuhkan bukti kehadiran.
    pub fn answer_control(
        &self,
        by: &Actor<'_>,
        step_id: &str,
        approve: bool,
        proof: Option<&NewProof<'_>>,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let (run_id, asked_at, requester): (String, i64, String) = tx
            .query_row(
                "SELECT s.run_id, s.created_at_ms, r.requested_by FROM control_steps s \
                 JOIN task_runs r ON r.id = s.run_id WHERE s.id = ?1 AND s.status = 'waiting'",
                [step_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or(StoreError::InvalidState)?;
        if requester != by.principal_id {
            return Err(Denied::ApproverNotAllowed.into());
        }
        if by.now_ms - asked_at > APPROVAL_MS {
            return Err(Denied::ApprovalExpired.into());
        }
        let proof_id = match (approve, proof) {
            (false, _) => None,
            (true, Some(proof)) => Some(write_proof(&tx, by, proof, Purpose::ExternalSend, step_id)?),
            (true, None) => return Err(Denied::PresenceRequired.into()),
        };
        let status = if approve { ControlStatus::Allowed } else { ControlStatus::Declined };
        tx.execute(
            "UPDATE control_steps SET status = ?2, answer_proof_id = ?3, answered_at_ms = ?4, \
             ended_at_ms = iif(?2 = 'declined', ?4, NULL) WHERE id = ?1",
            params![step_id, status.as_str(), proof_id, by.now_ms],
        )?;
        tx.execute(
            "UPDATE control_sessions SET waited_ms = waited_ms + ?2 WHERE run_id = ?1",
            params![run_id, (by.now_ms - asked_at).max(0)],
        )?;
        let action = if approve { "control.allow" } else { "control.decline" };
        self.allowed(&tx, by, action, ("run", &run_id), json!({ "step_id": step_id }))?;
        tx.commit()?;
        Ok(())
    }

    /// Orangnya minta lanjut dari langkah yang ditunjukkan. Tidak membutuhkan bukti kehadiran, karena tidak ada yang
    /// dijalankan.
    pub fn follow_control(&self, by: &Actor<'_>, step_id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let shown = "SELECT s.run_id, r.requested_by FROM control_steps s JOIN task_runs r ON r.id = s.run_id \
                     WHERE s.id = ?1 AND s.status = 'shown'";
        let found = tx.query_row(shown, [step_id], |row| Ok((row.get(0)?, row.get(1)?)));
        let (run_id, requester): (String, String) = found.optional()?.ok_or(StoreError::InvalidState)?;
        if requester != by.principal_id {
            return Err(Denied::ApproverNotAllowed.into());
        }
        tx.execute(
            "UPDATE control_steps SET status = 'unproven', ended_at_ms = ?2 WHERE id = ?1",
            params![step_id, by.now_ms],
        )?;
        self.allowed(&tx, by, "control.follow", ("run", &run_id), json!({ "step_id": step_id }))?;
        tx.commit()?;
        Ok(())
    }

    /// Yang dinilai gerbang untuk langkah ini, dibaca ulang dari database.
    pub fn control_case(&self, step_id: &str) -> Result<ControlCase, StoreError> {
        let row = self.conn.query_row(
            "SELECT s.run_id, s.step_json, s.step_digest, s.answer_proof_id, s.answered_at_ms, c.mandate_json, \
             c.mandate_digest, c.proof_id, c.kill_switch_epoch, c.approved_at_ms, c.waited_ms, \
             (SELECT count(*) FROM control_steps d WHERE d.run_id = s.run_id AND d.started_at_ms IS NOT NULL) \
             FROM control_steps s JOIN control_sessions c ON c.run_id = s.run_id \
             WHERE s.id = ?1 AND s.status IN ('ready','allowed')",
            [step_id],
            |row| {
                let step: (String, String) = (row.get(1)?, row.get(2)?);
                let answer: (Option<String>, Option<i64>) = (row.get(3)?, row.get(4)?);
                let mandate: (String, String, String) = (row.get(5)?, row.get(6)?, row.get(7)?);
                let times: (i64, i64, i64) = (row.get(8)?, row.get(9)?, row.get(10)?);
                Ok((row.get::<_, String>(0)?, step, answer, mandate, times, row.get(11)?))
            },
        );
        let (run_id, step, (answer_proof, answered_at), mandate, times, done) =
            row.optional()?.ok_or(StoreError::InvalidState)?;
        let (epoch, approved_at_ms, waited_ms) = times;
        let digest = |text: &str| Digest::parse(text).ok_or(StoreError::DamagedRow);
        let consent = match (answer_proof, answered_at) {
            (Some(proof), Some(at_ms)) => Some(consent_of(&self.conn, &proof, at_ms)?),
            _ => None,
        };
        let mandate_digest = digest(&mandate.1)?;
        let step_digest = digest(&step.1)?;
        let given = consent_of(&self.conn, &mandate.2, approved_at_ms)?;
        let mandate = Mandate::read(&mandate.0).map_err(|_| StoreError::DamagedRow)?;
        let grant = targets(&self.conn)?.into_iter().find(|grant| grant.id == mandate.target.id);
        let grant = grant.ok_or(StoreError::Missing)?;
        let is_guest_known = match &mandate.guest {
            Some(id) => guest(&self.conn, id)?.is_some(),
            None => false,
        };
        Ok(ControlCase {
            is_guest_known,
            run_id,
            step_id: step_id.to_owned(),
            mandate,
            mandate_digest,
            epoch,
            given,
            step: serde_json::from_str(&step.0).map_err(|_| StoreError::DamagedRow)?,
            step_digest,
            done,
            waited_ms,
            consent,
            grant: Grant {
                is_enabled: grant.is_enabled,
                version: grant.version,
                app: grant.app,
                allowed: grant.allowed,
            },
        })
    }

    /// Gerbang terakhir. Efeknya baru boleh dijalankan sesudah ini berhasil.
    pub fn dispatch_control_step(&self, scope: &StepScope, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let moved = tx.execute(
            "UPDATE control_steps SET status = 'dispatching', started_at_ms = ?3 \
             WHERE id = ?1 AND run_id = ?2 AND step_digest = ?4 AND status IN ('ready','allowed')",
            params![scope.step_run_id, scope.run_id, now_ms, scope.digest.to_string()],
        )?;
        if moved != 1 {
            return Err(StoreError::InvalidState);
        }
        let details = json!({
            "step_id": scope.step_run_id, "action": scope.step.action.key().as_str(),
            "target_id": scope.step.target.id, "scope_digest": scope.digest.to_string(),
        });
        self.note(&tx, None, now_ms, "step.dispatch", ("run", &scope.run_id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Keadaan sebuah langkah selama sesinya masih berjalan.
    pub fn control_step_status(&self, step_id: &str) -> Result<Option<ControlStatus>, StoreError> {
        let status = "SELECT s.status FROM control_steps s JOIN task_runs r ON r.id = s.run_id \
                      AND r.status = 'running' WHERE s.id = ?1";
        let mut found = self.conn.prepare_cached(status)?;
        Ok(found.query_row([step_id], |row| word(row, 0, ControlStatus::parse)).optional()?)
    }

    /// Ada sesi yang sedang berjalan.
    pub fn is_controlled(&self) -> Result<bool, StoreError> {
        Ok(other_controls(&self.conn, "")? > 0)
    }

    /// Yang sedang mengendalikan aplikasi selain sesi ini: langkah workflow yang sedang berjalan, atau sesi lain.
    pub fn other_hands(&self, run_id: &str) -> Result<usize, StoreError> {
        let steps = "SELECT count(*) FROM workflow_step_runs WHERE status = 'dispatching'";
        let steps: usize = self.conn.prepare_cached(steps)?.query_row([], |row| row.get(0))?;
        Ok(steps + other_controls(&self.conn, run_id)?)
    }

    /// Teks satu putaran atau satu bacaan. Kosong sesudah masa simpannya.
    pub fn control_text(&self, id: &str) -> Result<Option<String>, StoreError> {
        let text = "SELECT sent_text FROM control_rounds WHERE call_id = ?1 \
                    UNION ALL SELECT sent_text FROM guest_handoffs WHERE id = ?1 \
                    UNION ALL SELECT seen_text FROM control_steps WHERE id = ?1";
        let found: Option<Option<String>> =
            self.conn.prepare_cached(text)?.query_row([id], |row| row.get(0)).optional()?;
        found.ok_or(StoreError::Missing)
    }

    /// Sesi terbaru, yang masih berjalan lebih dulu.
    pub fn control_runs(&self, count: usize) -> Result<Vec<ControlRun>, StoreError> {
        let ids: Vec<String> = self
            .conn
            .prepare_cached(
                "SELECT c.run_id FROM control_sessions c JOIN task_runs r ON r.id = c.run_id \
                 ORDER BY r.status IN ('queued','running') DESC, c.approved_at_ms DESC, c.run_id DESC LIMIT ?1",
            )?
            .query_map([count], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        ids.iter().filter_map(|id| self.control_run(id).transpose()).collect()
    }

    pub fn end_control_step(
        &self,
        step_id: &str,
        end: ControlEnd<'_>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let (status, code, read) = match end {
            ControlEnd::Done { read } => (ControlStatus::Done, None, read),
            ControlEnd::Unproven => (ControlStatus::Unproven, None, None),
            ControlEnd::Failed(code) => (ControlStatus::Failed, Some(code), None),
            ControlEnd::Refused(denied) => (ControlStatus::Refused, Some(denied.as_str()), None),
        };
        let tx = self.conn.unchecked_transaction()?;
        let step: Option<(String, String)> = tx
            .query_row(
                "SELECT run_id, step_json FROM control_steps WHERE id = ?1 \
                 AND status IN ('ready','waiting','allowed','dispatching','shown')",
                [step_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (run_id, step) = step.ok_or(StoreError::InvalidState)?;
        let step: Step = serde_json::from_str(&step).map_err(|_| StoreError::DamagedRow)?;
        let read = read.map(|text| text.chars().take(step.action.read_chars()).collect::<String>());
        tx.execute(
            "UPDATE control_steps SET status = ?2, code = ?3, seen_text = ?4, ended_at_ms = ?5 WHERE id = ?1",
            params![step_id, status.as_str(), code, read, now_ms],
        )?;
        let details = json!({ "step_id": step_id, "status": status.as_str(), "code": code });
        self.note(&tx, None, now_ms, "control.step", ("run", &run_id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Kosong bila run ini bukan sesi kendali.
    pub fn control_run(&self, run_id: &str) -> Result<Option<ControlRun>, StoreError> {
        let found = self
            .conn
            .query_row(
                "SELECT t.project_id, r.task_id, c.mandate_json, c.approved_at_ms, r.status, r.error_code, s.result_text \
                 FROM control_sessions c JOIN task_runs r ON r.id = c.run_id JOIN tasks t ON t.id = r.task_id \
                 LEFT JOIN task_results s ON s.run_id = r.id WHERE c.run_id = ?1",
                [run_id],
                |row| {
                    let task: (String, String) = (row.get(0)?, row.get(1)?);
                    let session: (String, i64) = (row.get(2)?, row.get(3)?);
                    Ok((task, session, word(row, 4, RunStatus::parse)?, (row.get(5)?, row.get(6)?)))
                },
            )
            .optional()?;
        let Some(((project_id, task_id), (mandate, approved_at_ms), status, (code, report))) = found else {
            return Ok(None);
        };
        let steps = self
            .conn
            .prepare_cached(
                "SELECT id, ordinal, step_json, status, code, seen_text <> '' IS TRUE, created_at_ms FROM control_steps \
                 WHERE run_id = ?1 ORDER BY ordinal",
            )?
            .query_map([run_id], step_at)?
            .collect::<Result<_, _>>()?;
        let rounds = self
            .conn
            .prepare_cached(
                "SELECT call_id, sent_at_ms, sent_text IS NOT NULL FROM control_rounds WHERE run_id = ?1 \
                 UNION ALL SELECT id, sent_at_ms, sent_text IS NOT NULL FROM guest_handoffs WHERE run_id = ?1 \
                 ORDER BY 2, 1",
            )?
            .query_map([run_id], |row| Ok(SentRound { id: row.get(0)?, at_ms: row.get(1)?, has_text: row.get(2)? }))?
            .collect::<Result<_, _>>()?;
        Ok(Some(ControlRun {
            run_id: run_id.to_owned(),
            project_id,
            task_id,
            mandate: Mandate::read(&mandate).ok(),
            approved_at_ms,
            is_running: matches!(status, RunStatus::Queued | RunStatus::Running),
            status,
            code,
            steps,
            rounds,
            report,
            film: self.film(run_id)?,
        }))
    }
}

fn step_at(row: &Row<'_>) -> rusqlite::Result<ControlStep> {
    let step: Option<Step> = serde_json::from_str(&row.get::<_, String>(2)?).ok();
    Ok(ControlStep {
        id: row.get(0)?,
        number: row.get(1)?,
        action: step.map(|step| step.action),
        status: word(row, 3, ControlStatus::parse)?,
        code: row.get(4)?,
        has_text: row.get(5)?,
        created_at_ms: row.get(6)?,
    })
}

/// Baris pertama tujuannya. Nama aplikasinya disebut bila tujuannya tidak menyebutnya.
pub(crate) fn title_of(goal: &str, app: &str) -> String {
    let is_shown = |c: &char| *c == ' ' || is_readable(&c.to_string(), 1);
    let first = goal.lines().next().unwrap_or_default().replace('\t', " ");
    let first: String = first.chars().filter(is_shown).collect();
    let first = first.trim();
    let title = if first.to_lowercase().contains(&app.to_lowercase()) {
        first.to_owned()
    } else {
        format!("{app}: {first}")
    };
    if title.chars().count() <= TITLE_CHARS {
        return title;
    }
    let cut: String = title.chars().take(TITLE_CHARS - 1).collect();
    format!("{}…", cut.trim_end())
}

fn mandate_of(conn: &Connection, run_id: &str) -> Result<Digest, StoreError> {
    let digest: Option<String> = conn
        .prepare_cached("SELECT mandate_digest FROM control_sessions WHERE run_id = ?1")?
        .query_row([run_id], |row| row.get(0))
        .optional()?;
    Digest::parse(&digest.ok_or(StoreError::InvalidState)?).ok_or(StoreError::DamagedRow)
}

fn active_control(conn: &Connection) -> Result<Option<String>, StoreError> {
    let active = "SELECT c.run_id FROM control_sessions c JOIN task_runs r ON r.id = c.run_id \
                  WHERE r.status IN ('queued','running') LIMIT 1";
    Ok(conn.prepare_cached(active)?.query_row([], |row| row.get(0)).optional()?)
}

/// Sesi kendali lain yang sedang berjalan.
pub(crate) fn other_controls(conn: &Connection, run_id: &str) -> Result<usize, StoreError> {
    let others = "SELECT count(*) FROM control_sessions c JOIN task_runs r ON r.id = c.run_id \
                  WHERE r.status = 'running' AND r.id <> ?1";
    Ok(conn.prepare_cached(others)?.query_row([run_id], |row| row.get(0))?)
}

pub(crate) fn job_of(conn: &Connection, run_id: &str) -> Result<Option<ControlJob>, StoreError> {
    let found: Option<(String, i64, i64)> = conn
        .prepare_cached(
            "SELECT mandate_json, kill_switch_epoch, approved_at_ms FROM control_sessions WHERE run_id = ?1",
        )?
        .query_row([run_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .optional()?;
    let Some((mandate, epoch, approved_at_ms)) = found else { return Ok(None) };
    let mandate = Mandate::read(&mandate).map_err(|_| StoreError::DamagedRow)?;
    Ok(Some(ControlJob { mandate, epoch, approved_at_ms }))
}

/// Yang dibaca sesi kendali terakhir tugas ini, untuk agen yang memeriksa atau memperbaiki hasilnya. Teks yang sudah
/// lewat masa simpannya tidak ikut.
pub(crate) fn readings(conn: &Connection, task_id: &str) -> Result<Vec<Input>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT s.step_json, s.ordinal, s.seen_text FROM control_steps s WHERE s.seen_text <> '' AND s.run_id = ( \
           SELECT c.run_id FROM control_sessions c JOIN task_runs r ON r.id = c.run_id WHERE r.task_id = ?1 \
           ORDER BY r.queued_at_ms DESC, r.id DESC LIMIT 1) ORDER BY s.ordinal DESC",
    )?;
    let rows = statement.query_map([task_id], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, usize>(1)?, row.get::<_, String>(2)?))
    })?;
    let (mut room, mut readings) = (READINGS_CHARS, Vec::new());
    for row in rows {
        let (step, number, text) = row?;
        let step: Step = serde_json::from_str(&step).map_err(|_| StoreError::DamagedRow)?;
        let size = text.chars().count();
        if size > room {
            break;
        }
        room -= size;
        let label = match &step.action {
            Action::ScreenTour { names, .. } => format!("{} › {}", step.target.name, names.join(", ")),
            _ => format!("{} · langkah {number}", step.target.name),
        };
        readings.push(Input { label, text, kind: InputKind::Reading { is_cut: false, ends_newest: false } });
    }
    readings.reverse();
    Ok(readings)
}

/// Menutup langkah yang ditinggal runnya. Yang sudah dikirim ke aplikasinya mungkin sudah terjadi.
pub(crate) fn close_steps(tx: &Connection, run_id: &str, now_ms: i64) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE control_steps SET status = iif(status = 'dispatching', 'unproven', 'failed'), \
         code = coalesce(code, 'ended'), ended_at_ms = ?2 \
         WHERE run_id = ?1 AND status IN ('ready','waiting','allowed','dispatching','shown')",
        params![run_id, now_ms],
    )?;
    Ok(())
}

/// Tulisan dari aplikasi lain dihapus sesudah masa simpannya, sama dengan bacaan workflow.
pub(crate) fn purge(tx: &Connection, now_ms: i64) -> Result<usize, StoreError> {
    let before = now_ms - SEEN_TEXT_MS;
    let sent = tx.execute(
        "UPDATE control_rounds SET sent_text = NULL WHERE sent_text IS NOT NULL AND sent_at_ms < ?1",
        [before],
    )?;
    let handed = tx.execute(
        "UPDATE guest_handoffs SET sent_text = NULL WHERE sent_text IS NOT NULL AND sent_at_ms < ?1",
        [before],
    )?;
    let seen = tx.execute(
        "UPDATE control_steps SET seen_text = NULL WHERE seen_text IS NOT NULL AND ended_at_ms < ?1",
        [before],
    )?;
    Ok(sent + handed + seen)
}

fn write_round(
    tx: &Connection,
    (call, run_id): (&str, &str),
    digest: &str,
    text: &str,
    now_ms: i64,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO control_rounds (call_id, run_id, sent_digest, sent_text, sent_at_ms) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![call, run_id, digest, text, now_ms],
    )?;
    Ok(())
}

pub(crate) fn dispatched(tx: &Connection, call: &str, now_ms: i64) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE model_calls SET status = 'dispatched', dispatched_at_ms = ?2 WHERE id = ?1",
        params![call, now_ms],
    )?;
    Ok(())
}

pub(crate) fn consent_of(conn: &Connection, proof_id: &str, at_ms: i64) -> Result<Consent, StoreError> {
    let proof = conn.query_row(
        "SELECT purpose, subject_id, principal_id, session_id, verified_at_ms, expires_at_ms \
         FROM presence_proofs WHERE id = ?1",
        [proof_id],
        |row| {
            Ok(Proof {
                purpose: word(row, 0, Purpose::parse)?,
                subject: row.get(1)?,
                principal_id: row.get(2)?,
                session_id: row.get(3)?,
                verified_at_ms: row.get(4)?,
                expires_at_ms: row.get(5)?,
            })
        },
    )?;
    let (principal_id, session_id) = (proof.principal_id.clone(), proof.session_id.clone());
    Ok(Consent { principal_id, session_id, at_ms, proof })
}
