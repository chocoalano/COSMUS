//! Izin aplikasi, workflow, run otomasi, persetujuannya, dan jurnal efeknya. Aturannya di `docs/06-security.md` bagian
//! "Tidak ada eksekusi tanpa persetujuan". Tidak ada yang dijalankan dari sini.

use cosmus_approval::{
    Action, App, Approval, Case, Decided, Denied, Digest, Grant, Plan, PlanError, Proof, Signer, Standing,
    Step, StepScope, Target, standing,
};
use cosmus_domain::{
    automation::{
        APPROVAL_MS, Act, ActionKey, ApprovalState, Author, Channel, FlowStatus, Origin, Platform, Purpose,
        READ_CHARS, RUN_MS, Risk, SEEN_TEXT_MS, StepStatus, WAIT_MS, WorkflowState,
    },
    new_id, slug,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde_json::{Value, json};

use crate::{
    Actor, Outcome, StoreError, Workspace,
    audit::Entry,
    chat::managing,
    control::{self, other_controls},
    inbox::HAS_LATER,
    orders::is_ordered,
    replies::is_reply,
    telegram::own_chat,
    word,
    work::{journal, open_project, title},
};

/// Naik bila aturan persetujuan berubah. Run yang diajukan dengan aturan lama tidak dijalankan.
const POLICY: i64 = 2;
/// Bukti kehadiran lama hanya dipakai lagi bila sisanya cukup untuk sampai ke gerbang.
const PROOF_SPARE_MS: i64 = 30_000;
const UNFINISHED: &str = "('draft','pending_approval','queued','running')";

/// Aplikasi yang terdaftar, dan apa yang boleh dilakukan padanya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppGrant {
    pub id: String,
    pub name: String,
    pub app: App,
    pub allowed: Vec<ActionKey>,
    pub version: u32,
    pub is_enabled: bool,
    /// Perintah dari chat yang mengelola tim cukup untuk membacanya, tanpa pertanyaan lagi.
    pub reads_on_request: bool,
}

/// Yang diizinkan pada satu aplikasi. Daftar aksinya saja berarti setiap run ditanyakan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allowance<'a> {
    pub actions: &'a [ActionKey],
    pub reads_on_request: bool,
}

impl<'a, T: AsRef<[ActionKey]> + ?Sized> From<&'a T> for Allowance<'a> {
    fn from(actions: &'a T) -> Self {
        Self { actions: actions.as_ref(), reads_on_request: false }
    }
}

/// Bukti kehadiran yang baru diberikan untuk tindakan ini.
#[derive(Debug, Clone, Copy)]
pub struct NewProof<'a> {
    pub method: &'a str,
    pub age_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Workflow {
    pub id: String,
    pub project_id: String,
    /// Kode untuk `/run` di Telegram.
    pub slug: String,
    pub title: String,
    pub state: WorkflowState,
    pub version: i64,
    pub active: Option<WorkflowVersion>,
    pub latest: Option<WorkflowVersion>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowVersion {
    pub id: String,
    pub number: i64,
    pub definition: String,
    /// Nama yang menyimpannya.
    pub by: String,
    /// Asal isinya. `None` bila katanya tidak dikenal versi COSMUS ini.
    pub author: Option<Author>,
    pub is_reviewed: bool,
    pub created_at_ms: i64,
}

/// Satu run otomasi dan rencananya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flow {
    pub id: String,
    pub workflow_id: String,
    pub title: String,
    pub number: i64,
    pub status: FlowStatus,
    pub risk: Risk,
    pub plan: Plan,
    /// Nama yang memintanya, dan lewat mana.
    pub requested_by: Option<String>,
    pub origin: Origin,
    /// Diajukan sebuah jadwal milik peminta, bukan saat itu juga oleh orangnya.
    pub is_scheduled: bool,
    /// Yang menyusun langkahnya, dan yang meninjaunya.
    pub made: Made,
    pub created_at_ms: i64,
    pub started_at_ms: Option<i64>,
    pub finished_at_ms: Option<i64>,
    /// Alasannya berakhir, misalnya kata dari [`Denied`]. Kalimatnya disusun antarmuka.
    pub code: Option<String>,
    /// Run yang dilanjutkan run ini.
    pub resumed_from: Option<String>,
    /// Run yang melanjutkannya.
    pub next: Option<String>,
    /// Alasan lanjutannya belum bisa disusun.
    pub follow_code: Option<String>,
    /// Tugas yang melaporkan yang dibaca run ini.
    pub report: Option<String>,
    pub steps: Vec<FlowStep>,
}

impl Flow {
    /// Berhenti sebelum workflow-nya selesai, semua akibatnya sudah pasti, dan belum dilanjutkan.
    pub fn can_resume(&self) -> bool {
        let is_settled = matches!(
            self.status,
            FlowStatus::Succeeded | FlowStatus::Blocked | FlowStatus::Failed | FlowStatus::Cancelled
        );
        let has_begun = self.started_at_ms.is_some() || self.resumed_from.is_some();
        is_settled && has_begun && self.next.is_none() && self.done() < self.plan.steps.len()
            || self.awaits_a_stage()
    }

    /// Semua langkahnya selesai, dan tahap berikutnya belum disusun.
    pub fn awaits_a_stage(&self) -> bool {
        self.status == FlowStatus::Succeeded
            && self.next.is_none()
            && self.plan.has_later()
            && self.follow_code.as_deref() != Some(NOTHING_LEFT)
    }

    /// Jumlah langkah yang sudah terbukti selesai. Selalu dari depan.
    pub fn done(&self) -> usize {
        self.steps.iter().take_while(|step| step.status == StepStatus::Verified).count()
    }
}

/// Teks yang dibaca sebuah langkah di run ini atau di run yang dilanjutkannya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadText {
    /// Nomor langkahnya di workflow.
    pub number: usize,
    /// Kosong bila masa simpannya sudah lewat.
    pub text: Option<String>,
    pub is_cut: bool,
}

/// Semua langkah yang tersisa dilewati karena syaratnya tidak terpenuhi, jadi workflow-nya selesai.
pub const NOTHING_LEFT: &str = "nothing_left";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Made {
    /// `None` bila katanya tidak dikenal versi COSMUS ini.
    pub author: Option<Author>,
    pub by: Option<String>,
    pub reviewed_by: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowStep {
    pub id: String,
    pub status: StepStatus,
    /// Teks yang dibaca dari aplikasi lain. Bukan perintah, dan tidak dipercaya.
    pub read: Option<String>,
    pub is_cut: bool,
    /// Teksnya sudah dihapus karena masa simpannya lewat.
    pub is_gone: bool,
    pub finished_at_ms: Option<i64>,
}

/// Pertanyaan yang sedang dijawab orang. Dibuat saat sheet-nya dibuka.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ask {
    pub id: String,
    pub run_id: String,
    pub title: String,
    pub plan: Plan,
    /// Kosong untuk persetujuan rencana. Dimulai dari 1.
    pub ordinal: Option<usize>,
    pub risk: Risk,
    pub plan_digest: Digest,
    pub scope_digest: Digest,
    pub expires_at_ms: i64,
    /// Kehadiran yang harus dibuktikan supaya bisa disetujui.
    pub proof: Option<Act>,
    /// Hanya untuk persetujuan rencana: yang dikerjakan sesudahnya dengan teks yang dibaca.
    pub report: Option<AskedReport>,
}

/// Laporan yang ditulis sesudah semua langkahnya selesai.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AskedReport {
    /// Kosong bila agennya sudah tidak bekerja.
    pub agent: Option<String>,
    pub instructions: String,
}

/// Jawaban seseorang, bersama digest dari yang benar-benar tampil di layarnya.
#[derive(Debug, Clone, Copy)]
pub struct Verdict<'a> {
    pub approval_id: &'a str,
    pub plan_digest: Digest,
    pub scope_digest: Digest,
    pub approve: bool,
}

#[derive(Debug, Clone, Copy)]
pub enum StepEnd<'a> {
    Verified {
        read: Option<&'a str>,
    },
    /// Pasti tidak ada yang terjadi.
    Failed {
        code: &'a str,
    },
    /// Efeknya mungkin terjadi. Hanya orang yang bisa memastikannya.
    Uncertain {
        code: &'a str,
    },
}

// Izin aplikasi

impl Workspace {
    /// Mendaftarkan aplikasi dalam keadaan mati. Yang sudah terdaftar dikembalikan apa adanya, kecuali penanda
    /// tangannya berganti: izinnya dimatikan.
    pub fn add_target(&self, by: &Actor<'_>, app: &App, name: &str) -> Result<String, StoreError> {
        let name = title(name)?;
        if !App::is_valid_id(&app.id) {
            return Err(PlanError::BadApp.into());
        }
        if standing(app, false) == Standing::Blocked {
            return Err(Denied::TargetBlocked.into());
        }
        let tx = self.conn.unchecked_transaction()?;
        let known: Option<(String, Option<String>, String)> = tx
            .query_row(
                "SELECT id, signer_identity, display_name FROM automation_targets \
                 WHERE platform = ?1 AND app_identity = ?2",
                [app.platform.as_str(), &app.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let signer = app.signer.to_string();
        let id = match known {
            // Aplikasi yang sama. Yang dulu disimpan dengan ID-nya sebagai nama mendapat namanya sekarang.
            Some((id, known, shown)) if known.as_ref() == Some(&signer) => {
                if shown != app.id || name == app.id {
                    return Ok(id);
                }
                tx.execute(
                    "UPDATE automation_targets SET display_name = ?2, updated_at_ms = ?3 WHERE id = ?1",
                    params![id, name, by.now_ms],
                )?;
                id
            }
            Some((id, ..)) => {
                tx.execute(
                    "UPDATE automation_targets SET signer_identity = ?2, display_name = ?3, enabled = 0, \
                     reads_on_request = 0, allowed_actions_json = '[]', grant_version = grant_version + 1, \
                     updated_at_ms = ?4 WHERE id = ?1",
                    params![id, signer, name, by.now_ms],
                )?;
                id
            }
            None => {
                let id = new_id();
                tx.execute(
                    "INSERT INTO automation_targets (id, platform, app_identity, signer_identity, sensitivity, \
                     display_name, capabilities_json, allowed_actions_json, reviewed_by, updated_at_ms) \
                     VALUES (?1, ?2, ?3, ?4, 'standard', ?5, '{}', '[]', ?6, ?7)",
                    params![id, app.platform.as_str(), app.id, signer, name, by.principal_id, by.now_ms],
                )?;
                id
            }
        };
        self.note(&tx, Some(by), by.now_ms, "target.add", ("target", &id), json!({}))?;
        tx.commit()?;
        Ok(id)
    }

    /// Mengizinkan aksi tertentu pada satu aplikasi. Run yang memakai izin lama tidak bisa dijalankan lagi.
    pub fn enable_target<'a>(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: u32,
        allowance: impl Into<Allowance<'a>>,
        proof: &NewProof<'_>,
    ) -> Result<(), StoreError> {
        let Allowance { actions: allowed, reads_on_request } = allowance.into();
        let tx = self.conn.unchecked_transaction()?;
        let target = targets(&tx)?.into_iter().find(|target| target.id == id).ok_or(StoreError::Missing)?;
        if target.version != expected_version {
            return Err(StoreError::VersionConflict);
        }
        if allowed.is_empty() || allowed.contains(&ActionKey::RunModel) {
            return Err(StoreError::InvalidState);
        }
        if reads_on_request && !allowed.iter().any(|action| ActionKey::ON_REQUEST.contains(action)) {
            return Err(StoreError::InvalidState);
        }
        let grantable = standing(&target.app, false).grantable();
        if !allowed.iter().all(|action| grantable.contains(action)) {
            return Err(Denied::TargetBlocked.into());
        }
        let proof_id = write_proof(&tx, by, proof, Purpose::GrantTarget, id)?;
        let words: Vec<_> = allowed.iter().map(|action| action.as_str()).collect();
        tx.execute(
            "UPDATE automation_targets SET enabled = 1, allowed_actions_json = ?2, grant_proof_id = ?3, \
             reviewed_by = ?4, grant_version = grant_version + 1, updated_at_ms = ?5, reads_on_request = ?6 \
             WHERE id = ?1",
            params![id, json!(words).to_string(), proof_id, by.principal_id, by.now_ms, reads_on_request],
        )?;
        let details =
            json!({ "actions": words, "method": proof.method, "reads_on_request": reads_on_request });
        self.note(&tx, Some(by), by.now_ms, "target.enable", ("target", id), details)?;
        tx.commit()?;
        Ok(())
    }

    pub fn disable_target(&self, by: &Actor<'_>, id: &str, expected_version: u32) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE automation_targets SET enabled = 0, reads_on_request = 0, grant_version = grant_version + 1, \
             updated_at_ms = ?3 WHERE id = ?1 AND grant_version = ?2",
            params![id, expected_version, by.now_ms],
        )?;
        if changed == 0 {
            return Err(StoreError::VersionConflict);
        }
        self.note(&tx, Some(by), by.now_ms, "target.disable", ("target", id), json!({}))?;
        tx.commit()?;
        Ok(())
    }

    pub fn targets(&self) -> Result<Vec<AppGrant>, StoreError> {
        targets(&self.conn)
    }
}

// Workflow

impl Workspace {
    pub fn create_workflow(
        &self,
        by: &Actor<'_>,
        project_id: &str,
        name: &str,
        request_key: &str,
    ) -> Result<String, StoreError> {
        let name = title(name)?;
        let tx = self.conn.unchecked_transaction()?;
        open_project(&tx, project_id)?;
        let id = self.once(&tx, by, "workflow.create", request_key, &[project_id, name], || {
            self.insert_workflow(&tx, by, project_id, name)
        })?;
        tx.commit()?;
        Ok(id)
    }

    /// `name` sudah diperiksa pemanggil, dan proyeknya masih terbuka.
    pub(crate) fn insert_workflow(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        project_id: &str,
        name: &str,
    ) -> Result<String, StoreError> {
        let (id, base) = (new_id(), slug(name));
        let mut taken = tx.prepare("SELECT 1 FROM automation_workflows WHERE slug = ?1")?;
        let (mut slug, mut number) = (base.clone(), 2);
        while taken.exists([&slug])? {
            slug = format!("{base}-{number}");
            number += 1;
        }
        tx.execute(
            "INSERT INTO automation_workflows (id, project_id, slug, title, state, updated_at_ms) \
             VALUES (?1, ?2, ?3, ?4, 'draft', ?5)",
            params![id, project_id, slug, name, by.now_ms],
        )?;
        self.note(tx, Some(by), by.now_ms, "workflow.create", ("workflow", &id), json!({}))?;
        Ok(id)
    }

    /// Menyimpan versi baru tanpa mengaktifkannya. Versi lama tetap dipakai sampai yang baru ditinjau.
    pub fn save_workflow_version(
        &self,
        by: &Actor<'_>,
        workflow_id: &str,
        expected_version: i64,
        definition: &str,
    ) -> Result<String, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        if change_workflow(&tx, by, workflow_id, expected_version)? == WorkflowState::Archived {
            return Err(StoreError::InvalidState);
        }
        let id = self.add_version_by(&tx, by, workflow_id, Author::User, definition)?;
        tx.commit()?;
        Ok(id)
    }

    pub(crate) fn add_version_by(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        workflow_id: &str,
        author: Author,
        definition: &str,
    ) -> Result<String, StoreError> {
        let (id, digest) = (new_id(), Digest::of_text(definition).to_string());
        tx.execute(
            "INSERT INTO workflow_versions (id, workflow_id, version_number, created_by, authored_via, \
             definition_json, definition_digest, created_at_ms) VALUES (?1, ?2, \
             (SELECT coalesce(max(version_number), 0) + 1 FROM workflow_versions WHERE workflow_id = ?2), \
             ?3, ?4, ?5, ?6, ?7)",
            params![id, workflow_id, by.principal_id, author.as_str(), definition, digest, by.now_ms],
        )?;
        let details = json!({ "version_id": id, "digest": digest, "author": author.as_str() });
        self.note(tx, Some(by), by.now_ms, "workflow.save", ("workflow", workflow_id), details)?;
        Ok(id)
    }

    /// Menandai versi itu sudah ditinjau pemanggil, lalu memakainya. Run dari versi lain berakhir.
    pub fn activate_workflow(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: i64,
        version_id: &str,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        if change_workflow(&tx, by, id, expected_version)? == WorkflowState::Archived {
            return Err(StoreError::InvalidState);
        }
        let is_own = tx.execute(
            "UPDATE workflow_versions SET reviewed_by = coalesce(reviewed_by, ?3), \
             reviewed_at_ms = coalesce(reviewed_at_ms, ?4) WHERE id = ?1 AND workflow_id = ?2",
            params![version_id, id, by.principal_id, by.now_ms],
        )?;
        if is_own == 0 {
            return Err(StoreError::Missing);
        }
        tx.execute(
            "UPDATE automation_workflows SET state = 'active', active_version_id = ?2 WHERE id = ?1",
            [id, version_id],
        )?;
        self.end_other_versions(&tx, id, Some(version_id), by.now_ms)?;
        let details = json!({ "version_id": version_id });
        self.note(&tx, Some(by), by.now_ms, "workflow.activate", ("workflow", id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Mematikan workflow (`draft`) atau mengarsipkannya. Semua run yang belum selesai berakhir.
    pub fn set_workflow_state(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: i64,
        state: WorkflowState,
    ) -> Result<(), StoreError> {
        if state == WorkflowState::Active {
            return Err(StoreError::InvalidState);
        }
        let tx = self.conn.unchecked_transaction()?;
        change_workflow(&tx, by, id, expected_version)?;
        tx.execute(
            "UPDATE automation_workflows SET state = ?2, active_version_id = NULL WHERE id = ?1",
            [id, state.as_str()],
        )?;
        self.end_other_versions(&tx, id, None, by.now_ms)?;
        let details = json!({ "state": state.as_str() });
        self.note(&tx, Some(by), by.now_ms, "workflow.state", ("workflow", id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Yang diarsipkan tidak ikut.
    pub fn workflows(&self) -> Result<Vec<Workflow>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, project_id, title, state, version, active_version_id, slug FROM automation_workflows \
             WHERE state <> 'archived' ORDER BY title, id",
        )?;
        let rows = statement.query_map([], |row| {
            let workflow = Workflow {
                id: row.get(0)?,
                project_id: row.get(1)?,
                slug: row.get(6)?,
                title: row.get(2)?,
                state: word(row, 3, WorkflowState::parse)?,
                version: row.get(4)?,
                active: None,
                latest: None,
            };
            Ok((workflow, row.get::<_, Option<String>>(5)?))
        })?;
        let mut version = self.conn.prepare(
            "SELECT v.id, v.version_number, v.definition_json, m.display_name, v.reviewed_by IS NOT NULL, \
             v.created_at_ms, v.authored_via FROM workflow_versions v JOIN workspace_members m ON m.principal_id = v.created_by \
             WHERE v.workflow_id = ?1 AND (?2 IS NULL OR v.id = ?2) ORDER BY v.version_number DESC LIMIT 1",
        )?;
        let mut read = |workflow: &str, id: Option<&str>| {
            version
                .query_row(params![workflow, id], |row| {
                    Ok(WorkflowVersion {
                        id: row.get(0)?,
                        number: row.get(1)?,
                        definition: row.get(2)?,
                        by: row.get(3)?,
                        author: Author::parse(&row.get::<_, String>(6)?),
                        is_reviewed: row.get(4)?,
                        created_at_ms: row.get(5)?,
                    })
                })
                .optional()
        };
        rows.map(|row| {
            let (mut workflow, active) = row?;
            workflow.latest = read(&workflow.id, None)?;
            if active.is_some() {
                workflow.active = read(&workflow.id, active.as_deref())?;
            }
            Ok(workflow)
        })
        .collect()
    }

    fn end_other_versions(
        &self,
        tx: &Connection,
        workflow_id: &str,
        kept: Option<&str>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let filter = "workflow_version_id IN (SELECT id FROM workflow_versions WHERE workflow_id = ?1) \
                      AND workflow_version_id IS NOT ?2";
        for id in unfinished(tx, filter, params![workflow_id, kept])? {
            self.end_flow(tx, None, &id, (FlowStatus::Blocked, Some(Denied::PlanChanged.as_str())), now_ms)?;
        }
        Ok(())
    }
}

// Pengajuan dan persetujuan

impl Workspace {
    /// Menyimpan rencana beserta semua nilainya. Run-nya menunggu persetujuan dan tidak pernah langsung antre.
    pub fn request_flow(
        &self,
        by: &Actor<'_>,
        plan: &Plan,
        epoch: i64,
        request_key: &str,
    ) -> Result<String, StoreError> {
        plan.check()?;
        let digest = plan.digest().to_string();
        let tx = self.conn.unchecked_transaction()?;
        let id = self.once(&tx, by, "flow.request", request_key, &[&digest], || {
            self.insert_flow(&tx, by, plan, epoch, Asker::Desktop)
        })?;
        tx.commit()?;
        Ok(id)
    }

    /// Mengajukan sisa langkah sebuah run yang berhenti di tengah. Langkah yang akibatnya belum pasti harus dijawab
    /// dulu, dan yang sudah terbukti selesai tidak pernah diulang. `stage` adalah tahap berikutnya, bila semua langkah
    /// run itu sudah selesai.
    pub fn resume_flow(
        &self,
        by: &Actor<'_>,
        run_id: &str,
        stage: Option<Plan>,
        epoch: i64,
        request_key: &str,
    ) -> Result<String, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let id = self.once(&tx, by, "flow.resume", request_key, &[run_id], || {
            let flow = self.flow(run_id)?.ok_or(StoreError::Missing)?;
            if !flow.can_resume() {
                return Err(StoreError::InvalidState);
            }
            // Tahap hanya untuk run yang selesai, dan sisa hanya untuk yang berhenti.
            let rest = flow.plan.rest(flow.done()).xor(stage).ok_or(StoreError::InvalidState)?;
            let plan = with_current_grants(&tx, rest)?;
            tx.execute("UPDATE workflow_runs SET follow_code = NULL WHERE id = ?1", [run_id])?;
            self.insert_flow(&tx, by, &plan, epoch, Asker::Rest { of: run_id, is_automatic: false })
        })?;
        tx.commit()?;
        Ok(id)
    }

    /// Menyimpan tahap berikutnya sebagai usulan. `plan` disusun dari hasil baca tahap sebelumnya.
    pub fn follow_flow(
        &self,
        run_id: &str,
        plan: &Plan,
        epoch: i64,
        now_ms: i64,
    ) -> Result<String, StoreError> {
        plan.check()?;
        let tx = self.conn.unchecked_transaction()?;
        let id = self.follow(&tx, run_id, plan, epoch, now_ms)?;
        tx.execute("UPDATE workflow_runs SET follow_code = NULL WHERE id = ?1", [run_id])?;
        tx.commit()?;
        Ok(id)
    }

    /// Mencatat mengapa tahap berikutnya belum bisa disusun, atau bahwa tidak ada lagi yang perlu disusun.
    pub fn cannot_follow(&self, run_id: &str, code: &str, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE workflow_runs SET follow_code = ?2, version = version + 1 \
             WHERE id = ?1 AND status = 'succeeded' AND follow_code IS NOT ?2",
            [run_id, code],
        )?;
        if changed > 0 {
            let status = if code == NOTHING_LEFT { FlowStatus::Succeeded } else { FlowStatus::Blocked };
            let details = json!({ "status": status.as_str(), "code": code });
            self.note(&tx, None, now_ms, "flow.stage", ("flow", run_id), details)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Run yang selesai dan tahap berikutnya belum pernah dicoba disusun.
    pub fn due_stages(&self) -> Result<Vec<String>, StoreError> {
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT r.id FROM workflow_runs r WHERE r.status = 'succeeded' AND r.follow_code IS NULL \
             AND NOT EXISTS (SELECT 1 FROM workflow_runs n WHERE n.resumed_from = r.id) AND {HAS_LATER}"
        ))?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Yang dibaca run ini dan semua run yang dilanjutkannya, menurut nomor langkahnya.
    pub fn read_texts(&self, run_id: &str) -> Result<Vec<ReadText>, StoreError> {
        Ok(texts_of(&self.conn, run_id)?.into_iter().map(|(_, _, text)| text).collect())
    }

    /// Lanjutan tanpa orang yang menekannya, atas nama yang mengajukan run asalnya. Hanya usulan.
    fn follow(
        &self,
        tx: &Connection,
        run_id: &str,
        plan: &Plan,
        epoch: i64,
        now_ms: i64,
    ) -> Result<String, StoreError> {
        let asked_by: Option<String> =
            tx.query_row("SELECT requested_by FROM workflow_runs WHERE id = ?1", [run_id], |row| row.get(0))?;
        let principal_id = asked_by.ok_or(StoreError::InvalidState)?;
        let by = Actor { principal_id: &principal_id, session_id: "", now_ms };
        self.insert_flow(tx, &by, plan, epoch, Asker::Rest { of: run_id, is_automatic: true })
    }

    /// Mengakhiri run yang tertahan bukan karena orang menghentikannya. Sisa langkahnya tetap menunggu sebagai usulan,
    /// kecuali ada langkah yang akibatnya belum pasti.
    fn pause(
        &self,
        tx: &Connection,
        run_id: &str,
        (code, epoch): (&str, i64),
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let is_from_chat = is_ordered(tx, run_id)? || is_reply(tx, run_id)?;
        self.end_flow(tx, None, run_id, (FlowStatus::Blocked, Some(code)), now_ms)?;
        // Perintahnya sendiri yang mengulang pembacaannya, dan balasan ditawarkan lagi dengan tombol baru.
        if is_from_chat {
            return Ok(());
        }
        let flow = self.flow(run_id)?.ok_or(StoreError::Missing)?;
        let Some(plan) = flow.can_resume().then(|| flow.plan.rest(flow.done())).flatten() else {
            return Ok(());
        };
        let followed =
            with_current_grants(tx, plan).and_then(|plan| self.follow(tx, run_id, &plan, epoch, now_ms));
        match followed {
            Ok(_) => Ok(()),
            // Workflow atau izinnya sudah berubah, jadi sisanya tidak bisa diusulkan begitu saja.
            Err(StoreError::Denied(denied)) => {
                tx.execute(
                    "UPDATE workflow_runs SET follow_code = ?2 WHERE id = ?1",
                    [run_id, denied.as_str()],
                )?;
                Ok(())
            }
            Err(error) => Err(error),
        }
    }

    /// Run pertama dari rangkaian yang memuat run ini, yang rencananya berisi semua jawaban pengaju.
    pub fn first_flow(&self, run_id: &str) -> Result<String, StoreError> {
        let first = self.conn.query_row(
            "WITH RECURSIVE chain(id, up) AS ( \
               SELECT id, resumed_from FROM workflow_runs WHERE id = ?1 \
               UNION SELECT r.id, r.resumed_from FROM workflow_runs r JOIN chain ON r.id = chain.up) \
             SELECT id FROM chain WHERE up IS NULL",
            [run_id],
            |row| row.get(0),
        );
        first.optional()?.ok_or(StoreError::Missing)
    }

    /// Menulis run yang menunggu persetujuan.
    pub(crate) fn insert_flow(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        plan: &Plan,
        epoch: i64,
        from: Asker<'_>,
    ) -> Result<String, StoreError> {
        is_current(tx, plan)?;
        let (id, digest) = (new_id(), plan.digest().to_string());
        let (origin, notification, resumed_from) = match from {
            Asker::Desktop | Asker::Schedule => (Origin::Desktop, None, None),
            Asker::Chat => (Origin::Telegram, None, None),
            Asker::Notification(id) => (Origin::Notification, Some(id), None),
            Asker::Rest { of, .. } => (Origin::Desktop, None, Some(of)),
        };
        tx.execute(
            "INSERT INTO workflow_runs (id, workflow_version_id, requested_by, origin, origin_notification_id, status, \
             plan_json, plan_digest, policy_version, kill_switch_epoch, created_at_ms, waiting_since_ms, resumed_from) \
             VALUES (?1, ?2, ?3, ?4, ?5, 'pending_approval', ?6, ?7, ?8, ?9, ?10, ?10, ?11)",
            params![
                id,
                plan.version_id,
                by.principal_id,
                origin.as_str(),
                notification,
                plan.to_json(),
                digest,
                POLICY,
                epoch,
                by.now_ms,
                resumed_from
            ],
        )?;
        for (index, step) in plan.steps.iter().enumerate() {
            let scope = plan.scope_digest(index + 1).ok_or(StoreError::InvalidState)?;
            tx.execute(
                "INSERT INTO workflow_step_runs (id, workflow_run_id, ordinal, action_key, risk, target_id, \
                 target_grant_version, parameters_digest, scope_digest, status, evidence_json, surface, number) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'pending', '{}', ?10, ?11)",
                params![
                    new_id(),
                    id,
                    index + 1,
                    stored_key(&step.action),
                    step.action.risk().as_str(),
                    step.target.id,
                    step.target.grant_version,
                    step.action.digest().to_string(),
                    scope.to_string(),
                    surface(&step.action),
                    plan.number(index + 1)
                ],
            )?;
        }
        let details = json!({
            "version_id": plan.version_id, "plan_digest": digest, "risk": plan.risk().as_str(),
            "steps": plan.steps.len(), "origin": origin.as_str(), "resumed_from": resumed_from,
        });
        let is_automatic = matches!(from, Asker::Schedule | Asker::Rest { is_automatic: true, .. });
        self.note(tx, (!is_automatic).then_some(by), by.now_ms, "flow.request", ("flow", &id), details)?;
        Ok(id)
    }

    /// Membuat permintaan persetujuan untuk yang sedang ditunggu run ini. Permintaan sebelumnya tidak berlaku lagi.
    pub fn ask_approval(&self, by: &Actor<'_>, run_id: &str) -> Result<Ask, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let ask = self.ask(&tx, by, run_id, Channel::Desktop)?;
        tx.commit()?;
        Ok(ask)
    }

    /// Lewat Telegram hanya rencana baca-saja yang bisa ditanyakan, kecuali chat-nya mengelola tim.
    pub(crate) fn ask(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        run_id: &str,
        channel: Channel,
    ) -> Result<Ask, StoreError> {
        let Asking { plan, title, epoch, report } = asking(tx, run_id)?.ok_or(StoreError::InvalidState)?;
        let step: Option<(String, usize)> = tx
            .query_row(
                "SELECT id, ordinal FROM workflow_step_runs WHERE workflow_run_id = ?1 AND status = 'awaiting_approval'",
                [run_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (step_id, ordinal) = step.unzip();
        let plan_digest = plan.digest();
        let (kind, risk, scope_digest) = match ordinal {
            None => ("plan", plan.risk(), plan_digest),
            Some(ordinal) => {
                let step = plan.step(ordinal).ok_or(StoreError::DamagedRow)?;
                let scope = plan.scope_digest(ordinal).ok_or(StoreError::DamagedRow)?;
                ("step", step.action.risk(), scope)
            }
        };
        let is_in_charge = channel == Channel::Telegram && own_chat(tx, by)?.is_in_charge;
        if channel == Channel::Telegram && !risk.is_read_only() && !is_in_charge {
            return Err(Denied::PresenceRequired.into());
        }
        tx.execute(
            "UPDATE approval_requests SET state = CASE WHEN expires_at_ms <= ?2 THEN 'expired' ELSE 'revoked' END \
             WHERE workflow_run_id = ?1 AND state IN ('pending','approved')",
            params![run_id, by.now_ms],
        )?;
        let (id, expires_at_ms) = (new_id(), by.now_ms + APPROVAL_MS);
        tx.execute(
            "INSERT INTO approval_requests (id, workflow_run_id, step_run_id, scope_kind, risk, plan_digest, \
             scope_digest, state, session_id, kill_switch_epoch, created_at_ms, expires_at_ms, allow_telegram) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'pending', ?8, ?9, ?10, ?11, ?12)",
            params![
                id,
                run_id,
                step_id,
                kind,
                risk.as_str(),
                plan_digest.to_string(),
                scope_digest.to_string(),
                by.session_id,
                epoch,
                by.now_ms,
                expires_at_ms,
                channel == Channel::Telegram && risk.is_read_only()
            ],
        )?;
        if is_in_charge {
            tx.execute(
                "INSERT INTO chat_approvals (approval_id, proof_id) \
                 SELECT ?1, proof_id FROM chat_managers WHERE pairing_id = ?2",
                [&id, &managing(tx, by)?],
            )?;
        }
        let proof = match risk {
            _ if is_in_charge => None,
            Risk::ReadOnly => None,
            Risk::ExternalSend if ordinal.is_some() => Some(Act::on(Purpose::ExternalSend, &id)),
            _ if usable_proof(tx, by, run_id)?.is_some() => None,
            _ => Some(Act::on(Purpose::AutomationRun, run_id)),
        };
        let details = json!({ "approval_id": id, "scope": kind, "ordinal": ordinal, "risk": risk.as_str() });
        self.note(tx, Some(by), by.now_ms, "approval.ask", ("flow", run_id), details)?;
        Ok(Ask {
            id,
            run_id: run_id.to_owned(),
            title,
            plan,
            ordinal,
            risk,
            plan_digest,
            scope_digest,
            expires_at_ms,
            proof,
            report: report.filter(|_| ordinal.is_none()),
        })
    }

    /// Mencatat keputusan. Yang disetujui baru diizinkan mencoba dua belas gerbang, belum dijalankan.
    pub fn decide(
        &self,
        by: &Actor<'_>,
        verdict: &Verdict<'_>,
        proof: Option<&NewProof<'_>>,
    ) -> Result<(), StoreError> {
        self.decide_in(self.conn.unchecked_transaction()?, by, verdict, proof, Channel::Desktop)
    }

    /// Transaksinya ditutup di sini, karena sebagian penolakan juga perlu dicatat.
    pub(crate) fn decide_in(
        &self,
        tx: Transaction<'_>,
        by: &Actor<'_>,
        verdict: &Verdict<'_>,
        proof: Option<&NewProof<'_>>,
        channel: Channel,
    ) -> Result<(), StoreError> {
        let asked = asked(&tx, verdict.approval_id)?;
        let run_id = asked.run_id.as_str();
        if asked.session_id != by.session_id {
            return Err(Denied::SessionChanged.into());
        }
        if by.now_ms >= asked.expires_at_ms {
            tx.execute(
                "UPDATE approval_requests SET state = 'expired' WHERE id = ?1",
                [verdict.approval_id],
            )?;
            tx.commit()?;
            return Err(Denied::ApprovalExpired.into());
        }
        let plan = Plan::read(&asked.plan)?;
        let scope_digest = asked.ordinal.map_or(Some(plan.digest()), |ordinal| plan.scope_digest(ordinal));
        if [verdict.plan_digest, plan.digest()].iter().any(|digest| digest.to_string() != asked.plan_digest) {
            return Err(Denied::PlanChanged.into());
        }
        if [Some(verdict.scope_digest), scope_digest]
            .iter()
            .any(|digest| digest.map(|digest| digest.to_string()).as_ref() != Some(&asked.scope_digest))
        {
            return Err(Denied::StepChanged.into());
        }
        let details = json!({
            "approval_id": verdict.approval_id, "scope_digest": asked.scope_digest, "risk": asked.risk.as_str(),
            "channel": channel.as_str(), "method": proof.map(|proof| proof.method),
        });
        if !verdict.approve {
            write_decision(&tx, by, &asked, channel, "reject", None)?;
            tx.execute(
                "UPDATE approval_requests SET state = 'rejected' WHERE id = ?1",
                [verdict.approval_id],
            )?;
            self.note(&tx, Some(by), by.now_ms, "approval.reject", ("flow", run_id), details)?;
            self.end_flow(&tx, Some(by), run_id, (FlowStatus::Cancelled, Some("rejected")), by.now_ms)?;
            tx.commit()?;
            return Ok(());
        }
        if let Err(error) = is_current(&tx, &plan) {
            if let StoreError::Denied(denied) = error {
                self.end_flow(&tx, None, run_id, (FlowStatus::Blocked, Some(denied.as_str())), by.now_ms)?;
                tx.commit()?;
            }
            return Err(error);
        }
        if asked.ordinal.is_none() && started(&tx)?.is_some() {
            return Err(Denied::RunActive.into());
        }
        let proof_id = match (asked.risk, asked.ordinal, proof) {
            (Risk::ReadOnly, ..) => None,
            // Chat yang mengelola tim, dengan tombol untuk pertanyaan ini. Database menolak chat lain.
            _ if channel == Channel::Telegram => None,
            (Risk::ExternalSend, Some(_), Some(proof)) => {
                Some(write_proof(&tx, by, proof, Purpose::ExternalSend, verdict.approval_id)?)
            }
            (Risk::ExternalSend, Some(_), None) => return Err(Denied::PresenceRequired.into()),
            (_, _, Some(proof)) => Some(write_proof(&tx, by, proof, Purpose::AutomationRun, run_id)?),
            (_, _, None) => Some(usable_proof(&tx, by, run_id)?.ok_or(Denied::PresenceRequired)?),
        };
        write_decision(&tx, by, &asked, channel, "approve", proof_id.as_deref())?;
        tx.execute("UPDATE approval_requests SET state = 'approved' WHERE id = ?1", [verdict.approval_id])?;
        self.note(&tx, Some(by), by.now_ms, "approval.approve", ("flow", run_id), details)?;
        if let Some(step_id) = &asked.step_id {
            move_step(&tx, step_id, StepStatus::AwaitingApproval, StepStatus::Ready)?;
            move_flow(&tx, run_id, FlowStatus::Queued, by.now_ms)?;
        } else {
            tx.execute(
                "UPDATE approval_requests SET state = 'consumed', consumed_at_ms = ?2 WHERE id = ?1",
                params![verdict.approval_id, by.now_ms],
            )?;
            tx.execute(
                "UPDATE workflow_runs SET started_at_ms = ?2 WHERE id = ?1",
                params![run_id, by.now_ms],
            )?;
            self.advance(&tx, run_id, FlowStatus::Queued, by.now_ms)?;
        }
        tx.commit()?;
        Ok(())
    }
}

// Pelaksanaan

impl Workspace {
    /// Langkah yang siap dicoba, beserta semua catatan yang dinilai gerbang. Isinya belum dipercaya.
    pub fn flow_case(&self) -> Result<Option<Case>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT r.id, s.id, s.ordinal, r.kill_switch_epoch, r.active_since_ms, r.plan_json, r.plan_digest, \
                 s.scope_digest, r.policy_version = ?1, r.active_ms FROM workflow_runs r \
                 JOIN workflow_step_runs s ON s.workflow_run_id = r.id AND s.status = 'ready' \
                 WHERE r.started_at_ms IS NOT NULL AND r.active_since_ms IS NOT NULL \
                 AND r.status IN ('queued','running') ORDER BY s.ordinal LIMIT 1",
                [POLICY],
                |row| {
                    let texts: (String, String, String) = (row.get(5)?, row.get(6)?, row.get(7)?);
                    let ids: (String, String, usize) = (row.get(0)?, row.get(1)?, row.get(2)?);
                    let times: (i64, i64) = (row.get(9)?, row.get(4)?);
                    Ok((ids, row.get(3)?, times, texts, row.get::<_, bool>(8)?))
                },
            )
            .optional()?;
        let Some((ids, epoch, (active_ms, active_since_ms), (text, whole, scope), is_policy)) = row else {
            return Ok(None);
        };
        let (run_id, step_run_id, ordinal) = ids;
        let plan = Plan::read(&text).ok().filter(|_| is_policy);
        let target = plan.as_ref().and_then(|plan| Some(plan.step(ordinal)?.target.id.clone()));
        let grant = targets(&self.conn)?.into_iter().find(|grant| Some(&grant.id) == target.as_ref());
        let digests = (Digest::parse(&whole), Digest::parse(&scope));
        let (Some(plan), Some(grant), (Some(plan_digest), Some(step_digest))) = (plan, grant, digests) else {
            self.block_flow(&run_id, Denied::PlanChanged, active_since_ms)?;
            return Ok(None);
        };
        Ok(Some(Case {
            plan_approval: approval(
                &self.conn,
                "a.workflow_run_id = ?1 AND a.scope_kind = 'plan' AND a.state = 'consumed'",
                &run_id,
            )?,
            step_approval: approval(&self.conn, "a.step_run_id = ?1 AND a.state = 'approved'", &step_run_id)?,
            is_ordered: is_ordered(&self.conn, &run_id)?,
            run_id,
            step_run_id,
            ordinal,
            epoch,
            active_ms,
            active_since_ms,
            plan,
            plan_digest,
            step_digest,
            grant: Grant {
                is_enabled: grant.is_enabled,
                version: grant.version,
                app: grant.app,
                allowed: grant.allowed,
            },
        }))
    }

    /// Gerbang 12: memakai persetujuannya dan menandai langkahnya `dispatching` dalam satu transaksi. Efeknya baru
    /// boleh dijalankan sesudah ini berhasil.
    pub fn dispatch_step(&self, scope: &StepScope, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        if !scope.step.action.risk().is_read_only() {
            let used = tx.execute(
                "UPDATE approval_requests SET state = 'consumed', consumed_at_ms = ?3 \
                 WHERE step_run_id = ?1 AND scope_digest = ?2 AND state = 'approved'",
                params![scope.step_run_id, scope.digest.to_string(), now_ms],
            )?;
            if used != 1 {
                return Err(StoreError::InvalidState);
            }
        }
        move_flow(&tx, &scope.run_id, FlowStatus::Running, now_ms)?;
        move_step(&tx, &scope.step_run_id, StepStatus::Ready, StepStatus::Dispatching)?;
        tx.execute(
            "UPDATE workflow_step_runs SET started_at_ms = ?2 WHERE id = ?1",
            params![scope.step_run_id, now_ms],
        )?;
        let details = json!({
            "step_id": scope.step_run_id, "action": scope.step.action.key().as_str(),
            "target_id": scope.step.target.id, "scope_digest": scope.digest.to_string(),
        });
        self.note(&tx, None, now_ms, "step.dispatch", ("flow", &scope.run_id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Langkahnya sedang berjalan dan run-nya belum diakhiri.
    pub fn is_dispatching(&self, step_id: &str) -> Result<bool, StoreError> {
        has(&self.conn, "SELECT 1 FROM workflow_step_runs WHERE id = ?1 AND status = 'dispatching'", step_id)
    }

    /// Mencatat akhir langkah yang sudah dikirim, juga bila run-nya sempat dihentikan sementara ia berjalan.
    pub fn settle_step(&self, step_id: &str, end: StepEnd<'_>, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let (status, evidence, code) = match end {
            StepEnd::Verified { read: None } => (StepStatus::Verified, json!({}), None),
            StepEnd::Verified { read: Some(text) } => {
                let kept: String = text.chars().take(read_chars(&tx, step_id)?).collect();
                (StepStatus::Verified, json!({ "is_cut": kept.len() < text.len(), "text": kept }), None)
            }
            StepEnd::Failed { code } => (StepStatus::Failed, json!({}), Some(code)),
            StepEnd::Uncertain { code } => (StepStatus::NeedsConfirmation, json!({}), Some(code)),
        };
        let is_waiting = "SELECT 1 FROM workflow_step_runs WHERE id = ?1 AND status = 'needs_confirmation'";
        if status == StepStatus::NeedsConfirmation && has(&tx, is_waiting, step_id)? {
            // Run-nya sudah diakhiri di tengah langkah ini. Yang belum tercatat hanya alasannya.
            tx.execute(
                "UPDATE workflow_runs SET error_code = coalesce(error_code, ?2), version = version + 1 \
                 WHERE id = (SELECT workflow_run_id FROM workflow_step_runs WHERE id = ?1)",
                params![step_id, code],
            )?;
            tx.commit()?;
            return Ok(());
        }
        let run_id = self.close_step(&tx, None, step_id, (status, &evidence, code), now_ms)?;
        if status == StepStatus::Verified
            && has(&tx, "SELECT 1 FROM workflow_runs WHERE id = ?1 AND status = 'running'", &run_id)?
        {
            self.advance(&tx, &run_id, FlowStatus::Running, now_ms)?;
        } else {
            self.close_flow(&tx, None, &run_id, code, now_ms)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Seseorang memeriksa aplikasinya dan menjawab apakah efeknya terjadi. Langkah sesudahnya tidak ikut berjalan.
    pub fn resolve_step(&self, by: &Actor<'_>, run_id: &str, happened: bool) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let step_id: String = tx
            .query_row(
                "SELECT s.id FROM workflow_step_runs s JOIN workflow_runs r ON r.id = s.workflow_run_id \
                 WHERE r.id = ?1 AND r.status = 'needs_confirmation' AND s.status = 'needs_confirmation'",
                [run_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::InvalidState)?;
        let status = if happened { StepStatus::Verified } else { StepStatus::Failed };
        let evidence = json!({ "confirmed_by": by.principal_id });
        self.close_step(&tx, Some(by), &step_id, (status, &evidence, None), by.now_ms)?;
        self.close_flow(&tx, Some(by), run_id, None, by.now_ms)?;
        tx.commit()?;
        Ok(())
    }

    /// Mengakhiri run karena sebuah gerbang menolak.
    pub fn block_flow(&self, run_id: &str, denied: Denied, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let entry = Entry {
            action: "step.denied",
            subject: ("flow", Some(run_id)),
            outcome: Outcome::Denied,
            details: json!({ "code": denied.as_str() }),
        };
        self.audit(&tx, None, now_ms, entry)?;
        self.end_flow(&tx, None, run_id, (FlowStatus::Blocked, Some(denied.as_str())), now_ms)?;
        tx.commit()?;
        Ok(())
    }

    pub fn cancel_flow(&self, by: &Actor<'_>, run_id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        self.end_flow(&tx, Some(by), run_id, (FlowStatus::Cancelled, None), by.now_ms)?;
        tx.commit()?;
        Ok(())
    }

    /// Mengikuti penghentian. Yang diajukan sebelum `called`, yaitu epoch terakhir ketika orang menghentikan otomasi,
    /// diakhiri. Sesudah itu, penghentian karena aplikasi terkunci atau baru dibuka mengakhiri run yang sudah
    /// disetujui dan menyimpan sisanya sebagai usulan. Persetujuan lama tidak hidup lagi pada keduanya. Pembacaan dan
    /// balasan yang diperintahkan dari chat hanya mengikuti orangnya.
    pub fn halt_flows(&self, epoch: i64, called: i64, now_ms: i64) -> Result<usize, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let ended = unfinished(&tx, "(kill_switch_epoch < ?1 OR kill_switch_epoch > ?2)", [called, epoch])?;
        for id in &ended {
            self.end_flow(&tx, None, id, (FlowStatus::Blocked, Some(Denied::Stopped.as_str())), now_ms)?;
        }
        let own = "id NOT IN (SELECT run_id FROM ordered_runs)";
        let paused = format!("kill_switch_epoch <> ?1 AND started_at_ms IS NOT NULL AND {own}");
        let paused = unfinished(&tx, &paused, [epoch])?;
        for id in &paused {
            self.pause(&tx, id, ("paused", epoch), now_ms)?;
        }
        let waiting = unfinished(&tx, &format!("kill_switch_epoch < ?1 AND {own}"), [epoch])?;
        for id in &waiting {
            revoke_open(&tx, id)?;
            tx.execute(
                "UPDATE workflow_runs SET kill_switch_epoch = ?2, version = version + 1 WHERE id = ?1",
                params![id, epoch],
            )?;
        }
        tx.commit()?;
        Ok(ended.len() + paused.len() + waiting.len())
    }

    /// Menutup run yang sedang berjalan ketika workspace-nya ditutup atau prosesnya mati. Yang menunggu keputusan orang
    /// tetap menunggu.
    pub fn recover_flows(&self, epoch: i64, now_ms: i64) -> Result<usize, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let ids = unfinished(&tx, "started_at_ms IS NOT NULL AND status <> 'pending_approval'", [])?;
        for id in &ids {
            self.pause(&tx, id, ("restarted", epoch), now_ms)?;
        }
        tx.commit()?;
        Ok(ids.len())
    }

    /// Mengakhiri semuanya, untuk workspace yang baru dipulihkan.
    pub(crate) fn close_flows(&self, now_ms: i64) -> Result<usize, StoreError> {
        self.end_all("1", [], "restored", now_ms)
    }

    /// Mengakhiri run yang bekerja lebih dari sepuluh menit, dan yang menunggu keputusan lebih dari tujuh hari. Langkah
    /// yang sedang berjalan ditunggu hasilnya dulu.
    pub fn expire_flows(&self, now_ms: i64) -> Result<usize, StoreError> {
        let busy = "active_since_ms IS NOT NULL AND active_ms + (?1 - active_since_ms) > ?2 AND NOT EXISTS ( \
                    SELECT 1 FROM workflow_step_runs s \
                    WHERE s.workflow_run_id = workflow_runs.id AND s.status = 'dispatching')";
        let ended = self.end_all(busy, [now_ms, RUN_MS], Denied::BudgetExceeded.as_str(), now_ms)?
            + self.expire_replies(now_ms)?;
        let waiting = "status = 'pending_approval' AND coalesce(waiting_since_ms, created_at_ms) < ?1";
        Ok(ended + self.end_all(waiting, [now_ms - WAIT_MS], "waited_too_long", now_ms)?)
    }

    /// Menghapus teks yang dibaca dari aplikasi lain sesudah masa simpannya. Mengembalikan jumlah yang dihapus.
    pub fn purge_seen_text(&self, now_ms: i64) -> Result<usize, StoreError> {
        let before = now_ms - SEEN_TEXT_MS;
        let tx = self.conn.unchecked_transaction()?;
        let read = tx.execute(
            "UPDATE workflow_step_runs \
             SET evidence_json = json_set(json_remove(evidence_json, '$.text'), '$.is_gone', json('true')) \
             WHERE json_type(evidence_json, '$.text') IS NOT NULL AND EXISTS ( \
               SELECT 1 FROM workflow_runs r WHERE r.id = workflow_step_runs.workflow_run_id AND r.finished_at_ms < ?1)",
            [before],
        )?;
        let shown = tx.execute(
            "UPDATE plan_offers SET offer_json = '{}', material = '-' WHERE created_at_ms < ?1 AND material <> '-' \
             AND NOT EXISTS (SELECT 1 FROM task_runs r WHERE r.task_id = plan_offers.task_id \
               AND r.status IN ('queued','running'))",
            [before],
        )?;
        let steered = control::purge(&tx, now_ms)? + crate::connectors::purge(&tx, now_ms)?;
        let watched = crate::vigils::purge(&tx, now_ms)?;
        tx.commit()?;
        Ok(read + shown + steered + watched)
    }

    /// Apakah ada run yang sudah dimulai dan belum selesai.
    pub fn is_automating(&self) -> Result<bool, StoreError> {
        Ok(started(&self.conn)?.is_some())
    }

    /// Run lain yang sudah dimulai dan belum selesai.
    pub fn other_started_flows(&self, run_id: &str) -> Result<usize, StoreError> {
        let flows = unfinished(&self.conn, "started_at_ms IS NOT NULL AND id <> ?1", [run_id])?.len();
        Ok(flows + other_controls(&self.conn, run_id)?)
    }

    /// Mencatat bahwa seseorang melihat susunan kontrol sebuah aplikasi.
    pub fn record_inspection(&self, by: &Actor<'_>, id: &str, count: usize) -> Result<(), StoreError> {
        self.note(
            &self.conn,
            Some(by),
            by.now_ms,
            "target.inspect",
            ("target", id),
            json!({ "count": count }),
        )
    }

    pub fn flow(&self, id: &str) -> Result<Option<Flow>, StoreError> {
        Ok(self.read_flows("r.id = ?1", params![id, 1])?.pop())
    }

    /// Yang masih membutuhkan orang lebih dulu, lalu yang terbaru.
    pub fn flows(&self, limit: usize) -> Result<Vec<Flow>, StoreError> {
        self.read_flows("?1 IS NULL", params![None::<&str>, limit])
    }

    fn read_flows(&self, filter: &str, values: impl rusqlite::Params) -> Result<Vec<Flow>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT r.id, w.id, w.title, v.version_number, r.status, r.plan_json, m.display_name, r.created_at_ms, \
             r.started_at_ms, r.finished_at_ms, r.error_code, r.origin, v.authored_via, a.display_name, \
             c.display_name, r.resumed_from, (SELECT n.id FROM workflow_runs n WHERE n.resumed_from = r.id), \
             r.follow_code, EXISTS (SELECT 1 FROM schedule_fires f WHERE f.workflow_run_id = r.id), \
             (SELECT f.task_id FROM flow_reports f WHERE f.run_id = r.id) \
             FROM workflow_runs r \
             JOIN workflow_versions v ON v.id = r.workflow_version_id JOIN automation_workflows w ON w.id = v.workflow_id \
             JOIN projects p ON p.id = w.project_id AND p.deleted_at_ms IS NULL \
             LEFT JOIN workspace_members m ON m.principal_id = r.requested_by \
             LEFT JOIN workspace_members a ON a.principal_id = v.created_by \
             LEFT JOIN workspace_members c ON c.principal_id = v.reviewed_by \
             WHERE {filter} ORDER BY r.status IN ('pending_approval', 'queued', 'running', 'needs_confirmation') DESC, \
             r.created_at_ms DESC, r.id DESC LIMIT ?2"
        ))?;
        let mut steps = self.conn.prepare(
            "SELECT id, status, json_extract(evidence_json, '$.text'), \
             coalesce(json_extract(evidence_json, '$.is_cut'), 0), finished_at_ms, \
             coalesce(json_extract(evidence_json, '$.is_gone'), 0) \
             FROM workflow_step_runs WHERE workflow_run_id = ?1 ORDER BY ordinal",
        )?;
        let mut rows = statement.query(values)?;
        let mut flows = Vec::new();
        while let Some(row) = rows.next()? {
            let plan = Plan::read(&row.get::<_, String>(5)?).map_err(|_| StoreError::DamagedRow)?;
            let id: String = row.get(0)?;
            let steps = steps.query_map([&id], |row| {
                Ok(FlowStep {
                    id: row.get(0)?,
                    status: word(row, 1, StepStatus::parse)?,
                    read: row.get(2)?,
                    is_cut: row.get(3)?,
                    finished_at_ms: row.get(4)?,
                    is_gone: row.get(5)?,
                })
            })?;
            flows.push(Flow {
                steps: steps.collect::<Result<_, _>>()?,
                id,
                workflow_id: row.get(1)?,
                title: row.get(2)?,
                number: row.get(3)?,
                status: word(row, 4, FlowStatus::parse)?,
                risk: plan.risk(),
                plan,
                requested_by: row.get(6)?,
                origin: word(row, 11, Origin::parse)?,
                is_scheduled: row.get(18)?,
                made: Made {
                    author: Author::parse(&row.get::<_, String>(12)?),
                    by: row.get(13)?,
                    reviewed_by: row.get(14)?,
                },
                created_at_ms: row.get(7)?,
                started_at_ms: row.get(8)?,
                finished_at_ms: row.get(9)?,
                code: row.get(10)?,
                resumed_from: row.get(15)?,
                next: row.get(16)?,
                follow_code: row.get(17)?,
                report: row.get(19)?,
            });
        }
        Ok(flows)
    }

    /// Menyiapkan langkah berikutnya. Langkah tulis berhenti sampai orangnya menjawab.
    fn advance(
        &self,
        tx: &Connection,
        run_id: &str,
        moving: FlowStatus,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let next = tx
            .query_row(
                "SELECT id, risk FROM workflow_step_runs WHERE workflow_run_id = ?1 AND status <> 'verified' \
                 ORDER BY ordinal LIMIT 1",
                [run_id],
                |row| Ok((row.get::<_, String>(0)?, word(row, 1, Risk::parse)?)),
            )
            .optional()?;
        let (step, status, flow) = match next {
            None => return self.end_flow(tx, None, run_id, (FlowStatus::Succeeded, None), now_ms),
            Some((step, risk)) if risk.is_read_only() => (step, StepStatus::Ready, moving),
            Some((step, _)) => (step, StepStatus::AwaitingApproval, FlowStatus::PendingApproval),
        };
        move_step(tx, &step, StepStatus::Pending, status)?;
        move_flow(tx, run_id, flow, now_ms)
    }

    fn close_step(
        &self,
        tx: &Connection,
        by: Option<&Actor<'_>>,
        step_id: &str,
        (status, evidence, code): (StepStatus, &Value, Option<&str>),
        now_ms: i64,
    ) -> Result<String, StoreError> {
        let run_id: String = tx
            .query_row(
                "UPDATE workflow_step_runs SET status = ?2, evidence_json = ?3, finished_at_ms = ?4 \
                 WHERE id = ?1 AND status IN ('dispatching','needs_confirmation') RETURNING workflow_run_id",
                params![step_id, status.as_str(), evidence.to_string(), now_ms],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::InvalidState)?;
        let action = match status {
            StepStatus::Verified => "step.verified",
            StepStatus::Failed => "step.failed",
            _ => "step.uncertain",
        };
        let outcome = if status == StepStatus::Verified { Outcome::Allowed } else { Outcome::Failed };
        let details = json!({ "step_id": step_id, "code": code });
        self.audit(tx, by, now_ms, Entry { action, subject: ("flow", Some(&run_id)), outcome, details })?;
        Ok(run_id)
    }

    /// Mengakhiri run menurut langkah terakhir yang dicoba.
    fn close_flow(
        &self,
        tx: &Connection,
        by: Option<&Actor<'_>>,
        run_id: &str,
        code: Option<&str>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let left = "SELECT 1 FROM workflow_step_runs WHERE workflow_run_id = ?1 AND status <> 'verified'";
        let failed = "SELECT 1 FROM workflow_step_runs WHERE workflow_run_id = ?1 AND status = 'failed'";
        let status = if has(tx, failed, run_id)? {
            FlowStatus::Failed
        } else if has(tx, left, run_id)? {
            FlowStatus::Blocked
        } else {
            FlowStatus::Succeeded
        };
        self.end_flow(tx, by, run_id, (status, code), now_ms)
    }

    /// Mencabut persetujuan yang belum dipakai dan menutup semua langkah. Langkah yang sudah dikirim tidak disebut
    /// batal, sehingga run-nya menunggu orang yang memastikan.
    pub(crate) fn end_flow(
        &self,
        tx: &Connection,
        by: Option<&Actor<'_>>,
        run_id: &str,
        (status, code): (FlowStatus, Option<&str>),
        now_ms: i64,
    ) -> Result<(), StoreError> {
        revoke_open(tx, run_id)?;
        let first = if status == FlowStatus::Blocked { StepStatus::Blocked } else { StepStatus::Cancelled };
        tx.execute(
            "UPDATE workflow_step_runs SET finished_at_ms = ?2, status = CASE \
               WHEN status = 'dispatching' THEN 'needs_confirmation' \
               WHEN ordinal = (SELECT min(ordinal) FROM workflow_step_runs WHERE workflow_run_id = ?1 \
                 AND status IN ('pending','awaiting_approval','ready')) THEN ?3 ELSE 'cancelled' END \
             WHERE workflow_run_id = ?1 AND status IN ('dispatching','pending','awaiting_approval','ready')",
            params![run_id, now_ms, first.as_str()],
        )?;
        let uncertain =
            "SELECT 1 FROM workflow_step_runs WHERE workflow_run_id = ?1 AND status = 'needs_confirmation'";
        let status = if has(tx, uncertain, run_id)? { FlowStatus::NeedsConfirmation } else { status };
        // Alasan pertama dipertahankan ketika hasil yang belum pasti akhirnya diketahui.
        let changed = tx.execute(
            &format!(
                "UPDATE workflow_runs SET status = ?2, error_code = CASE ?2 WHEN 'succeeded' THEN NULL \
                 ELSE coalesce(error_code, ?3) END, finished_at_ms = coalesce(finished_at_ms, ?4), \
                 version = version + 1 WHERE id = ?1 AND (status IN {UNFINISHED} OR (status = 'needs_confirmation' \
                 AND ?2 <> 'needs_confirmation'))"
            ),
            params![run_id, status.as_str(), code, now_ms],
        )?;
        if changed == 0 {
            return Err(StoreError::InvalidState);
        }
        let details = json!({ "status": status.as_str(), "code": code });
        self.note(tx, by, now_ms, "flow.end", ("flow", run_id), details)
    }

    pub(crate) fn end_all(
        &self,
        filter: &str,
        values: impl rusqlite::Params,
        code: &str,
        now_ms: i64,
    ) -> Result<usize, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let ids = unfinished(&tx, filter, values)?;
        for id in &ids {
            self.end_flow(&tx, None, id, (FlowStatus::Blocked, Some(code)), now_ms)?;
        }
        tx.commit()?;
        Ok(ids.len())
    }

    /// Audit dan jurnal bersama-sama. Isinya hanya ID, digest, dan kata.
    pub(crate) fn note(
        &self,
        tx: &Connection,
        by: Option<&Actor<'_>>,
        now_ms: i64,
        action: &str,
        (kind, id): (&str, &str),
        details: Value,
    ) -> Result<(), StoreError> {
        journal(tx, (kind, id), action, &details, now_ms)?;
        let entry = Entry { action, subject: (kind, Some(id)), outcome: Outcome::Allowed, details };
        self.audit(tx, by, now_ms, entry)
    }
}

/// Dari mana sebuah run diajukan.
#[derive(Clone, Copy)]
pub(crate) enum Asker<'a> {
    Desktop,
    Chat,
    /// Orangnya menerima usulan dari notifikasi ini.
    Notification(&'a str),
    /// Waktunya sebuah jadwal tiba. Catatan jadwalnya menunjuk run ini.
    Schedule,
    /// Sisa atau tahap berikutnya dari sebuah run, yang diminta orang atau disusun COSMUS.
    Rest {
        of: &'a str,
        is_automatic: bool,
    },
}

/// Isi pertanyaan sebuah run yang sedang menunggu persetujuan.
pub(crate) struct Asking {
    pub(crate) plan: Plan,
    pub(crate) title: String,
    epoch: i64,
    pub(crate) report: Option<AskedReport>,
}

/// Kosong bila run-nya tidak sedang menunggu.
pub(crate) fn asking(tx: &Connection, run_id: &str) -> Result<Option<Asking>, StoreError> {
    let found: Option<(String, String, i64, Option<AskedReport>)> = tx
        .query_row(
            "SELECT r.plan_json, w.title, r.kill_switch_epoch, v.definition_json ->> '$.report.instructions', \
             (SELECT a.display_name FROM agents a WHERE a.id = v.definition_json ->> '$.report.agent_id' \
             AND a.active = 1 AND a.archived_at_ms IS NULL) FROM workflow_runs r \
             JOIN workflow_versions v ON v.id = r.workflow_version_id \
             JOIN automation_workflows w ON w.id = v.workflow_id \
             WHERE r.id = ?1 AND r.status = 'pending_approval'",
            [run_id],
            |row| {
                let agent = row.get(4)?;
                let instructions: Option<String> = row.get(3)?;
                let report = instructions.map(|instructions| AskedReport { agent, instructions });
                Ok((row.get(0)?, row.get(1)?, row.get(2)?, report))
            },
        )
        .optional()?;
    let Some((plan, title, epoch, report)) = found else { return Ok(None) };
    Ok(Some(Asking { plan: Plan::read(&plan)?, title, epoch, report }))
}

/// Permintaan persetujuan yang masih menunggu jawaban.
pub(crate) struct Asked {
    id: String,
    pub(crate) run_id: String,
    step_id: Option<String>,
    ordinal: Option<usize>,
    risk: Risk,
    plan: String,
    pub(crate) plan_digest: String,
    pub(crate) scope_digest: String,
    session_id: String,
    expires_at_ms: i64,
}

pub(crate) fn asked(tx: &Connection, id: &str) -> Result<Asked, StoreError> {
    tx.query_row(
        "SELECT a.workflow_run_id, a.step_run_id, s.ordinal, a.risk, r.plan_json, a.plan_digest, a.scope_digest, \
         a.session_id, a.expires_at_ms FROM approval_requests a JOIN workflow_runs r ON r.id = a.workflow_run_id \
         LEFT JOIN workflow_step_runs s ON s.id = a.step_run_id WHERE a.id = ?1 AND a.state = 'pending'",
        [id],
        |row| {
            Ok(Asked {
                id: id.to_owned(),
                run_id: row.get(0)?,
                step_id: row.get(1)?,
                ordinal: row.get(2)?,
                risk: word(row, 3, Risk::parse)?,
                plan: row.get(4)?,
                plan_digest: row.get(5)?,
                scope_digest: row.get(6)?,
                session_id: row.get(7)?,
                expires_at_ms: row.get(8)?,
            })
        },
    )
    .optional()?
    .ok_or(StoreError::Denied(Denied::ApprovalRequired))
}

fn write_decision(
    tx: &Connection,
    by: &Actor<'_>,
    asked: &Asked,
    channel: Channel,
    decision: &str,
    proof_id: Option<&str>,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO approval_decisions (approval_id, principal_id, session_id, channel, decision, \
         presence_proof_id, plan_digest, scope_digest, decided_at_ms) VALUES (?1, ?2, ?3, ?9, ?4, ?5, ?6, ?7, ?8)",
        params![
            asked.id,
            by.principal_id,
            by.session_id,
            decision,
            proof_id,
            asked.plan_digest,
            asked.scope_digest,
            by.now_ms,
            channel.as_str()
        ],
    )?;
    Ok(())
}

/// Umurnya dihitung sejak orangnya hadir, bukan sejak dicatat.
pub(crate) fn write_proof(
    tx: &Connection,
    by: &Actor<'_>,
    proof: &NewProof<'_>,
    purpose: Purpose,
    subject: &str,
) -> Result<String, StoreError> {
    if !(0..APPROVAL_MS).contains(&proof.age_ms) {
        return Err(Denied::PresenceRequired.into());
    }
    let (id, since) = (new_id(), by.now_ms - proof.age_ms);
    tx.execute(
        "INSERT INTO presence_proofs (id, principal_id, session_id, method, purpose, subject_id, verified_at_ms, \
         expires_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            id,
            by.principal_id,
            by.session_id,
            proof.method,
            purpose.as_str(),
            subject,
            since,
            since + APPROVAL_MS
        ],
    )?;
    Ok(id)
}

/// Bukti untuk run ini yang masih cukup lama berlaku, dari orang dan sesi yang sama.
fn usable_proof(tx: &Connection, by: &Actor<'_>, run_id: &str) -> Result<Option<String>, StoreError> {
    Ok(tx
        .query_row(
            "SELECT id FROM presence_proofs WHERE purpose = 'automation_run' AND subject_id = ?1 \
             AND principal_id = ?2 AND session_id = ?3 AND verified_at_ms <= ?4 AND expires_at_ms > ?4 + ?5 \
             ORDER BY verified_at_ms DESC LIMIT 1",
            params![run_id, by.principal_id, by.session_id, by.now_ms, PROOF_SPARE_MS],
            |row| row.get(0),
        )
        .optional()?)
}

/// Rencana masih berasal dari versi yang aktif, dan semua izinnya masih sama persis.
fn is_current(tx: &Connection, plan: &Plan) -> Result<(), StoreError> {
    let project: Option<String> = tx
        .query_row(
            "SELECT w.project_id FROM automation_workflows w JOIN workflow_versions v ON v.id = w.active_version_id \
             WHERE w.state = 'active' AND v.id = ?1 AND v.definition_digest = ?2",
            [&plan.version_id, &plan.definition_digest],
            |row| row.get(0),
        )
        .optional()?;
    open_project(tx, &project.ok_or(Denied::PlanChanged)?)?;
    let grants = targets(tx)?;
    for step in &plan.steps {
        let grant = grants
            .iter()
            .find(|grant| grant.id == step.target.id && grant.is_enabled)
            .ok_or(Denied::TargetDisabled)?;
        let is_same = grant.version == step.target.grant_version
            && grant.app == step.target.app
            && grant.name == step.target.name;
        if !is_same {
            return Err(Denied::TargetChanged.into());
        }
        if !grant.allowed.contains(&step.action.key()) {
            return Err(Denied::TargetDisabled.into());
        }
    }
    Ok(())
}

pub(crate) fn targets(conn: &Connection) -> Result<Vec<AppGrant>, StoreError> {
    let mut statement = conn.prepare(
        "SELECT id, display_name, platform, app_identity, signer_identity, allowed_actions_json, grant_version, \
         enabled, reads_on_request FROM automation_targets ORDER BY display_name, id",
    )?;
    let rows = statement.query_map([], |row| {
        let actions: Vec<String> =
            serde_json::from_str(&row.get::<_, String>(5)?).map_err(|_| rusqlite::Error::InvalidQuery)?;
        let allowed = actions.iter().map(|action| ActionKey::parse(action)).collect::<Option<_>>();
        Ok(AppGrant {
            id: row.get(0)?,
            name: row.get(1)?,
            app: App {
                platform: word(row, 2, Platform::parse)?,
                id: row.get(3)?,
                signer: word(row, 4, Signer::parse)?,
            },
            allowed: allowed.ok_or(rusqlite::Error::InvalidQuery)?,
            version: row.get(6)?,
            is_enabled: row.get(7)?,
            reads_on_request: row.get(8)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Pertanyaan `a` dibuat untuk chat yang masih boleh mengelola tim, dan dijawab orang yang dipasangkan di sana.
const IN_CHARGE: &str = "EXISTS (SELECT 1 FROM chat_approvals q JOIN chat_managers g ON g.proof_id = q.proof_id \
                         JOIN telegram_pairings t ON t.id = g.pairing_id AND t.state = 'active' \
                           AND t.principal_id = d.principal_id \
                         JOIN telegram_connections c ON c.id = t.connection_id AND c.state = 'active' \
                         WHERE q.approval_id = a.id)";

fn approval(conn: &Connection, filter: &str, id: &str) -> Result<Option<Approval>, StoreError> {
    let digest = |row: &Row<'_>, column| word(row, column, Digest::parse);
    Ok(conn
        .query_row(
            &format!(
                "SELECT a.id, a.state, a.workflow_run_id, a.step_run_id, a.risk, a.plan_digest, a.scope_digest, \
                 a.session_id, a.kill_switch_epoch, a.created_at_ms, a.expires_at_ms, d.principal_id, d.session_id, \
                 d.channel, d.decision = 'approve', d.decided_at_ms, p.purpose, p.subject_id, p.principal_id, \
                 p.session_id, p.verified_at_ms, p.expires_at_ms, {IN_CHARGE} FROM approval_requests a \
                 LEFT JOIN approval_decisions d ON d.approval_id = a.id \
                 LEFT JOIN presence_proofs p ON p.id = d.presence_proof_id \
                 WHERE {filter} ORDER BY a.created_at_ms DESC, a.id DESC LIMIT 1"
            ),
            [id],
            |row| {
                let proof = match row.get::<_, Option<String>>(16)? {
                    Some(_) => Some(Proof {
                        purpose: word(row, 16, Purpose::parse)?,
                        subject: row.get(17)?,
                        principal_id: row.get(18)?,
                        session_id: row.get(19)?,
                        verified_at_ms: row.get(20)?,
                        expires_at_ms: row.get(21)?,
                    }),
                    None => None,
                };
                let decided = match row.get::<_, Option<String>>(11)? {
                    Some(principal_id) => Some(Decided {
                        principal_id,
                        session_id: row.get(12)?,
                        channel: word(row, 13, Channel::parse)?,
                        is_chat_in_charge: row.get(22)?,
                        is_approved: row.get(14)?,
                        at_ms: row.get(15)?,
                        proof,
                    }),
                    None => None,
                };
                Ok(Approval {
                    id: row.get(0)?,
                    state: word(row, 1, ApprovalState::parse)?,
                    run_id: row.get(2)?,
                    step_run_id: row.get(3)?,
                    risk: word(row, 4, Risk::parse)?,
                    plan_digest: digest(row, 5)?,
                    scope_digest: digest(row, 6)?,
                    session_id: row.get(7)?,
                    epoch: row.get(8)?,
                    created_at_ms: row.get(9)?,
                    expires_at_ms: row.get(10)?,
                    decided,
                })
            },
        )
        .optional()?)
}

/// Menaikkan versi workflow dan mengembalikan statusnya sebelum diubah.
fn change_workflow(
    tx: &Connection,
    by: &Actor<'_>,
    id: &str,
    expected_version: i64,
) -> Result<WorkflowState, StoreError> {
    let (state, version) = tx
        .query_row("SELECT state, version FROM automation_workflows WHERE id = ?1", [id], |row| {
            Ok((word(row, 0, WorkflowState::parse)?, row.get::<_, i64>(1)?))
        })
        .optional()?
        .ok_or(StoreError::Missing)?;
    if version != expected_version {
        return Err(StoreError::VersionConflict);
    }
    tx.execute(
        "UPDATE automation_workflows SET version = version + 1, updated_at_ms = ?2 WHERE id = ?1",
        params![id, by.now_ms],
    )?;
    Ok(state)
}

fn move_step(tx: &Connection, id: &str, from: StepStatus, to: StepStatus) -> Result<(), StoreError> {
    let changed = tx.execute(
        "UPDATE workflow_step_runs SET status = ?3 WHERE id = ?1 AND status = ?2",
        [id, from.as_str(), to.as_str()],
    )?;
    if changed == 1 { Ok(()) } else { Err(StoreError::InvalidState) }
}

fn move_flow(tx: &Connection, id: &str, to: FlowStatus, now_ms: i64) -> Result<(), StoreError> {
    let changed = tx.execute(
        &format!(
            "UPDATE workflow_runs SET status = ?2, version = version + 1, \
             active_ms = active_ms + CASE WHEN ?3 AND active_since_ms IS NOT NULL \
               THEN max(0, ?4 - active_since_ms) ELSE 0 END, \
             active_since_ms = CASE WHEN ?3 THEN NULL ELSE coalesce(active_since_ms, ?4) END, \
             waiting_since_ms = CASE WHEN ?3 THEN ?4 END \
             WHERE id = ?1 AND status IN {UNFINISHED}"
        ),
        params![id, to.as_str(), to == FlowStatus::PendingApproval, now_ms],
    )?;
    if changed == 0 {
        return Err(StoreError::InvalidState);
    }
    journal(tx, ("flow", id), "flow.status", &json!({ "status": to.as_str() }), now_ms)
}

/// Mencabut persetujuan yang belum dipakai.
fn revoke_open(tx: &Connection, run_id: &str) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE approval_requests SET state = 'revoked' WHERE workflow_run_id = ?1 AND state IN ('pending','approved')",
        [run_id],
    )?;
    Ok(())
}

/// Langkah yang sama dengan izin aplikasinya yang sekarang. Persetujuan barunya mengikat izin itu.
fn with_current_grants(tx: &Connection, plan: Plan) -> Result<Plan, StoreError> {
    let grants = targets(tx)?;
    let refresh = |step: Step| {
        let grant = grants.iter().find(|grant| grant.id == step.target.id).ok_or(Denied::TargetDisabled)?;
        let target = Target {
            id: grant.id.clone(),
            name: grant.name.clone(),
            app: grant.app.clone(),
            grant_version: grant.version,
        };
        Ok::<_, StoreError>(Step { target, ..step })
    };
    let steps = plan.steps.iter().cloned().map(refresh).collect::<Result<_, _>>()?;
    let plan = Plan { steps, ..plan };
    plan.check()?;
    Ok(plan)
}

/// Run yang sudah dimulai dan belum selesai. Paling banyak satu.
fn started(tx: &Connection) -> Result<Option<String>, StoreError> {
    Ok(unfinished(tx, "started_at_ms IS NOT NULL", [])?.pop())
}

pub(crate) fn unfinished(
    tx: &Connection,
    filter: &str,
    values: impl rusqlite::Params,
) -> Result<Vec<String>, StoreError> {
    let sql = format!("SELECT id FROM workflow_runs WHERE status IN {UNFINISHED} AND {filter}");
    let mut statement = tx.prepare(&sql)?;
    let rows = statement.query_map(values, |row| row.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn has(tx: &Connection, sql: &str, id: &str) -> Result<bool, StoreError> {
    Ok(tx.prepare(sql)?.exists([id])?)
}

/// Seperti [`Workspace::read_texts`], bersama run dan urutan langkah yang membacanya.
pub(crate) fn texts_of(
    conn: &Connection,
    run_id: &str,
) -> Result<Vec<(String, usize, ReadText)>, StoreError> {
    let mut statement = conn.prepare(
        "WITH RECURSIVE chain(id, up) AS ( \
           SELECT id, resumed_from FROM workflow_runs WHERE id = ?1 \
           UNION SELECT r.id, r.resumed_from FROM workflow_runs r JOIN chain ON r.id = chain.up) \
         SELECT s.number, s.evidence_json ->> 'text', coalesce(s.evidence_json ->> 'is_cut', 0), \
         s.workflow_run_id, s.ordinal FROM workflow_step_runs s JOIN chain ON chain.id = s.workflow_run_id \
         WHERE s.status = 'verified' AND s.action_key = 'ui.read' ORDER BY s.number",
    )?;
    let rows = statement.query_map([run_id], |row| {
        let text = ReadText { number: row.get(0)?, text: row.get(1)?, is_cut: row.get(2)? };
        Ok((row.get(3)?, row.get(4)?, text))
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Batas teks yang disimpan, menurut langkah di rencananya.
fn read_chars(tx: &Connection, step_id: &str) -> Result<usize, StoreError> {
    let (plan, ordinal): (String, usize) = tx.query_row(
        "SELECT r.plan_json, s.ordinal FROM workflow_step_runs s JOIN workflow_runs r ON r.id = s.workflow_run_id \
         WHERE s.id = ?1",
        [step_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let step =
        Plan::read(&plan).ok().and_then(|plan| plan.step(ordinal).map(|step| step.action.read_chars()));
    Ok(step.unwrap_or(READ_CHARS))
}

/// Skema hanya mengenal cara lewat layar untuk yang murni membaca dan yang mengirim. Membaca sambil menggulir atau
/// membuka percakapan dikenali dari kelas risikonya: hanya itu 'ui.read' yang bukan 'read_only'.
const fn surface(action: &Action) -> &'static str {
    match action {
        Action::ScreenRead { .. }
        | Action::ScreenType { .. }
        | Action::ScreenPress { .. }
        | Action::ScreenDrag { .. }
        | Action::ScreenReply { .. } => "screen",
        _ => "ui",
    }
}

/// Aksi yang belum dikenal skemanya disimpan sebagai padanannya. Aksi yang tepat ada di rencananya, dan digest-nya
/// ikut di baris ini.
const fn stored_key(action: &Action) -> &'static str {
    match action {
        Action::ScreenRead { .. } | Action::ScreenScroll { .. } | Action::ScreenTour { .. } => {
            ActionKey::Read.as_str()
        }
        Action::ScreenType { .. } | Action::ScreenReply { .. } | Action::Select { .. } => {
            ActionKey::SetText.as_str()
        }
        Action::ScreenPress { .. }
        | Action::ScreenDrag { .. }
        | Action::Menu { .. }
        | Action::Key { .. }
        | Action::Shortcut { .. } => ActionKey::Invoke.as_str(),
        Action::OpenFile { .. } | Action::OpenUrl { .. } => ActionKey::Launch.as_str(),
        _ => action.key().as_str(),
    }
}
