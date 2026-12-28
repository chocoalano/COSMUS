//! Connectors: layanan yang dihubungkan orangnya, alatnya, dan pekerjaan yang memakainya. Tokennya hanya ada di vault OS.
//! Aturannya di `docs/06-security.md` bagian "Connectors".

use cosmus_approval::{
    Barred, CallCase, CallScope, Digest, Door, Mission, Tool, ToolGrant, call_digest, same_call,
};
use cosmus_domain::{
    address::BaseUrl,
    automation::{APPROVAL_MS, LABEL_CHARS, Purpose, SEEN_TEXT_MS},
    connector::{CONNECTORS, CallStatus, SignIn, TOOLS, ToolUse},
    is_readable, new_id,
    work::{RunStatus, Template},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

use crate::{
    Actor, How, Input, InputKind, NewProof, RunRequest, SentRound, StoreError, TaskDraft, Terms, Workspace,
    automation::write_proof,
    control::{consent_of, dispatched, title_of},
    crew::staff,
    hex_digest,
    ledger::call_row,
    word,
    work::{insert_task, stored_task},
};

/// Jawaban yang ikut ke pemeriksanya, dari yang terbaru.
const REPLIES_CHARS: usize = 40_000;

/// Run `k` memberi bahan: pekerjaannya selesai, atau ada jawaban yang masih tersimpan.
pub(crate) const GAVE_REPLIES: &str = "(k.status = 'succeeded' OR EXISTS ( \
                                       SELECT 1 FROM connector_calls s WHERE s.run_id = k.id AND s.reply_text <> ''))";

#[derive(Debug, Clone, Copy)]
pub struct NewConnector<'a> {
    pub id: &'a str,
    pub name: &'a str,
    pub address: &'a BaseUrl,
    pub sign_in: SignIn,
    /// Nama entri di vault OS, bukan tokennya.
    pub secret_ref: &'a str,
}

/// Mengapa sebuah alat mati.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolNews {
    /// Orangnya sudah memilih untuk alat ini seperti adanya sekarang.
    Known,
    New,
    /// Keterangan atau bentuk isiannya berubah sesudah dipilih.
    Changed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConnectorTool {
    pub tool: Tool,
    pub choice: ToolUse,
    pub news: ToolNews,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connector {
    pub id: String,
    pub name: String,
    pub address: BaseUrl,
    pub sign_in: SignIn,
    pub version: u32,
    /// Mengapa sekarang tidak bisa dipakai.
    pub trouble: Option<String>,
    /// Alat yang bentuknya belum didukung.
    pub left_out: usize,
    /// Kosong bila daftar alatnya belum pernah dibaca.
    pub tools_at_ms: Option<i64>,
    pub tools: Vec<ConnectorTool>,
}

impl Connector {
    pub fn door(&self) -> Door {
        Door {
            id: self.id.clone(),
            name: self.name.clone(),
            host: self.address.host().to_owned(),
            path: self.address.path().to_owned(),
            version: self.version,
        }
    }

    /// Ada alat yang bisa dipakai sekarang.
    pub fn is_ready(&self) -> bool {
        self.trouble.is_none() && self.tools.iter().any(|tool| tool.choice != ToolUse::Off)
    }
}

/// Pilihan baru orangnya untuk alat yang dilihatnya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolChoice {
    pub name: String,
    pub digest: Digest,
    pub choice: ToolUse,
}

/// Pekerjaan yang baru disetujui orangnya.
#[derive(Debug, Clone, Copy)]
pub struct NewMission<'a> {
    pub project_id: &'a str,
    pub agent_id: &'a str,
    pub mission: &'a Mission,
    /// Hanya model lokal atau cloud. Untuk cloud, digest-nya harus digest persetujuannya.
    pub how: How<'a>,
    /// ID run yang ditampilkan dan dibuktikan orangnya.
    pub run_id: &'a str,
    pub epoch: i64,
}

/// Pekerjaan yang sedang berjalan, seperti yang disetujui.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionJob {
    pub mission: Mission,
    pub epoch: i64,
    pub approved_at_ms: i64,
}

/// Bagaimana sebuah panggilan dimulai.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallBegin {
    Runs,
    /// Menunggu jawaban orangnya.
    Asks,
    Refused(Barred),
}

/// Akhir sebuah panggilan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServiceEnd<'a> {
    /// `code` terisi bila alatnya sendiri melaporkan kegagalan.
    Done {
        reply: &'a str,
        code: Option<&'a str>,
    },
    /// Pasti tidak terjadi.
    Failed(&'a str),
    /// Sudah dikirim, dan jawabannya tidak diterima.
    Unsure(&'a str),
    Refused(Barred),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionCall {
    pub id: String,
    pub number: usize,
    pub connector_id: String,
    pub tool: String,
    /// Kosong bila tugasnya sudah dihapus.
    pub arguments: Value,
    pub status: CallStatus,
    pub code: Option<String>,
    /// Jawabannya masih tersimpan, dan ada di [`Workspace::mission_text`].
    pub has_text: bool,
    /// Panggilan yang sama persis pernah dikirim di pekerjaan lain, dan hasilnya belum pasti.
    pub is_repeat: bool,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MissionRun {
    pub run_id: String,
    pub project_id: String,
    pub task_id: String,
    /// Kosong bila tugasnya sudah dihapus.
    pub mission: Option<Mission>,
    pub approved_at_ms: i64,
    pub is_running: bool,
    pub status: RunStatus,
    /// Mengapa pekerjaannya berhenti sebelum selesai.
    pub code: Option<String>,
    pub calls: Vec<MissionCall>,
    pub rounds: Vec<SentRound>,
    /// Hasil yang ditulis agennya. Kosong selama berjalan, dan bila pekerjaannya berhenti sebelum selesai.
    pub report: Option<String>,
}

impl MissionRun {
    /// Nama connectornya saat disetujui.
    pub fn name_of(&self, connector_id: &str) -> Option<&str> {
        self.mission.as_ref()?.door(connector_id).map(|door| door.name.as_str())
    }
}

// Layanannya

impl Workspace {
    /// `proof` adalah bukti kehadiran untuk ID ini. Daftar alatnya dibaca sesudahnya.
    pub fn connect_service(
        &self,
        by: &Actor<'_>,
        new: &NewConnector<'_>,
        proof: &NewProof<'_>,
    ) -> Result<(), StoreError> {
        if !is_readable(new.name, LABEL_CHARS) {
            return Err(StoreError::InvalidTitle);
        }
        let tx = self.conn.unchecked_transaction()?;
        let address = new.address.to_string();
        let known: Vec<String> = tx
            .prepare_cached("SELECT address FROM connectors WHERE removed_at_ms IS NULL")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        if known.contains(&address) {
            return Err(StoreError::AlreadyConnected);
        }
        if known.len() >= CONNECTORS {
            return Err(StoreError::InvalidState);
        }
        let proof_id = write_proof(&tx, by, proof, Purpose::GrantTarget, new.id)?;
        tx.execute(
            "INSERT INTO connectors (id, name, address, sign_in, secret_ref, proof_id, created_at_ms, updated_at_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
            params![new.id, new.name, address, new.sign_in.as_str(), new.secret_ref, proof_id, by.now_ms],
        )?;
        let details = json!({ "address": address, "sign_in": new.sign_in.as_str(), "method": proof.method });
        self.allowed(&tx, by, "connector.add", ("connector", new.id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Yang masih terhubung, menurut namanya.
    pub fn connectors(&self) -> Result<Vec<Connector>, StoreError> {
        connectors(&self.conn)
    }

    /// Nama entri tokennya di vault. Hanya untuk connector yang masih terhubung.
    pub fn connector_secret(&self, id: &str) -> Result<String, StoreError> {
        let secret = "SELECT secret_ref FROM connectors WHERE id = ?1 AND removed_at_ms IS NULL";
        self.conn.query_row(secret, [id], |row| row.get(0)).optional()?.ok_or(StoreError::Missing)
    }

    /// Orangnya baru masuk, mungkin dengan akun lain. Pekerjaan yang disetujui untuk akun sebelumnya berhenti.
    pub fn connector_signed_in(&self, by: &Actor<'_>, id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let moved = tx.execute(
            "UPDATE connectors SET version = version + 1, trouble = NULL, updated_at_ms = ?2 \
             WHERE id = ?1 AND removed_at_ms IS NULL",
            params![id, by.now_ms],
        )?;
        if moved != 1 {
            return Err(StoreError::Missing);
        }
        self.allowed(&tx, by, "connector.sign_in", ("connector", id), json!({}))?;
        tx.commit()?;
        Ok(())
    }

    /// Mengapa connectornya sekarang tidak bisa dipakai. Kosong bila sudah bisa lagi.
    pub fn trouble_connector(&self, id: &str, code: Option<&str>, now_ms: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE connectors SET trouble = ?2, updated_at_ms = ?3 \
             WHERE id = ?1 AND removed_at_ms IS NULL AND trouble IS NOT ?2",
            params![id, code, now_ms],
        )?;
        Ok(())
    }

    /// Mengganti daftar alatnya dengan yang baru dibaca dari servernya. Alat yang sama tetap memakai pilihannya. Yang baru
    /// dan yang berubah mati, kecuali pada pembacaan pertama: yang tidak terlarang ditanyakan.
    pub fn save_connector_tools(
        &self,
        id: &str,
        tools: &[Tool],
        left_out: usize,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let is_first: Option<bool> = tx
            .query_row(
                "SELECT tools_at_ms IS NULL FROM connectors WHERE id = ?1 AND removed_at_ms IS NULL",
                [id],
                |row| row.get(0),
            )
            .optional()?;
        let is_first = is_first.ok_or(StoreError::Missing)?;
        let names: Vec<_> = tools.iter().take(TOOLS).map(|tool| tool.name.as_str()).collect();
        tx.execute(
            "DELETE FROM connector_tools WHERE connector_id = ?1 AND name NOT IN (SELECT value FROM json_each(?2))",
            params![id, json!(names).to_string()],
        )?;
        for (ordinal, tool) in (1..).zip(tools.iter().take(TOOLS)) {
            let digest = tool.digest().to_string();
            let known: Option<String> = tx
                .query_row(
                    "SELECT tool_digest FROM connector_tools WHERE connector_id = ?1 AND name = ?2",
                    params![id, tool.name],
                    |row| row.get(0),
                )
                .optional()?;
            let text = serde_json::to_string(tool).expect("alat hanya berisi JSON");
            if known.is_none() {
                let asks = is_first && !tool.is_forbidden();
                let choice = if asks { ToolUse::Ask } else { ToolUse::Off };
                tx.execute(
                    "INSERT INTO connector_tools (connector_id, name, ordinal, tool_json, tool_digest, choice, \
                     chosen_digest) VALUES (?1, ?2, ?3, ?4, ?5, ?6, iif(?6 = 'ask', ?5, NULL))",
                    params![id, tool.name, ordinal, text, digest, choice.as_str()],
                )?;
                continue;
            }
            if known.as_ref() != Some(&digest) {
                tx.execute(
                    "UPDATE connector_tools SET tool_json = ?3, tool_digest = ?4, choice = 'off' \
                     WHERE connector_id = ?1 AND name = ?2",
                    params![id, tool.name, text, digest],
                )?;
            }
            tx.execute(
                "UPDATE connector_tools SET ordinal = ?3 WHERE connector_id = ?1 AND name = ?2",
                params![id, tool.name, ordinal],
            )?;
        }
        let left_out = left_out + tools.len().saturating_sub(TOOLS);
        tx.execute(
            "UPDATE connectors SET tools_at_ms = ?2, left_out = ?3, trouble = NULL, updated_at_ms = ?2 WHERE id = ?1",
            params![id, now_ms, left_out],
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Menyimpan pilihan orangnya. Yang baru boleh jalan sendiri membutuhkan `proof` untuk connector ini, dan alat yang
    /// berubah sejak dilihatnya ditolak.
    pub fn choose_tools(
        &self,
        by: &Actor<'_>,
        id: &str,
        choices: &[ToolChoice],
        proof: Option<&NewProof<'_>>,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let connector = connectors(&tx)?.into_iter().find(|connector| connector.id == id);
        let connector = connector.ok_or(StoreError::Missing)?;
        let proof_id =
            proof.map(|proof| write_proof(&tx, by, proof, Purpose::GrantTarget, id)).transpose()?;
        let mut changed = Vec::new();
        for ToolChoice { name, digest, choice } in choices {
            let known = connector.tools.iter().find(|known| known.tool.name == *name);
            let known = known.filter(|known| known.tool.digest() == *digest).ok_or(Barred::ToolChanged)?;
            if *choice != ToolUse::Off && known.tool.is_forbidden() {
                return Err(Barred::ToolForbidden.into());
            }
            let is_newly_running = *choice == ToolUse::Runs && known.choice != ToolUse::Runs;
            if is_newly_running && !known.tool.may_run() {
                return Err(Barred::ToolForbidden.into());
            }
            if is_newly_running && proof_id.is_none() {
                return Err(Barred::PresenceRequired.into());
            }
            tx.execute(
                "UPDATE connector_tools SET choice = ?3, chosen_digest = tool_digest, chosen_at_ms = ?4, \
                 proof_id = iif(?5, ?6, proof_id) WHERE connector_id = ?1 AND name = ?2",
                params![id, name, choice.as_str(), by.now_ms, is_newly_running, proof_id],
            )?;
            changed.push(json!({ "tool": name, "choice": choice.as_str() }));
        }
        self.allowed(&tx, by, "connector.tools", ("connector", id), json!({ "tools": changed }))?;
        tx.commit()?;
        Ok(())
    }

    /// Melepas connectornya. Tokennya harus sudah dihapus dari vault. Pekerjaan yang memakainya berhenti di gerbangnya.
    pub fn remove_connector(&self, by: &Actor<'_>, id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM connector_tools WHERE connector_id = ?1", [id])?;
        let moved = tx.execute(
            "UPDATE connectors SET removed_at_ms = ?2, updated_at_ms = ?2 WHERE id = ?1 AND removed_at_ms IS NULL",
            params![id, by.now_ms],
        )?;
        if moved != 1 {
            return Err(StoreError::Missing);
        }
        self.allowed(&tx, by, "connector.remove", ("connector", id), json!({}))?;
        tx.commit()?;
        Ok(())
    }
}

fn connectors(conn: &Connection) -> Result<Vec<Connector>, StoreError> {
    let mut found = conn.prepare_cached(
        "SELECT id, name, address, sign_in, version, trouble, left_out, tools_at_ms FROM connectors \
         WHERE removed_at_ms IS NULL ORDER BY name COLLATE NOCASE, id",
    )?;
    let rows = found.query_map([], |row| {
        let connector = Connector {
            id: row.get(0)?,
            name: row.get(1)?,
            address: word(row, 2, |text| BaseUrl::parse(text).ok())?,
            sign_in: word(row, 3, SignIn::parse)?,
            version: row.get(4)?,
            trouble: row.get(5)?,
            left_out: row.get(6)?,
            tools_at_ms: row.get(7)?,
            tools: Vec::new(),
        };
        Ok(connector)
    })?;
    let mut connectors: Vec<Connector> = rows.collect::<Result<_, _>>()?;
    for connector in &mut connectors {
        connector.tools = tools_of(conn, &connector.id)?;
    }
    Ok(connectors)
}

fn tools_of(conn: &Connection, connector_id: &str) -> Result<Vec<ConnectorTool>, StoreError> {
    let mut found = conn.prepare_cached(
        "SELECT tool_json, choice, chosen_digest, tool_digest FROM connector_tools WHERE connector_id = ?1 \
         ORDER BY ordinal, name",
    )?;
    let rows = found.query_map([connector_id], |row| {
        let (tool, choice) = (row.get::<_, String>(0)?, word(row, 1, ToolUse::parse)?);
        Ok((tool, choice, row.get::<_, Option<String>>(2)?, row.get::<_, String>(3)?))
    })?;
    rows.map(|row| {
        let (tool, choice, chosen, digest) = row?;
        let tool: Tool = serde_json::from_str(&tool).map_err(|_| StoreError::DamagedRow)?;
        if tool.digest().to_string() != digest {
            return Err(StoreError::DamagedRow);
        }
        let news = match chosen {
            None => ToolNews::New,
            Some(chosen) if chosen == digest => ToolNews::Known,
            Some(_) => ToolNews::Changed,
        };
        Ok(ConnectorTool { tool, choice, news })
    })
    .collect()
}

// Pekerjaannya

impl Workspace {
    /// Membuat tugasnya dan memasukkan runnya ke antrean, bersama persetujuan yang baru dibuktikan orangnya. Mengembalikan
    /// ID tugasnya.
    pub fn start_mission(
        &self,
        by: &Actor<'_>,
        new: &NewMission<'_>,
        proof: &NewProof<'_>,
    ) -> Result<String, StoreError> {
        new.mission.check().map_err(|_| StoreError::InvalidText)?;
        let digest = new.mission.digest().to_string();
        match new.how {
            How::Local { .. } => {}
            How::Cloud { run_id, digest: sent, .. } if run_id == new.run_id && sent == digest => {}
            How::Rules | How::Guest | How::Cloud { .. } => return Err(StoreError::InvalidState),
        }
        let tx = self.conn.unchecked_transaction()?;
        let begin = || {
            let known = connectors(&tx)?;
            for door in &new.mission.doors {
                let found = known.iter().find(|connector| connector.id == door.id);
                let found = found.ok_or(Barred::ConnectorOff)?;
                if found.door() != *door {
                    return Err(Barred::ConnectorChanged.into());
                }
                if !found.is_ready() {
                    return Err(Barred::ToolOff.into());
                }
            }
            let goal = new.mission.goal.trim();
            let title = title_of(goal, &new.mission.doors[0].name);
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
                "INSERT INTO connector_missions (run_id, mission_json, mission_digest, proof_id, kill_switch_epoch, \
                 approved_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![run_id, new.mission.to_json(), digest, proof_id, new.epoch, by.now_ms],
            )?;
            let doors: Vec<_> = new.mission.doors.iter().map(|door| door.id.as_str()).collect();
            let details = json!({
                "task_id": task_id, "connectors": doors, "mission_digest": digest,
                "calls": new.mission.calls, "minutes": new.mission.minutes,
            });
            self.allowed(&tx, by, "connector.start", ("run", &run_id), details)?;
            Ok(task_id)
        };
        let task_id = self.once(&tx, by, "connector.start", new.run_id, &[&digest, new.project_id], begin)?;
        tx.commit()?;
        Ok(task_id)
    }

    /// Mencatat isi satu putaran untuk model di perangkat ini, sebelum modelnya dipanggil.
    pub fn send_mission_round(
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

    /// Seperti [`Self::dispatch_control_round`], untuk pekerjaan dengan connector.
    pub fn dispatch_mission_round(
        &self,
        by: &Actor<'_>,
        run_id: &str,
        digest: &str,
        text: &str,
        input_tokens: i64,
    ) -> Result<String, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let mission = mission_digest(&tx, run_id)?.to_string();
        let call = self.admit(&tx, by, (run_id, &mission), input_tokens, false)?;
        write_round(&tx, (&call, run_id), digest, text, by.now_ms)?;
        dispatched(&tx, &call, by.now_ms)?;
        self.note_sent(&tx, by, run_id, &call, digest)?;
        tx.commit()?;
        Ok(call)
    }

    /// Mencatat panggilan yang dipilih modelnya. Mengembalikan ID-nya.
    pub fn add_mission_call(
        &self,
        run_id: &str,
        (door, tool, arguments): (&Door, &str, &Value),
        begin: CallBegin,
        now_ms: i64,
    ) -> Result<String, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let id = new_id();
        let (status, code) = match begin {
            CallBegin::Runs => (CallStatus::Ready, None),
            CallBegin::Asks => (CallStatus::Waiting, None),
            CallBegin::Refused(barred) => (CallStatus::Refused, Some(barred.as_str())),
        };
        let digest = call_digest(&mission_digest(&tx, run_id)?, &id, door, tool, arguments).to_string();
        let same = same_call(&door.id, tool, arguments).to_string();
        tx.execute(
            "INSERT INTO connector_calls (id, run_id, ordinal, connector_id, tool, arguments_json, call_digest, \
             same_digest, status, code, created_at_ms, ended_at_ms) \
             SELECT ?1, ?2, count(*) + 1, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11 FROM connector_calls WHERE run_id = ?2",
            params![
                id,
                run_id,
                door.id,
                tool,
                arguments.to_string(),
                digest,
                same,
                status.as_str(),
                code,
                now_ms,
                code.map(|_| now_ms)
            ],
        )?;
        let details = json!({
            "call_id": id, "connector_id": door.id, "tool": tool, "status": status.as_str(), "code": code,
        });
        self.note(&tx, None, now_ms, "connector.choose", ("run", run_id), details)?;
        tx.commit()?;
        Ok(id)
    }

    /// Jawaban orangnya atas satu panggilan. Menolak tidak membutuhkan bukti kehadiran.
    pub fn answer_mission_call(
        &self,
        by: &Actor<'_>,
        call_id: &str,
        approve: bool,
        proof: Option<&NewProof<'_>>,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let (run_id, asked_at, requester): (String, i64, String) = tx
            .query_row(
                "SELECT s.run_id, s.created_at_ms, r.requested_by FROM connector_calls s \
                 JOIN task_runs r ON r.id = s.run_id WHERE s.id = ?1 AND s.status = 'waiting'",
                [call_id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or(StoreError::InvalidState)?;
        if requester != by.principal_id {
            return Err(Barred::ApproverNotAllowed.into());
        }
        if by.now_ms - asked_at > APPROVAL_MS {
            return Err(Barred::AnswerExpired.into());
        }
        let proof_id = match (approve, proof) {
            (false, _) => None,
            (true, Some(proof)) => Some(write_proof(&tx, by, proof, Purpose::ExternalSend, call_id)?),
            (true, None) => return Err(Barred::PresenceRequired.into()),
        };
        let status = if approve { CallStatus::Allowed } else { CallStatus::Declined };
        tx.execute(
            "UPDATE connector_calls SET status = ?2, answer_proof_id = ?3, answered_at_ms = ?4, \
             ended_at_ms = iif(?2 = 'declined', ?4, NULL) WHERE id = ?1",
            params![call_id, status.as_str(), proof_id, by.now_ms],
        )?;
        tx.execute(
            "UPDATE connector_missions SET waited_ms = waited_ms + ?2 WHERE run_id = ?1",
            params![run_id, (by.now_ms - asked_at).max(0)],
        )?;
        let action = if approve { "connector.allow" } else { "connector.decline" };
        self.allowed(&tx, by, action, ("run", &run_id), json!({ "call_id": call_id }))?;
        tx.commit()?;
        Ok(())
    }

    /// Yang dinilai gerbang untuk panggilan ini, dibaca ulang dari database.
    pub fn call_case(&self, call_id: &str) -> Result<CallCase, StoreError> {
        let found = self.conn.query_row(
            "SELECT s.run_id, s.connector_id, s.tool, s.arguments_json, s.call_digest, s.answer_proof_id, \
             s.answered_at_ms, m.mission_json, m.mission_digest, m.proof_id, m.kill_switch_epoch, m.approved_at_ms, \
             m.waited_ms, \
             (SELECT count(*) FROM connector_calls d WHERE d.run_id = s.run_id AND d.started_at_ms IS NOT NULL), \
             EXISTS (SELECT 1 FROM connector_calls d WHERE d.run_id = s.run_id AND d.same_digest = s.same_digest \
               AND d.status = 'unsure') \
             FROM connector_calls s JOIN connector_missions m ON m.run_id = s.run_id \
             WHERE s.id = ?1 AND s.status IN ('ready','allowed')",
            [call_id],
            |row| {
                let texts: [String; 5] = [row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?];
                let answer: (Option<String>, Option<i64>) = (row.get(5)?, row.get(6)?);
                let mission: [String; 3] = [row.get(7)?, row.get(8)?, row.get(9)?];
                let times: [i64; 3] = [row.get(10)?, row.get(11)?, row.get(12)?];
                Ok((texts, answer, mission, times, (row.get(13)?, row.get(14)?)))
            },
        );
        let (texts, answer, mission, times, (sent, is_unsure)) =
            found.optional()?.ok_or(StoreError::InvalidState)?;
        let [run_id, connector_id, tool, arguments, digest] = texts;
        let ([mission, mission_digest, given], [epoch, approved_at_ms, waited_ms]) = (mission, times);
        let parsed = |text: &str| Digest::parse(text).ok_or(StoreError::DamagedRow);
        let consent = match answer {
            (Some(proof), Some(at_ms)) => Some(consent_of(&self.conn, &proof, at_ms)?),
            _ => None,
        };
        Ok(CallCase {
            call_id: call_id.to_owned(),
            mission: Mission::read(&mission).map_err(|_| StoreError::DamagedRow)?,
            mission_digest: parsed(&mission_digest)?,
            epoch,
            given: consent_of(&self.conn, &given, approved_at_ms)?,
            waited_ms,
            grant: self.tool_grant(&connector_id, &tool)?,
            tool,
            arguments: serde_json::from_str(&arguments).map_err(|_| StoreError::DamagedRow)?,
            call_digest: parsed(&digest)?,
            consent,
            heard: heard_from(&self.conn, &run_id)?,
            sent,
            is_unsure,
            connector_id,
            run_id,
        })
    }

    /// Izin satu alat sekarang.
    pub fn tool_grant(&self, connector_id: &str, tool: &str) -> Result<ToolGrant, StoreError> {
        let connector = self.connectors()?.into_iter().find(|connector| connector.id == connector_id);
        let connector = connector.ok_or(Barred::ConnectorOff)?;
        let door = connector.door();
        let known = connector.tools.into_iter().find(|known| known.tool.name == tool);
        let ConnectorTool { tool, choice, .. } = known.ok_or(Barred::ToolOff)?;
        let chosen: Option<String> = self.conn.query_row(
            "SELECT chosen_digest FROM connector_tools WHERE connector_id = ?1 AND name = ?2",
            params![connector_id, tool.name],
            |row| row.get(0),
        )?;
        let chosen = chosen.as_deref().and_then(Digest::parse).ok_or(Barred::ToolOff)?;
        Ok(ToolGrant { is_on: true, door, tool, choice, chosen })
    }

    /// Connector yang jawabannya sudah masuk ke pekerjaan ini.
    pub fn heard_from(&self, run_id: &str) -> Result<Vec<String>, StoreError> {
        heard_from(&self.conn, run_id)
    }

    /// Gerbang terakhir. Panggilannya baru boleh dikirim sesudah ini berhasil.
    pub fn send_mission_call(&self, scope: &CallScope, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let moved = tx.execute(
            "UPDATE connector_calls SET status = 'sending', started_at_ms = ?3 \
             WHERE id = ?1 AND run_id = ?2 AND call_digest = ?4 AND status IN ('ready','allowed')",
            params![scope.call_id, scope.run_id, now_ms, scope.digest.to_string()],
        )?;
        if moved != 1 {
            return Err(StoreError::InvalidState);
        }
        let details = json!({
            "call_id": scope.call_id, "connector_id": scope.door.id, "tool": scope.tool,
            "scope_digest": scope.digest.to_string(),
        });
        self.note(&tx, None, now_ms, "connector.dispatch", ("run", &scope.run_id), details)?;
        tx.commit()?;
        Ok(())
    }

    pub fn end_mission_call(
        &self,
        call_id: &str,
        end: ServiceEnd<'_>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let (status, code, reply) = match end {
            ServiceEnd::Done { reply, code } => (CallStatus::Done, code, Some(reply)),
            ServiceEnd::Failed(code) => (CallStatus::Failed, Some(code), None),
            ServiceEnd::Unsure(code) => (CallStatus::Unsure, Some(code), None),
            ServiceEnd::Refused(barred) => (CallStatus::Refused, Some(barred.as_str()), None),
        };
        let tx = self.conn.unchecked_transaction()?;
        let run_id: Option<String> = tx
            .query_row(
                "UPDATE connector_calls SET status = ?2, code = ?3, reply_text = ?4, ended_at_ms = ?5 \
                 WHERE id = ?1 AND status IN ('ready','waiting','allowed','sending') RETURNING run_id",
                params![call_id, status.as_str(), code, reply, now_ms],
                |row| row.get(0),
            )
            .optional()?;
        let run_id = run_id.ok_or(StoreError::InvalidState)?;
        let details = json!({ "call_id": call_id, "status": status.as_str(), "code": code });
        self.note(&tx, None, now_ms, "connector.call", ("run", &run_id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Keadaan sebuah panggilan selama pekerjaannya masih berjalan.
    pub fn mission_call_status(&self, call_id: &str) -> Result<Option<CallStatus>, StoreError> {
        let status = "SELECT s.status FROM connector_calls s JOIN task_runs r ON r.id = s.run_id \
                      AND r.status = 'running' WHERE s.id = ?1";
        let mut found = self.conn.prepare_cached(status)?;
        Ok(found.query_row([call_id], |row| word(row, 0, CallStatus::parse)).optional()?)
    }

    /// Teks satu putaran atau satu jawaban. Kosong sesudah masa simpannya.
    pub fn mission_text(&self, id: &str) -> Result<Option<String>, StoreError> {
        let text = "SELECT sent_text FROM connector_rounds WHERE call_id = ?1 \
                    UNION ALL SELECT reply_text FROM connector_calls WHERE id = ?1";
        let found: Option<Option<String>> =
            self.conn.prepare_cached(text)?.query_row([id], |row| row.get(0)).optional()?;
        found.ok_or(StoreError::Missing)
    }

    /// Pekerjaan terbaru, yang masih berjalan lebih dulu.
    pub fn mission_runs(&self, count: usize) -> Result<Vec<MissionRun>, StoreError> {
        let ids: Vec<String> = self
            .conn
            .prepare_cached(
                "SELECT c.run_id FROM connector_missions c JOIN task_runs r ON r.id = c.run_id \
                 ORDER BY r.status IN ('queued','running') DESC, c.approved_at_ms DESC, c.run_id DESC LIMIT ?1",
            )?
            .query_map([count], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        ids.iter().filter_map(|id| self.mission_run(id).transpose()).collect()
    }

    /// Kosong bila run ini bukan pekerjaan dengan connector.
    pub fn mission_run(&self, run_id: &str) -> Result<Option<MissionRun>, StoreError> {
        let found = self
            .conn
            .query_row(
                "SELECT t.project_id, r.task_id, c.mission_json, c.approved_at_ms, r.status, r.error_code, s.result_text \
                 FROM connector_missions c JOIN task_runs r ON r.id = c.run_id JOIN tasks t ON t.id = r.task_id \
                 LEFT JOIN task_results s ON s.run_id = r.id WHERE c.run_id = ?1",
                [run_id],
                |row| {
                    let texts: [String; 3] = [row.get(0)?, row.get(1)?, row.get(2)?];
                    Ok((texts, row.get(3)?, word(row, 4, RunStatus::parse)?, (row.get(5)?, row.get(6)?)))
                },
            )
            .optional()?;
        let Some(([project_id, task_id, mission], approved_at_ms, status, (code, report))) = found else {
            return Ok(None);
        };
        let calls = self
            .conn
            .prepare_cached(
                "SELECT s.id, s.ordinal, s.connector_id, s.tool, s.arguments_json, s.status, s.code, \
                 s.reply_text <> '' IS TRUE, s.created_at_ms, \
                 EXISTS (SELECT 1 FROM connector_calls d WHERE d.same_digest = s.same_digest AND d.status = 'unsure' \
                   AND d.run_id <> s.run_id) \
                 FROM connector_calls s WHERE s.run_id = ?1 ORDER BY s.ordinal",
            )?
            .query_map([run_id], call_at)?
            .collect::<Result<_, _>>()?;
        let rounds = self
            .conn
            .prepare_cached(
                "SELECT call_id, sent_at_ms, sent_text IS NOT NULL FROM connector_rounds WHERE run_id = ?1 \
                 ORDER BY sent_at_ms, call_id",
            )?
            .query_map([run_id], |row| {
                Ok(SentRound { id: row.get(0)?, at_ms: row.get(1)?, has_text: row.get(2)? })
            })?
            .collect::<Result<_, _>>()?;
        Ok(Some(MissionRun {
            run_id: run_id.to_owned(),
            project_id,
            task_id,
            mission: Mission::read(&mission).ok(),
            approved_at_ms,
            is_running: matches!(status, RunStatus::Queued | RunStatus::Running),
            status,
            code,
            calls,
            rounds,
            report,
        }))
    }
}

fn call_at(row: &Row<'_>) -> rusqlite::Result<MissionCall> {
    Ok(MissionCall {
        id: row.get(0)?,
        number: row.get(1)?,
        connector_id: row.get(2)?,
        tool: row.get(3)?,
        arguments: word(row, 4, |text| serde_json::from_str(text).ok())?,
        status: word(row, 5, CallStatus::parse)?,
        code: row.get(6)?,
        has_text: row.get(7)?,
        created_at_ms: row.get(8)?,
        is_repeat: row.get(9)?,
    })
}

fn heard_from(conn: &Connection, run_id: &str) -> Result<Vec<String>, StoreError> {
    let heard = "SELECT DISTINCT connector_id FROM connector_calls WHERE run_id = ?1 AND status = 'done'";
    Ok(conn.prepare_cached(heard)?.query_map([run_id], |row| row.get(0))?.collect::<Result<_, _>>()?)
}

fn mission_digest(conn: &Connection, run_id: &str) -> Result<Digest, StoreError> {
    let digest: Option<String> = conn
        .prepare_cached("SELECT mission_digest FROM connector_missions WHERE run_id = ?1")?
        .query_row([run_id], |row| row.get(0))
        .optional()?;
    Digest::parse(&digest.ok_or(StoreError::InvalidState)?).ok_or(StoreError::DamagedRow)
}

pub(crate) fn job_of(conn: &Connection, run_id: &str) -> Result<Option<MissionJob>, StoreError> {
    let found: Option<(String, i64, i64)> = conn
        .prepare_cached(
            "SELECT mission_json, kill_switch_epoch, approved_at_ms FROM connector_missions WHERE run_id = ?1",
        )?
        .query_row([run_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .optional()?;
    let Some((mission, epoch, approved_at_ms)) = found else { return Ok(None) };
    let mission = Mission::read(&mission).map_err(|_| StoreError::DamagedRow)?;
    Ok(Some(MissionJob { mission, epoch, approved_at_ms }))
}

/// Jawaban yang diterima pekerjaan terakhir tugas ini, untuk agen yang memeriksa atau memperbaiki hasilnya. Teks yang
/// sudah lewat masa simpannya tidak ikut.
pub(crate) fn replies(conn: &Connection, task_id: &str) -> Result<Vec<Input>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT c.name, s.tool, s.ordinal, s.reply_text FROM connector_calls s JOIN connectors c ON c.id = s.connector_id \
         WHERE s.reply_text <> '' AND s.run_id = ( \
           SELECT m.run_id FROM connector_missions m JOIN task_runs r ON r.id = m.run_id WHERE r.task_id = ?1 \
           ORDER BY r.queued_at_ms DESC, r.id DESC LIMIT 1) ORDER BY s.ordinal DESC",
    )?;
    let rows = statement.query_map([task_id], |row| {
        let label = format!(
            "{} › {} · panggilan {}",
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, i64>(2)?
        );
        Ok((label, row.get::<_, String>(3)?))
    })?;
    let (mut room, mut replies) = (REPLIES_CHARS, Vec::new());
    for row in rows {
        let (label, text) = row?;
        let size = text.chars().count();
        if size > room {
            break;
        }
        room -= size;
        replies.push(Input { label, text, kind: InputKind::Reading { is_cut: false, ends_newest: false } });
    }
    replies.reverse();
    Ok(replies)
}

/// Menutup panggilan yang ditinggal runnya. Yang sudah dikirim mungkin sudah terjadi.
pub(crate) fn close_calls(tx: &Connection, run_id: &str, now_ms: i64) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE connector_calls SET status = iif(status = 'sending', 'unsure', 'failed'), \
         code = coalesce(code, 'ended'), ended_at_ms = ?2 \
         WHERE run_id = ?1 AND status IN ('ready','waiting','allowed','sending')",
        params![run_id, now_ms],
    )?;
    Ok(())
}

/// Tulisan dari layanan lain dihapus sesudah masa simpannya, sama dengan bacaan dari aplikasi.
pub(crate) fn purge(tx: &Connection, now_ms: i64) -> Result<usize, StoreError> {
    let before = now_ms - SEEN_TEXT_MS;
    let sent = tx.execute(
        "UPDATE connector_rounds SET sent_text = NULL WHERE sent_text IS NOT NULL AND sent_at_ms < ?1",
        [before],
    )?;
    let heard = tx.execute(
        "UPDATE connector_calls SET reply_text = NULL WHERE reply_text IS NOT NULL AND ended_at_ms < ?1",
        [before],
    )?;
    Ok(sent + heard)
}

fn write_round(
    tx: &Connection,
    (call, run_id): (&str, &str),
    digest: &str,
    text: &str,
    now_ms: i64,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO connector_rounds (call_id, run_id, sent_digest, sent_text, sent_at_ms) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![call, run_id, digest, text, now_ms],
    )?;
    Ok(())
}
