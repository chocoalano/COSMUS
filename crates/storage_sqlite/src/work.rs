//! Proyek, tugas, run, review, dan XP. Invariannya ada di `docs/03-database.md` bagian "Aturan integritas".

use std::collections::HashMap;

use cosmus_approval::Denied;
use cosmus_domain::{
    address::BaseUrl,
    automation::Purpose,
    cost::Price,
    crew::{Verdict, stuck, verdict},
    is_readable, new_id,
    schedule::is_date,
    work::{
        Ability, Decision, EXCERPTS_PER_RUN, ExecutionKind, INSTRUCTION_CHARS, NOTE_CHARS, Priority,
        Provider, Region, Role, Route, RunStatus, TITLE_CHARS, TaskStatus, Template, closes_a_loop, excerpt,
        is_note,
    },
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::{
    AppSight, Call, CloudModel, CrewError, Lack, NewProof, Outcome, Reading, ReportOf, StoreError, Workspace,
    audit::Entry,
    automation::write_proof,
    chat::can_go_on,
    connectors::{self, MissionJob},
    control::{self, ControlJob},
    crew::{self, Stage},
    documents::version_text,
    hex, hex_digest, learned,
    ledger::{CALL_COLUMNS, call_at},
    plans,
    replies::{self, is_going_out},
    reports::{lack_of, report_of},
    word,
};

/// Satu persetujuan memberi XP satu kali untuk tiap tugas.
/// Permintaan yang sama masih dikenali selama ini.
const REQUESTS_MS: i64 = 30 * 24 * 60 * 60 * 1000;
/// Umur jurnal perubahan selain riwayat tugas.
const CHANGES_MS: i64 = 180 * 24 * 60 * 60 * 1000;
const APPROVAL_RULE: &str = "approval";
const RUNS_SHOWN: usize = 20;
/// Rekan yang disebutkan kepada seorang agen.
const COLLEAGUES: usize = 20;
/// Catatan revisi terdahulu yang ikut dibacakan.
const EARLIER_NOTES: usize = 5;
/// Persetujuan pengiriman ke cloud berlaku 30 menit.
const APPROVED_FOR_MS: i64 = 30 * 60 * 1000;

/// Siapa yang meminta. Berasal dari sesi yang baru diperiksa, tidak pernah dari isi permintaan.
#[derive(Debug, Clone, Copy)]
pub struct Actor<'a> {
    pub principal_id: &'a str,
    pub session_id: &'a str,
    pub now_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub version: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct TaskDraft<'a> {
    pub title: &'a str,
    pub instructions: &'a str,
    pub agent_id: Option<&'a str>,
    pub template: Template,
    pub waits_for: &'a [String],
    pub terms: Terms<'a>,
}

/// Kapan sebuah tugas dikerjakan. Bawaannya tanpa tenggat dan menunggu dimulai orang.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Terms<'a> {
    /// Mulai sendiri di perangkat ini begitu semua prasyaratnya disetujui.
    pub starts_itself: bool,
    /// Tanggal seperti `2026-12-31`.
    pub due_on: Option<&'a str>,
    pub priority: Priority,
}

impl Default for Terms<'_> {
    fn default() -> Self {
        Self { starts_itself: false, due_on: None, priority: Priority::Normal }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Task {
    pub id: String,
    pub agent_id: Option<String>,
    pub title: String,
    pub instructions: String,
    pub template: Template,
    pub status: TaskStatus,
    pub reward_xp: i64,
    pub version: i64,
    pub waits_for: Vec<Prerequisite>,
    pub starts_itself: bool,
    pub due_on: Option<String>,
    pub priority: Priority,
    /// Menunggu tinjauan, tetapi jawaban terakhirnya bukan hasil.
    pub is_stuck: bool,
}

/// Nama bahan yang harus diperiksa sebuah run pemeriksaan.
pub const CHECKED_RESULT: &str = "Hasil yang harus diperiksa";

/// Awal jawaban terakhir tugas `t` yang menunggu tinjauan, cukup untuk mengenali tandanya.
pub(crate) const LAST_WORDS: &str = "CASE WHEN t.status = 'review' THEN (SELECT substr(s.result_text, 1, 64) FROM work_results r \
     JOIN task_results s ON s.run_id = r.id WHERE r.task_id = t.id ORDER BY r.queued_at_ms DESC, r.id DESC LIMIT 1) END";

pub(crate) fn is_stuck(row: &Row<'_>, at: usize) -> rusqlite::Result<bool> {
    Ok(row.get::<_, Option<String>>(at)?.is_some_and(|words| stuck(&words).is_some()))
}

impl Task {
    pub fn is_blocked(&self) -> bool {
        self.waits_for.iter().any(|needed| !needed.is_approved)
    }
}

/// Pekerjaan seorang agen yang ditampilkan di kantor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assignment {
    pub task_id: String,
    pub project_id: String,
    pub title: String,
    pub template: Template,
    pub status: TaskStatus,
    /// Menunggu keterangan, bukan persetujuan.
    pub is_stuck: bool,
}

/// Tugas yang bisa dimulai sekarang, atau yang tinggal menunggu tugas sebelumnya disetujui.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadyWork {
    pub task_id: String,
    pub project_id: String,
    pub agent_id: String,
    pub title: String,
    pub template: Template,
    pub status: TaskStatus,
    pub version: i64,
    /// Tugas pertama yang belum disetujui.
    pub waits_for: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prerequisite {
    pub task_id: String,
    pub title: String,
    pub is_approved: bool,
}

/// Potongan sebuah versi dokumen, dalam nomor karakter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub version_id: String,
    pub start: usize,
    pub end: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub input_tokens: i64,
    pub output_tokens: i64,
    pub model_calls: i64,
}

/// Cara mengerjakan sebuah run.
#[derive(Debug, Clone, Copy)]
pub enum How<'a> {
    Rules,
    Local {
        profile_id: &'a str,
        profile_version: i64,
        limits: Limits,
    },
    /// Peminta sudah menyetujui isi dengan `digest` ini. ID run dipilih saat pratinjau, karena ikut dikirim.
    Cloud {
        run_id: &'a str,
        profile_id: &'a str,
        profile_version: i64,
        limits: Limits,
        digest: &'a str,
    },
    /// Langkahnya dipilih agen coding di luar COSMUS. Tidak ada model yang dipanggil.
    Guest,
}

/// Model yang dipilih untuk sebuah run.
struct Choice<'a> {
    route: Route,
    profile_id: &'a str,
    version: i64,
    model_ref: String,
    limits: Limits,
    digest: Option<&'a str>,
}

#[derive(Debug, Clone, Copy)]
pub struct RunRequest<'a> {
    pub task_id: &'a str,
    pub expected_version: i64,
    pub how: How<'a>,
    pub sources: &'a [Source],
    pub request_key: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub struct NewProfile<'a> {
    pub title: &'a str,
    pub model_ref: &'a str,
    /// Asal modelnya, misalnya `simulation`.
    pub scope: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModelProfile {
    pub id: String,
    pub title: String,
    pub model_ref: String,
    pub scope: String,
    /// `None` untuk model lokal.
    pub cloud: Option<CloudModel>,
    /// `None` untuk model lokal, dan untuk koneksi yang harganya belum diisi.
    pub price: Option<Price>,
    pub version: i64,
}

/// Peran agen saat run diminta.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRole {
    pub name: String,
    pub instructions: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Colleague {
    pub name: String,
    pub role: String,
}

/// Pekerjaan yang sudah diklaim, lengkap dengan salinan isinya saat run dibuat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub run_id: String,
    pub task_id: String,
    pub route: Route,
    pub template: Template,
    pub title: String,
    pub instructions: String,
    pub agent_name: String,
    /// `None` untuk run yang diminta sebelum peran punya instruksi.
    pub role: Option<JobRole>,
    /// Agen aktif lain yang boleh diusulkan untuk melanjutkan pekerjaannya. Hanya untuk tugas umum.
    pub colleagues: Vec<Colleague>,
    pub inputs: Vec<Input>,
    /// Hanya untuk model, dan hanya bila tugasnya diminta revisi.
    pub revision: Option<Revision>,
    /// Memeriksa hasil agen lain, yang ada di bahannya sebagai [`CHECKED_RESULT`].
    pub is_check: bool,
    /// Percakapan yang diminta dibalas orangnya. Hasilnya adalah isi pesannya.
    pub replies_to: Option<String>,
    /// Hanya untuk run yang mengendalikan sebuah aplikasi.
    pub control: Option<ControlJob>,
    pub mission: Option<MissionJob>,
    pub model_ref: Option<String>,
    pub limits: Option<Limits>,
    pub cloud: Option<CloudModel>,
    /// Nama entri kunci provider di vault. Hanya untuk run cloud.
    pub secret_ref: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Revision {
    /// Yang diminta peninjau.
    pub note: String,
    /// Hasil yang ditinjau saat itu.
    pub result: String,
    /// Catatan dari revisi sebelumnya, yang terlama lebih dulu.
    pub earlier: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Input {
    pub label: String,
    pub text: String,
    pub kind: InputKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputKind {
    /// Hasil prasyarat yang disetujui.
    Result,
    /// Cuplikan dokumen.
    Excerpt,
    /// Daftar yang terlihat di aplikasi lain saat usulan langkahnya diminta.
    Sight,
    /// Teks yang dibaca sebuah run dari aplikasi lain, untuk dilaporkan.
    Reading {
        is_cut: bool,
        /// Yang terbaru ada di akhir, jadi yang dipotong adalah awalnya.
        ends_newest: bool,
    },
}

#[derive(Debug, Clone, Copy)]
pub enum Finish<'a> {
    Succeeded {
        text: &'a str,
    },
    Failed {
        code: &'a str,
        /// Bagian jawaban yang sempat diterima.
        partial: Option<&'a str>,
    },
    /// Provider sedang membatasi permintaan. Waktunya kosong bila provider tidak menyebutnya.
    Limited {
        retry_at_ms: Option<i64>,
    },
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cancel {
    /// Belum sempat berjalan.
    Done,
    /// Sedang berjalan, jadi pekerjanya yang harus berhenti.
    Asked,
}

#[derive(Debug, Clone, Copy)]
pub struct NewReview<'a> {
    pub run_id: &'a str,
    /// Versi tugas yang dilihat peninjau.
    pub expected_version: i64,
    pub decision: Decision,
    pub note: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskDetail {
    /// Yang terbaru lebih dulu.
    pub runs: Vec<Run>,
    /// Aplikasi yang langkahnya disusun tugas ini.
    pub sight: Option<AppSight>,
    /// Run yang dilaporkan tugas ini, dan yang dibacanya.
    pub report: Option<ReportOf>,
    /// Bahan yang diminta tugas ini belum ada.
    pub lack: Option<Lack>,
    /// Hasil yang disetujui masih bisa dilanjutkan dengan tugas baru.
    pub can_go_on: bool,
    pub history: Vec<Change>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Run {
    pub id: String,
    pub status: RunStatus,
    pub route: Route,
    pub queued_at_ms: i64,
    pub finished_at_ms: Option<i64>,
    pub error_code: Option<String>,
    pub retry_at_ms: Option<i64>,
    pub result: Option<String>,
    /// Jawaban yang terpotong. Tidak bisa disetujui atau dijadikan rencana.
    pub partial: Option<String>,
    pub sources: Vec<UsedSource>,
    pub calls: Vec<Call>,
    pub review: Option<Review>,
    /// Workflow yang dibuat dari usulan di hasilnya.
    pub workflow_id: Option<String>,
    /// Memeriksa hasil agen lain, jadi tidak bisa ditinjau sendiri.
    pub is_check: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsedSource {
    pub source: Source,
    pub title: String,
    pub number: i64,
    pub text: String,
    /// Dokumennya sudah dihapus, jadi judul dan teksnya kosong.
    pub is_gone: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    pub decision: Decision,
    pub note: String,
    pub reviewer: String,
    pub at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Change {
    pub to: TaskStatus,
    /// Kata kunci seperti `run.started`. Kalimatnya disusun antarmuka.
    pub reason: String,
    pub at_ms: i64,
}

// Proyek dan tugas

impl Workspace {
    pub fn create_project(
        &self,
        by: &Actor<'_>,
        name: &str,
        request_key: &str,
    ) -> Result<String, StoreError> {
        let name = title(name)?;
        let tx = self.conn.unchecked_transaction()?;
        let id = self.once(&tx, by, "project.create", request_key, &[name], || {
            let id = new_id();
            tx.execute(
                "INSERT INTO projects (id, name, status, created_at_ms, updated_at_ms) VALUES (?1, ?2, 'active', ?3, ?3)",
                params![id, name, by.now_ms],
            )?;
            self.allowed(&tx, by, "project.create", ("project", &id), json!({}))?;
            Ok(id)
        })?;
        tx.commit()?;
        Ok(id)
    }

    /// Ditolak selama masih ada run yang antre atau berjalan.
    pub fn archive_project(&self, by: &Actor<'_>, id: &str, expected_version: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        open_project(&tx, id)?;
        let is_working = tx
            .prepare(
                "SELECT 1 FROM tasks WHERE project_id = ?1 AND status IN ('queued','running') UNION ALL \
                 SELECT 1 FROM workflow_runs r JOIN workflow_versions v ON v.id = r.workflow_version_id \
                 JOIN automation_workflows w ON w.id = v.workflow_id \
                 WHERE w.project_id = ?1 AND r.started_at_ms IS NOT NULL AND r.finished_at_ms IS NULL",
            )?
            .exists([id])?;
        if is_working {
            return Err(StoreError::InvalidState);
        }
        let changed = tx.execute(
            "UPDATE projects SET status = 'archived', version = version + 1, updated_at_ms = ?3 WHERE id = ?1 AND version = ?2",
            params![id, expected_version, by.now_ms],
        )?;
        if changed == 0 {
            return Err(StoreError::VersionConflict);
        }
        self.allowed(&tx, by, "project.archive", ("project", id), json!({}))?;
        tx.commit()?;
        Ok(())
    }

    pub fn projects(&self) -> Result<Vec<Project>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, name, version FROM projects WHERE status = 'active' ORDER BY created_at_ms, id",
        )?;
        let rows = statement
            .query_map([], |row| Ok(Project { id: row.get(0)?, name: row.get(1)?, version: row.get(2)? }))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn create_task(
        &self,
        by: &Actor<'_>,
        project_id: &str,
        draft: &TaskDraft<'_>,
        request_key: &str,
    ) -> Result<String, StoreError> {
        let name = check_draft(draft)?;
        let mut payload = vec![
            project_id,
            name,
            draft.instructions,
            draft.agent_id.unwrap_or_default(),
            draft.template.as_str(),
            if draft.terms.starts_itself { "itself" } else { "" },
            draft.terms.due_on.unwrap_or_default(),
            draft.terms.priority.as_str(),
        ];
        payload.extend(draft.waits_for.iter().map(String::as_str));
        let tx = self.conn.unchecked_transaction()?;
        let id = self.once(&tx, by, "task.create", request_key, &payload, || {
            let id = insert_task(&tx, project_id, draft, "task.created", by)?;
            self.allowed(&tx, by, "task.create", ("task", &id), json!({ "project_id": project_id }))?;
            Ok(id)
        })?;
        tx.commit()?;
        Ok(id)
    }

    /// Mengganti isi tugas yang tidak sedang dikerjakan. Jenis pekerjaannya tetap.
    pub fn update_task(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: i64,
        draft: &TaskDraft<'_>,
    ) -> Result<(), StoreError> {
        let name = check_draft(draft)?;
        let tx = self.conn.unchecked_transaction()?;
        let task = stored_task(&tx, id, Some(expected_version))?;
        if !task.status.is_editable() || task.template != draft.template {
            return Err(StoreError::InvalidState);
        }
        open_project(&tx, &task.project_id)?;
        // Tugas milik agen yang sedang nonaktif tetap bisa diperbaiki isinya.
        if draft.agent_id != task.agent_id.as_deref() {
            check_agent(&tx, draft.agent_id)?;
        }
        write_dependencies(&tx, &task.project_id, id, draft.waits_for)?;
        tx.execute(
            "UPDATE tasks SET title = ?2, instructions = ?3, agent_id = ?4, version = version + 1, updated_at_ms = ?5, \
             starts_for = ?6, due_on = ?7, priority = ?8 WHERE id = ?1",
            params![
                id,
                name,
                draft.instructions,
                draft.agent_id,
                by.now_ms,
                draft.terms.starts_itself.then_some(by.principal_id),
                draft.terms.due_on,
                draft.terms.priority.as_str()
            ],
        )?;
        let status = status_of(draft);
        if task.status != TaskStatus::RevisionRequested && task.status != status {
            tx.execute("UPDATE tasks SET status = ?2 WHERE id = ?1", [id, status.as_str()])?;
            note_status(&tx, id, status, "task.edited", by.now_ms)?;
        }
        self.allowed(&tx, by, "task.update", ("task", id), json!({ "version": expected_version + 1 }))?;
        tx.commit()?;
        Ok(())
    }

    pub fn kind_of_task(&self, id: &str) -> Result<ExecutionKind, StoreError> {
        Ok(stored_task(&self.conn, id, None)?.template.kind())
    }

    /// Tugas proyek yang belum diarsipkan.
    pub fn tasks(&self, project_id: &str) -> Result<Vec<Task>, StoreError> {
        let mut waits_for: HashMap<String, Vec<Prerequisite>> = HashMap::new();
        let mut statement = self.conn.prepare(
            "SELECT d.task_id, p.id, p.title, EXISTS (SELECT 1 FROM task_reviews rv WHERE rv.task_id = p.id AND \
             rv.decision = 'approved') FROM tasks t JOIN task_dependencies d ON d.task_id = t.id \
             JOIN tasks p ON p.id = d.prerequisite_task_id WHERE t.project_id = ?1 ORDER BY p.created_at_ms, p.id",
        )?;
        let mut rows = statement.query([project_id])?;
        while let Some(row) = rows.next()? {
            let needed = Prerequisite { task_id: row.get(1)?, title: row.get(2)?, is_approved: row.get(3)? };
            waits_for.entry(row.get(0)?).or_default().push(needed);
        }
        let mut statement = self.conn.prepare(&format!(
            "SELECT t.id, t.agent_id, t.title, t.instructions, t.template_key, t.status, t.reward_xp, t.version, \
             t.starts_for IS NOT NULL, t.due_on, t.priority, {LAST_WORDS} FROM tasks t \
             WHERE t.project_id = ?1 AND t.status <> 'archived' ORDER BY t.created_at_ms, t.id"
        ))?;
        let rows = statement.query_map([project_id], |row| {
            let id: String = row.get(0)?;
            Ok(Task {
                waits_for: waits_for.remove(&id).unwrap_or_default(),
                id,
                agent_id: row.get(1)?,
                title: row.get(2)?,
                instructions: row.get(3)?,
                template: word(row, 4, Template::parse)?,
                status: word(row, 5, TaskStatus::parse)?,
                reward_xp: row.get(6)?,
                version: row.get(7)?,
                starts_itself: row.get(8)?,
                due_on: row.get(9)?,
                priority: word(row, 10, Priority::parse)?,
                is_stuck: is_stuck(row, 11)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Satu pekerjaan yang belum selesai untuk tiap agen, menurut ID agennya. Yang berjalan didahulukan, lalu yang
    /// menunggu tinjauan.
    pub fn assignments(&self) -> Result<HashMap<String, Assignment>, StoreError> {
        let mut statement = self.conn.prepare(
            &format!("SELECT t.agent_id, t.id, t.project_id, t.title, t.template_key, t.status, {LAST_WORDS} FROM tasks t \
             JOIN projects p ON p.id = t.project_id AND p.status = 'active' \
             WHERE t.agent_id IS NOT NULL AND t.status NOT IN ('approved', 'archived') \
             ORDER BY CASE t.status WHEN 'running' THEN 0 WHEN 'review' THEN 1 WHEN 'queued' THEN 2 \
             WHEN 'revision_requested' THEN 3 WHEN 'ready' THEN 4 ELSE 5 END, t.created_at_ms, t.id"),
        )?;
        let rows = statement.query_map([], |row| {
            let work = Assignment {
                task_id: row.get(1)?,
                project_id: row.get(2)?,
                title: row.get(3)?,
                template: word(row, 4, Template::parse)?,
                status: word(row, 5, TaskStatus::parse)?,
                is_stuck: is_stuck(row, 6)?,
            };
            Ok((row.get(0)?, work))
        })?;
        let mut found = HashMap::new();
        for row in rows {
            let (agent, work) = row?;
            found.entry(agent).or_insert(work);
        }
        Ok(found)
    }

    /// Yang siap dari semua proyek aktif, selama agennya masih bekerja. Urutannya sama dengan daftar di halaman Tugas.
    pub fn ready_work(&self) -> Result<Vec<ReadyWork>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT t.id, t.project_id, t.agent_id, t.title, t.template_key, t.status, t.version, \
             (SELECT p.id FROM task_dependencies d JOIN tasks p ON p.id = d.prerequisite_task_id \
              WHERE d.task_id = t.id AND NOT EXISTS (SELECT 1 FROM task_reviews v WHERE v.task_id = p.id \
              AND v.decision = 'approved') ORDER BY p.created_at_ms, p.id LIMIT 1) \
             FROM tasks t JOIN projects o ON o.id = t.project_id AND o.status = 'active' \
             JOIN agents a ON a.id = t.agent_id AND a.active = 1 AND a.archived_at_ms IS NULL \
             WHERE t.status IN ('ready', 'revision_requested') \
             ORDER BY CASE t.priority WHEN 'high' THEN 0 WHEN 'low' THEN 2 ELSE 1 END, t.due_on IS NULL, t.due_on, \
             t.created_at_ms, t.id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ReadyWork {
                task_id: row.get(0)?,
                project_id: row.get(1)?,
                agent_id: row.get(2)?,
                title: row.get(3)?,
                template: word(row, 4, Template::parse)?,
                status: word(row, 5, TaskStatus::parse)?,
                version: row.get(6)?,
                waits_for: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn agent_xp(&self) -> Result<HashMap<String, i64>, StoreError> {
        let mut statement =
            self.conn.prepare("SELECT agent_id, sum(points) FROM xp_events GROUP BY agent_id")?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

// Model

impl Workspace {
    /// Profil untuk model lokal ini, dibuat bila belum ada.
    pub fn ensure_profile(&self, new: &NewProfile<'_>, now_ms: i64) -> Result<ModelProfile, StoreError> {
        let known = || -> Result<Option<ModelProfile>, StoreError> {
            let is_same = |known: &ModelProfile| known.cloud.is_none() && known.model_ref == new.model_ref;
            Ok(self.profiles()?.into_iter().find(is_same))
        };
        if let Some(known) = known()? {
            return Ok(known);
        }
        self.conn.execute(
            "INSERT INTO model_profiles (id, title, route, provider_key, model_ref, parameters_json, updated_at_ms) \
             VALUES (?1, ?2, 'gguf', 'llama_cpp', ?3, ?4, ?5)",
            params![new_id(), new.title, new.model_ref, json!({ "scope": new.scope }).to_string(), now_ms],
        )?;
        known()?.ok_or(StoreError::Missing)
    }

    /// Model lokal dan koneksi cloud yang masih dipakai.
    pub fn profiles(&self) -> Result<Vec<ModelProfile>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, title, model_ref, coalesce(json_extract(parameters_json, '$.scope'), 'local'), version, \
             route, provider_key, region_key, base_url, k.input_micros, k.output_micros FROM model_profiles p \
             LEFT JOIN model_prices k ON k.profile_id = p.id WHERE active = 1 ORDER BY title, id",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(ModelProfile {
                id: row.get(0)?,
                title: row.get(1)?,
                model_ref: row.get(2)?,
                scope: row.get(3)?,
                version: row.get(4)?,
                cloud: cloud_at(row, 5)?,
                price: row
                    .get::<_, Option<i64>>(9)?
                    .zip(row.get(10)?)
                    .map(|(input, output)| Price { input, output }),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

// Run

impl Workspace {
    /// Memasukkan satu run lokal ke antrean bersama salinan isi tugas, sumber, dan batasnya.
    pub fn start_run(&self, by: &Actor<'_>, request: &RunRequest<'_>) -> Result<String, StoreError> {
        if matches!(request.how, How::Cloud { .. }) {
            return Err(Denied::PresenceRequired.into());
        }
        self.queue_run(by, request, None)
    }

    /// Seperti [`Self::start_run`], untuk isi yang keluar dari perangkat. `proof` adalah bukti kehadiran untuk run
    /// ini, dan menjadi bagian dari persetujuan pengirimannya.
    pub fn start_cloud_run(
        &self,
        by: &Actor<'_>,
        request: &RunRequest<'_>,
        proof: &NewProof<'_>,
    ) -> Result<String, StoreError> {
        self.queue_run(by, request, Some(proof))
    }

    fn queue_run(
        &self,
        by: &Actor<'_>,
        request: &RunRequest<'_>,
        proof: Option<&NewProof<'_>>,
    ) -> Result<String, StoreError> {
        // Hanya bagian dari sesi yang disetujui, lewat `start_control`.
        if matches!(request.how, How::Guest) {
            return Err(StoreError::InvalidState);
        }
        let mut payload = vec![request.task_id.to_owned(), format!("{:?}", request.how)];
        payload.extend(request.sources.iter().map(|source| format!("{source:?}")));
        let payload: Vec<&str> = payload.iter().map(String::as_str).collect();
        let tx = self.conn.unchecked_transaction()?;
        let queue = || {
            let id = self.enqueue(&tx, by, request, proof)?;
            let details = json!({ "task_id": request.task_id, "sources": request.sources.len() });
            self.allowed(&tx, by, "run.start", ("run", &id), details)?;
            Ok(id)
        };
        let id = self.once(&tx, by, "run.start", request.request_key, &payload, queue)?;
        tx.commit()?;
        Ok(id)
    }

    /// Tanpa `proof`, run cloud tidak punya persetujuan dan tidak bisa dikirim. Itu yang dipakai pratinjau. Auditnya
    /// ditulis pemanggil, karena hanya pemanggil yang tahu apakah orang yang memulainya.
    pub(crate) fn enqueue(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        request: &RunRequest<'_>,
        proof: Option<&NewProof<'_>>,
    ) -> Result<String, StoreError> {
        let id = if let How::Cloud { run_id, .. } = request.how { run_id.to_owned() } else { new_id() };
        self.enqueue_as(tx, by, request, proof, &id)
    }

    /// Seperti [`Self::enqueue`], dengan ID run yang sudah ditentukan.
    pub(crate) fn enqueue_as(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        request: &RunRequest<'_>,
        proof: Option<&NewProof<'_>>,
        id: &str,
    ) -> Result<String, StoreError> {
        let task = stored_task(tx, request.task_id, Some(request.expected_version))?;
        let stage = crew::stage(tx, request.task_id, task.status)?;
        let agent_id = match &stage {
            Some(Stage::Check { work }) => crew::checker_of(tx, work)?,
            _ => task.agent_id.clone(),
        };
        let Some(agent_id) = agent_id.as_deref() else { return Err(StoreError::InvalidState) };
        let kind = match request.how {
            How::Rules => ExecutionKind::Rules,
            How::Local { .. } | How::Cloud { .. } | How::Guest => ExecutionKind::Model,
        };
        if !task.status.can_become(TaskStatus::Queued) || task.template.kind() != kind {
            return Err(StoreError::InvalidState);
        }
        open_project(tx, &task.project_id)?;
        let mut inputs = approved_results(tx, request.task_id)?;
        if let Some(Stage::Check { work }) = &stage {
            inputs.push(json!({ "title": CHECKED_RESULT, "run_id": work }));
        }
        check_sources(tx, &task.project_id, request.sources)?;

        let model = match request.how {
            How::Rules | How::Guest => None,
            How::Local { profile_id, profile_version: version, limits } => {
                let (route, digest) = (Route::Gguf, None);
                let model_ref = usable_profile(tx, route, profile_id, version)?;
                Some(Choice { route, profile_id, version, model_ref, limits, digest })
            }
            How::Cloud { profile_id, profile_version: version, limits, digest, .. } => {
                let (route, digest) = (Route::Cloud, Some(digest));
                let model_ref = usable_profile(tx, route, profile_id, version)?;
                Some(Choice { route, profile_id, version, model_ref, limits, digest })
            }
        };
        check_agent(tx, Some(agent_id))?;
        // Nama, versi, dan instruksi perannya disalin, sehingga run ini tidak berubah bila agennya diubah.
        let agent = tx.query_row(
            "SELECT a.display_name, a.version, r.role_key, r.display_name, r.work_instructions, r.version \
             FROM agents a LEFT JOIN agent_roles r ON r.role_key = a.role_key WHERE a.id = ?1",
            [agent_id],
            |row| {
                let role = match row.get::<_, Option<String>>(2)? {
                    Some(key) => json!({
                        "key": key, "name": row.get::<_, String>(3)?, "instructions": row.get::<_, String>(4)?,
                        "version": row.get::<_, i64>(5)?,
                    }),
                    None => Value::Null,
                };
                Ok(json!({ "name": row.get::<_, String>(0)?, "version": row.get::<_, i64>(1)?, "role": role }))
            },
        )?;
        // Tugas yang disetujui tidak bisa dijalankan lagi, jadi tinjauan terakhirnya selalu permintaan revisi. Checklist
        // tidak menerimanya, karena ia akan menemukan teks yang dicari di hasil lamanya sendiri.
        let revises: Option<String> = if let Some(stage) = &stage {
            match stage {
                Stage::Check { .. } => None,
                Stage::Fix { work, .. } => Some(work.clone()),
            }
        } else if kind == ExecutionKind::Model {
            tx.query_row(
                "SELECT run_id FROM task_reviews WHERE task_id = ?1 ORDER BY decided_at_ms DESC, rowid DESC LIMIT 1",
                [request.task_id],
                |row| row.get(0),
            )
            .optional()?
        } else {
            None
        };
        let (checks, fixes) = match &stage {
            Some(Stage::Check { work }) => (Some(work), None),
            Some(Stage::Fix { check, .. }) => (None, Some(check)),
            None => (None, None),
        };
        let colleagues = if task.template == Template::General && checks.is_none() {
            colleagues_of(tx, agent_id)?
        } else {
            Vec::new()
        };
        let snapshot = json!({
            "template": task.template.as_str(), "title": task.title, "instructions": task.instructions,
            "agent_name": agent["name"], "agent_version": agent["version"], "role": agent["role"],
            "colleagues": colleagues, "inputs": inputs, "revises": revises, "checks": checks, "fixes": fixes,
        });
        let model = model.as_ref();
        let recalled = match model {
            Some(model) if request.sources.is_empty() && checks.is_none() => {
                let results = inputs.iter().filter_map(|input| input["run_id"].as_str());
                let room = learned::room(tx, model.limits, &snapshot, results.chain(revises.as_deref()))?;
                learned::recalled(tx, (request.task_id, &task), id, room)?
            }
            _ => Vec::new(),
        };
        let sources = if request.sources.is_empty() { &recalled } else { request.sources };
        tx.execute(
            "INSERT INTO task_runs (id, task_id, project_id, agent_id, requested_by, requested_from, status, route, \
             model_profile_id, profile_version, model_ref, input_token_limit, output_token_limit, max_model_calls, \
             snapshot_json, request_key, queued_at_ms, egress_digest) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'queued', ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                id,
                request.task_id,
                task.project_id,
                agent_id,
                by.principal_id,
                task.status.as_str(),
                model.map_or(Route::Rules, |model| model.route).as_str(),
                model.map(|model| model.profile_id),
                model.map(|model| model.version),
                model.map(|model| &model.model_ref),
                model.map(|model| model.limits.input_tokens),
                model.map(|model| model.limits.output_tokens),
                model.map_or(0, |model| model.limits.model_calls),
                snapshot.to_string(),
                request.request_key,
                by.now_ms,
                model.and_then(|model| model.digest)
            ],
        )?;
        if let Some(work) = checks {
            tx.execute("INSERT INTO check_runs (run_id, work_run_id) VALUES (?1, ?2)", [id, work])?;
        }
        if let (Some(digest), Some(proof)) = (model.and_then(|model| model.digest), proof) {
            let proof_id = write_proof(tx, by, proof, Purpose::ExternalSend, id)?;
            approve_egress(tx, by, id, digest, Some(&proof_id))?;
        }
        for (ordinal, source) in (1..).zip(sources) {
            tx.execute(
                "INSERT INTO run_context (run_id, project_id, version_id, ordinal, start_scalar, end_scalar) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![id, task.project_id, source.version_id, ordinal, source.start, source.end],
            )?;
        }
        move_task(tx, request.task_id, task.status, TaskStatus::Queued, "run.queued", by.now_ms)?;
        Ok(id.to_owned())
    }

    /// Mengambil run lokal terlama yang antre.
    pub fn claim_run(&self, now_ms: i64) -> Result<Option<Job>, StoreError> {
        self.claim(&[Route::Rules, Route::Gguf], false, None, false, now_ms)
    }

    /// Mengambil sesi agen coding. Punya jalur sendiri, karena agen yang lama berpikir tidak boleh menahan yang lain.
    pub fn claim_guest_run(&self, now_ms: i64) -> Result<Option<Job>, StoreError> {
        self.claim(&[Route::Rules], true, None, false, now_ms)
    }

    /// Hak peminta dan profil modelnya diperiksa lagi di sini, dan run yang tidak lolos ditutup tanpa dikerjakan. Sesi
    /// kendali didahulukan, karena orangnya sedang menunggu di depan aplikasinya.
    pub(crate) fn claim(
        &self,
        routes: &[Route],
        is_guest: bool,
        requested_by: Option<&str>,
        only_from_chat: bool,
        now_ms: i64,
    ) -> Result<Option<Job>, StoreError> {
        let routes: Vec<&str> = routes.iter().map(|route| route.as_str()).collect();
        let routes = json!(routes).to_string();
        loop {
            let tx = self.conn.unchecked_transaction()?;
            let next: Option<(String, Route, Option<String>, Option<i64>)> = tx
                .query_row(
                    "SELECT id, route, model_profile_id, profile_version FROM task_runs WHERE status = 'queued' \
                     AND route IN (SELECT value FROM json_each(?1)) AND (?2 IS NULL OR requested_by = ?2) \
                     AND (NOT ?3 OR EXISTS (SELECT 1 FROM egress_approvals e WHERE e.run_id = task_runs.id \
                       AND e.proof_id IS NULL AND e.revoked_at_ms IS NULL)) \
                     AND ?4 = EXISTS (SELECT 1 FROM control_sessions c WHERE c.run_id = task_runs.id \
                       AND c.guest_id IS NOT NULL) \
                     ORDER BY EXISTS (SELECT 1 FROM control_sessions c WHERE c.run_id = task_runs.id) DESC, \
                     queued_at_ms, id LIMIT 1",
                    params![routes, requested_by, only_from_chat, is_guest],
                    |row| Ok((row.get(0)?, word(row, 1, Route::parse)?, row.get(2)?, row.get(3)?)),
                )
                .optional()?;
            let Some((id, route, profile, version)) = next else { return Ok(None) };
            let role = tx
                .query_row(
                    "SELECT m.role FROM task_runs r JOIN workspace_members m ON m.principal_id = r.requested_by \
                     WHERE r.id = ?1 AND m.active = 1",
                    [&id],
                    |row| word(row, 0, Role::parse),
                )
                .optional()?;
            let refused = if !role.is_some_and(|role| role.can(Ability::ChangeWork)) {
                Some("FORBIDDEN")
            } else if let (Some(profile), Some(version)) = (&profile, version) {
                usable_profile(&tx, route, profile, version).err().map(|_| "VERSION_CONFLICT")
            } else {
                None
            };
            if let Some(code) = refused {
                self.close_queued(&tx, &id, &Finish::Failed { code, partial: None }, now_ms)?;
                tx.commit()?;
                continue;
            }
            tx.execute(
                "UPDATE task_runs SET status = 'running', started_at_ms = ?2 WHERE id = ?1 AND status = 'queued'",
                params![id, now_ms],
            )?;
            let job = read_job(&tx, &id)?;
            let reason = if job.is_check { "check.started" } else { "run.started" };
            move_task(&tx, &job.task_id, TaskStatus::Queued, TaskStatus::Running, reason, now_ms)?;
            tx.commit()?;
            return Ok(Some(job));
        }
    }

    /// Menutup run yang sedang berjalan, tepat satu kali.
    pub fn finish_run(&self, run_id: &str, finish: Finish<'_>, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        self.close_run(&tx, run_id, RunStatus::Running, &finish, now_ms)?;
        tx.commit()?;
        Ok(())
    }

    pub(crate) fn close_queued(
        &self,
        tx: &Connection,
        run_id: &str,
        finish: &Finish<'_>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        self.close_run(tx, run_id, RunStatus::Queued, finish, now_ms)
    }

    fn close_run(
        &self,
        tx: &Connection,
        run_id: &str,
        from: RunStatus,
        finish: &Finish<'_>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let (status, reason, code) = match finish {
            Finish::Succeeded { .. } => (RunStatus::Succeeded, "run.succeeded", None),
            Finish::Failed { code, .. } => (RunStatus::Failed, "run.failed", Some(*code)),
            Finish::Limited { .. } => (RunStatus::Failed, "run.failed", Some("RATE_LIMITED")),
            Finish::Cancelled => (RunStatus::Cancelled, "run.cancelled", None),
        };
        let result = if let Finish::Succeeded { text } = finish { Some(*text) } else { None };
        self.end_run(tx, run_id, (from, status), (reason, code, result), now_ms)?;
        if let Finish::Succeeded { text } = finish {
            tx.execute(
                "INSERT INTO task_results (run_id, media_type, result_text, checksum_sha256, created_at_ms) \
                 VALUES (?1, 'text/markdown', ?2, ?3, ?4)",
                params![run_id, text, hex_digest(text), now_ms],
            )?;
        }
        if let Finish::Failed { partial: Some(text), .. } = finish {
            tx.execute(
                "INSERT INTO task_partials (run_id, partial_text, created_at_ms) VALUES (?1, ?2, ?3)",
                params![run_id, text, now_ms],
            )?;
        }
        if let Finish::Limited { retry_at_ms: Some(at_ms) } = finish {
            tx.execute("UPDATE task_runs SET retry_at_ms = ?2 WHERE id = ?1", params![run_id, at_ms])?;
        }
        Ok(())
    }

    fn end_run(
        &self,
        tx: &Connection,
        run_id: &str,
        (from, to): (RunStatus, RunStatus),
        (reason, code, text): (&str, Option<&str>, Option<&str>),
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let (task_id, came_from) = tx
            .query_row(
                "UPDATE task_runs SET status = ?3, finished_at_ms = ?4, error_code = ?5 WHERE id = ?1 AND status = ?2 \
                 RETURNING task_id, requested_from",
                params![run_id, from.as_str(), to.as_str(), now_ms, code],
                |row| Ok((row.get::<_, String>(0)?, word(row, 1, TaskStatus::parse)?)),
            )
            .optional()?
            .ok_or(StoreError::InvalidState)?;
        control::close_steps(tx, run_id, now_ms)?;
        connectors::close_calls(tx, run_id, now_ms)?;
        let was = if from == RunStatus::Queued { TaskStatus::Queued } else { TaskStatus::Running };
        let usual = if to == RunStatus::Succeeded { TaskStatus::Review } else { came_from };
        let (next, moved) = crew::next_after(tx, (&task_id, run_id), to, text)?.unwrap_or((usual, reason));
        move_task(tx, &task_id, was, next, moved, now_ms)?;
        let outcome = if to == RunStatus::Succeeded { Outcome::Allowed } else { Outcome::Failed };
        let entry = Entry {
            action: reason,
            subject: ("run", Some(run_id)),
            outcome,
            details: json!({ "code": code }),
        };
        self.audit(tx, None, now_ms, entry)
    }

    pub fn cancel_run(&self, by: &Actor<'_>, run_id: &str) -> Result<Cancel, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let status = tx
            .query_row("SELECT status FROM task_runs WHERE id = ?1", [run_id], |row| {
                word(row, 0, RunStatus::parse)
            })
            .optional()?
            .ok_or(StoreError::Missing)?;
        let cancel = match status {
            RunStatus::Queued => {
                self.close_queued(&tx, run_id, &Finish::Cancelled, by.now_ms)?;
                Cancel::Done
            }
            RunStatus::Running => Cancel::Asked,
            _ => return Err(StoreError::InvalidState),
        };
        self.allowed(&tx, by, "run.cancel", ("run", run_id), json!({}))?;
        tx.commit()?;
        Ok(cancel)
    }

    /// Menutup run yang ditinggal mati proses sebelumnya. Panggilan yang sudah terkirim menjadi `unknown`, dan tidak
    /// ada yang dikirim ulang.
    pub fn recover_runs(&self, now_ms: i64) -> Result<usize, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let ids: Vec<String> = tx
            .prepare("SELECT id FROM task_runs WHERE status = 'running'")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for id in &ids {
            tx.execute(
                "UPDATE model_calls SET status = 'cancelled', settled_at_ms = ?2 WHERE run_id = ?1 AND status = 'prepared'",
                params![id, now_ms],
            )?;
            tx.execute(
                "UPDATE model_calls SET usage_state = 'unknown' WHERE run_id = ?1 AND status = 'dispatched' \
                 AND usage_state = 'pending'",
                [id],
            )?;
            let ends = (RunStatus::Running, RunStatus::Interrupted);
            self.end_run(&tx, id, ends, ("run.interrupted", Some("INTERRUPTED"), None), now_ms)?;
        }
        tx.commit()?;
        Ok(ids.len())
    }

    /// Keputusan, status tugas, dan XP dalam satu transaksi. Mengembalikan XP yang diberikan.
    pub fn review(&self, by: &Actor<'_>, new: &NewReview<'_>) -> Result<i64, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let xp = self.review_in(&tx, by, new)?;
        tx.commit()?;
        Ok(xp)
    }

    pub(crate) fn review_in(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        new: &NewReview<'_>,
    ) -> Result<i64, StoreError> {
        let is_revision = new.decision == Decision::RevisionRequested;
        if !is_note(new.note, NOTE_CHARS) || (is_revision && new.note.trim().is_empty()) {
            return Err(StoreError::InvalidText);
        }
        let (task_id, agent_id, status): (String, String, RunStatus) = tx
            .query_row("SELECT task_id, agent_id, status FROM task_runs WHERE id = ?1", [new.run_id], |row| {
                Ok((row.get(0)?, row.get(1)?, word(row, 2, RunStatus::parse)?))
            })
            .optional()?
            .ok_or(StoreError::Missing)?;
        let task = stored_task(tx, &task_id, Some(new.expected_version))?;
        let latest: String = tx.query_row(
            "SELECT id FROM work_results WHERE task_id = ?1 ORDER BY queued_at_ms DESC, id DESC LIMIT 1",
            [&task_id],
            |row| row.get(0),
        )?;
        if task.status != TaskStatus::Review || status != RunStatus::Succeeded || latest != new.run_id {
            return Err(StoreError::InvalidState);
        }
        if is_going_out(tx, new.run_id)? {
            return Err(Denied::RunActive.into());
        }
        let review_id = new_id();
        tx.execute(
            "INSERT INTO task_reviews (id, run_id, task_id, reviewer_id, decision, note, decided_at_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                review_id,
                new.run_id,
                task_id,
                by.principal_id,
                new.decision.as_str(),
                new.note.trim(),
                by.now_ms
            ],
        )?;
        let xp = if is_revision { 0 } else { task.reward_xp };
        if xp > 0 {
            tx.execute(
                "INSERT INTO xp_events (id, task_id, review_id, agent_id, rule_key, points, awarded_at_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![new_id(), task_id, review_id, agent_id, APPROVAL_RULE, xp, by.now_ms],
            )?;
        }
        let (next, reason) = if is_revision {
            (TaskStatus::RevisionRequested, "review.revision_requested")
        } else {
            (TaskStatus::Approved, "review.approved")
        };
        move_task(tx, &task_id, TaskStatus::Review, next, reason, by.now_ms)?;
        let details = json!({ "run_id": new.run_id, "decision": new.decision.as_str(), "xp": xp });
        self.allowed(tx, by, "task.review", ("task", &task_id), details)?;
        if !is_revision {
            self.learn(tx, by, &task_id, new.run_id)?;
        }
        Ok(xp)
    }

    pub fn task_detail(&self, task_id: &str) -> Result<TaskDetail, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT r.id, r.status, r.route, r.queued_at_ms, r.finished_at_ms, r.error_code, s.result_text, \
             rv.decision, rv.note, m.display_name, rv.decided_at_ms, r.project_id, r.retry_at_ms, \
             (SELECT v.workflow_id FROM plan_suggestions p JOIN workflow_versions v ON v.id = p.version_id \
              WHERE p.run_id = r.id), h.partial_text, \
             EXISTS (SELECT 1 FROM check_runs c WHERE c.run_id = r.id) FROM task_runs r LEFT JOIN task_partials h ON h.run_id = r.id \
             LEFT JOIN task_results s ON s.run_id = r.id LEFT JOIN task_reviews rv ON rv.run_id = r.id \
             LEFT JOIN workspace_members m ON m.principal_id = rv.reviewer_id \
             WHERE r.task_id = ?1 ORDER BY r.queued_at_ms DESC, r.id DESC LIMIT ?2",
        )?;
        let rows = statement.query_map(params![task_id, RUNS_SHOWN], |row| {
            let review = match row.get::<_, Option<String>>(7)? {
                Some(_) => Some(Review {
                    decision: word(row, 7, Decision::parse)?,
                    note: row.get(8)?,
                    reviewer: row.get(9)?,
                    at_ms: row.get(10)?,
                }),
                None => None,
            };
            let run = Run {
                id: row.get(0)?,
                status: word(row, 1, RunStatus::parse)?,
                route: word(row, 2, Route::parse)?,
                queued_at_ms: row.get(3)?,
                finished_at_ms: row.get(4)?,
                error_code: row.get(5)?,
                retry_at_ms: row.get(12)?,
                result: row.get(6)?,
                partial: row.get(14)?,
                sources: Vec::new(),
                calls: Vec::new(),
                review,
                workflow_id: row.get(13)?,
                is_check: row.get(15)?,
            };
            Ok((run, row.get::<_, String>(11)?))
        })?;
        let mut runs = Vec::new();
        for row in rows {
            let (mut run, project_id) = row?;
            run.sources = used_sources(&self.conn, &project_id, &run.id)?;
            run.calls = self.calls_of(&run.id)?;
            runs.push(run);
        }
        let mut statement = self.conn.prepare(
            "SELECT json_extract(payload_json, '$.status'), json_extract(payload_json, '$.reason'), created_at_ms \
             FROM event_journal WHERE subject_type = 'task' AND subject_id = ?1 AND event_type = 'task.status_changed' \
             ORDER BY sequence DESC",
        )?;
        let history = statement.query_map([task_id], |row| {
            Ok(Change { to: word(row, 0, TaskStatus::parse)?, reason: row.get(1)?, at_ms: row.get(2)? })
        })?;
        let sight = plans::seen_by_model(&self.conn, task_id)?;
        let report = report_of(&self.conn, task_id)?;
        let lack = lack_of(&self.conn, task_id)?;
        let can_go_on = can_go_on(&self.conn, task_id)?;
        Ok(TaskDetail { runs, sight, report, lack, can_go_on, history: history.collect::<Result<_, _>>()? })
    }

    /// Menghapus catatan pemakaian ulang permintaan dan jurnal perubahan yang sudah lama. Isinya hanya ID, digest, dan
    /// status. Riwayat tugas tetap ada selama tugasnya ada.
    pub fn purge_records(&self, now_ms: i64) -> Result<usize, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let requests =
            tx.execute("DELETE FROM command_dedup WHERE created_at_ms < ?1", [now_ms - REQUESTS_MS])?;
        let changes = tx.execute(
            "DELETE FROM event_journal WHERE created_at_ms < ?1 AND subject_type <> 'task'",
            [now_ms - CHANGES_MS],
        )?;
        // Saat terakhir tiap jadwal tetap ada, karena itu yang menahan pengulangannya.
        let fires = tx.execute(
            "DELETE FROM schedule_fires WHERE decided_at_ms < ?1 AND due_at_ms < ( \
             SELECT max(due_at_ms) FROM schedule_fires f WHERE f.schedule_id = schedule_fires.schedule_id)",
            [now_ms - CHANGES_MS],
        )?;
        tx.commit()?;
        Ok(requests + changes + fires)
    }

    fn calls_of(&self, run_id: &str) -> Result<Vec<Call>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT {CALL_COLUMNS} FROM model_calls c LEFT JOIN usage_receipts u ON u.call_id = c.id \
             WHERE c.run_id = ?1 AND c.dispatched_at_ms IS NOT NULL ORDER BY c.ordinal"
        ))?;
        let rows = statement.query_map([run_id], |row| call_at(row, 0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub(crate) fn allowed(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        action: &str,
        (kind, id): (&str, &str),
        details: Value,
    ) -> Result<(), StoreError> {
        let entry = Entry { action, subject: (kind, Some(id)), outcome: Outcome::Allowed, details };
        self.audit(tx, Some(by), by.now_ms, entry)
    }

    /// Menjalankan `make` satu kali untuk tiap kunci. Pengulangan dengan isi yang sama mengembalikan ID yang sama.
    pub(crate) fn once(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        scope: &str,
        request_key: &str,
        payload: &[&str],
        make: impl FnOnce() -> Result<String, StoreError>,
    ) -> Result<String, StoreError> {
        let mut digest = Sha256::new();
        for part in payload {
            digest.update((part.len() as u64).to_be_bytes());
            digest.update(part.as_bytes());
        }
        let digest = hex(&digest.finalize());
        let known: Option<(String, String)> = tx
            .query_row(
                "SELECT payload_digest, json_extract(result_json, '$.id') FROM command_dedup \
                 WHERE principal_id = ?1 AND operation_scope = ?2 AND request_key = ?3",
                [by.principal_id, scope, request_key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((known, id)) = known {
            return if known == digest { Ok(id) } else { Err(StoreError::RequestConflict) };
        }
        let id = make()?;
        tx.execute(
            "INSERT INTO command_dedup (principal_id, operation_scope, request_key, payload_digest, result_json, \
             created_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                by.principal_id,
                scope,
                request_key,
                digest,
                json!({ "id": id }).to_string(),
                by.now_ms
            ],
        )?;
        Ok(id)
    }
}

/// Persetujuan untuk mengirim isi sebuah run. Tanpa `proof_id`, database hanya menerimanya dari tombol di chat yang
/// mengelola tim.
pub(crate) fn approve_egress(
    tx: &Connection,
    by: &Actor<'_>,
    run_id: &str,
    digest: &str,
    proof_id: Option<&str>,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO egress_approvals (id, run_id, principal_id, session_id, egress_digest, approved_at_ms, \
         expires_at_ms, proof_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            new_id(),
            run_id,
            by.principal_id,
            by.session_id,
            digest,
            by.now_ms,
            by.now_ms + APPROVED_FOR_MS,
            proof_id
        ],
    )?;
    Ok(())
}

pub(crate) struct StoredTask {
    pub(crate) project_id: String,
    pub(crate) agent_id: Option<String>,
    pub(crate) title: String,
    pub(crate) instructions: String,
    pub(crate) template: Template,
    pub(crate) status: TaskStatus,
    pub(crate) version: i64,
    reward_xp: i64,
}

/// Tugas menurut isinya sekarang. `expected` menolak permintaan yang dibuat dari isi lama.
pub(crate) fn stored_task(
    tx: &Connection,
    id: &str,
    expected: Option<i64>,
) -> Result<StoredTask, StoreError> {
    let read = |row: &Row<'_>| {
        let task = StoredTask {
            project_id: row.get(0)?,
            agent_id: row.get(1)?,
            title: row.get(2)?,
            instructions: row.get(3)?,
            template: word(row, 4, Template::parse)?,
            status: word(row, 5, TaskStatus::parse)?,
            reward_xp: row.get(6)?,
            version: row.get(7)?,
        };
        Ok(task)
    };
    let task = tx
        .query_row(
            "SELECT project_id, agent_id, title, instructions, template_key, status, reward_xp, version \
             FROM tasks WHERE id = ?1 AND deleted_at_ms IS NULL",
            [id],
            read,
        )
        .optional()?
        .ok_or(StoreError::Missing)?;
    if expected.is_some_and(|expected| expected != task.version) {
        return Err(StoreError::VersionConflict);
    }
    Ok(task)
}

/// Satu perpindahan status bersama alasannya.
pub(crate) fn move_task(
    tx: &Connection,
    id: &str,
    from: TaskStatus,
    to: TaskStatus,
    reason: &str,
    now_ms: i64,
) -> Result<(), StoreError> {
    if !from.can_become(to) {
        return Err(StoreError::InvalidState);
    }
    let changed = tx.execute(
        "UPDATE tasks SET status = ?3, version = version + 1, updated_at_ms = ?4 WHERE id = ?1 AND status = ?2",
        params![id, from.as_str(), to.as_str(), now_ms],
    )?;
    if changed == 0 {
        return Err(StoreError::InvalidState);
    }
    note_status(tx, id, to, reason, now_ms)
}

pub(crate) fn note_status(
    tx: &Connection,
    id: &str,
    status: TaskStatus,
    reason: &str,
    now_ms: i64,
) -> Result<(), StoreError> {
    let payload = json!({ "status": status.as_str(), "reason": reason });
    journal(tx, ("task", id), "task.status_changed", &payload, now_ms)
}

/// Peristiwa untuk antarmuka. Ditulis bersama perubahannya.
pub(crate) fn journal(
    tx: &Connection,
    (kind, id): (&str, &str),
    event: &str,
    payload: &Value,
    now_ms: i64,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO event_journal (subject_type, subject_id, event_type, payload_json, created_at_ms) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![kind, id, event, payload.to_string(), now_ms],
    )?;
    Ok(())
}

/// Proyek yang masih menerima pekerjaan.
pub(crate) fn open_project(tx: &Connection, id: &str) -> Result<(), StoreError> {
    let status: Option<String> = tx
        .query_row("SELECT status FROM projects WHERE id = ?1 AND deleted_at_ms IS NULL", [id], |row| {
            row.get(0)
        })
        .optional()?;
    match status.as_deref() {
        None => Err(StoreError::Missing),
        Some("active") => Ok(()),
        Some(_) => Err(StoreError::InvalidState),
    }
}

pub(crate) fn title(text: &str) -> Result<&str, StoreError> {
    let text = text.trim();
    if is_readable(text, TITLE_CHARS) { Ok(text) } else { Err(StoreError::InvalidTitle) }
}

/// Menulis satu tugas baru. Auditnya ditulis pemanggil, karena hanya pemanggil yang tahu siapa pembuatnya.
fn colleagues_of(tx: &Connection, agent_id: &str) -> Result<Vec<Colleague>, StoreError> {
    let mut statement = tx.prepare_cached(
        "SELECT a.display_name, coalesce(r.display_name, a.role_key) FROM agents a \
         LEFT JOIN agent_roles r ON r.role_key = a.role_key \
         WHERE a.active = 1 AND a.archived_at_ms IS NULL AND a.id <> ?1 ORDER BY a.rowid LIMIT ?2",
    )?;
    let rows = statement.query_map(params![agent_id, COLLEAGUES], |row| {
        Ok(Colleague { name: row.get(0)?, role: row.get(1)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(crate) fn insert_task(
    tx: &Connection,
    project_id: &str,
    draft: &TaskDraft<'_>,
    reason: &str,
    by: &Actor<'_>,
) -> Result<String, StoreError> {
    let name = check_draft(draft)?;
    open_project(tx, project_id)?;
    check_agent(tx, draft.agent_id)?;
    let (id, status) = (new_id(), status_of(draft));
    tx.execute(
        "INSERT INTO tasks (id, project_id, agent_id, title, instructions, execution_kind, status, reward_xp, \
         created_at_ms, updated_at_ms, template_key, starts_for, due_on, priority) \
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9, ?10, ?11, ?12, ?13)",
        params![
            id,
            project_id,
            draft.agent_id,
            name,
            draft.instructions,
            draft.template.kind().as_str(),
            status.as_str(),
            draft.template.reward_xp(),
            by.now_ms,
            draft.template.as_str(),
            draft.terms.starts_itself.then_some(by.principal_id),
            draft.terms.due_on,
            draft.terms.priority.as_str()
        ],
    )?;
    write_dependencies(tx, project_id, &id, draft.waits_for)?;
    note_status(tx, &id, status, reason, by.now_ms)?;
    Ok(id)
}

pub(crate) fn check_sources(tx: &Connection, project_id: &str, sources: &[Source]) -> Result<(), StoreError> {
    if sources.len() > EXCERPTS_PER_RUN {
        return Err(StoreError::InvalidExcerpt);
    }
    for source in sources {
        let text = version_text(tx, project_id, &source.version_id)?;
        excerpt(&text, source.start, source.end).ok_or(StoreError::InvalidExcerpt)?;
    }
    Ok(())
}

pub(crate) fn check_draft<'a>(draft: &TaskDraft<'a>) -> Result<&'a str, StoreError> {
    if !is_note(draft.instructions, INSTRUCTION_CHARS) || !draft.terms.due_on.is_none_or(is_date) {
        return Err(StoreError::InvalidText);
    }
    title(draft.title)
}

/// Tugas siap bila sudah jelas siapa yang mengerjakan dan apa yang dikerjakan.
fn status_of(draft: &TaskDraft<'_>) -> TaskStatus {
    let is_clear = !draft.instructions.trim().is_empty() || draft.template.kind() == ExecutionKind::Rules;
    if draft.agent_id.is_some() && is_clear { TaskStatus::Ready } else { TaskStatus::Draft }
}

pub(crate) fn check_agent(tx: &Connection, id: Option<&str>) -> Result<(), StoreError> {
    let Some(id) = id else { return Ok(()) };
    let is_active = tx
        .query_row("SELECT active FROM agents WHERE id = ?1 AND archived_at_ms IS NULL", [id], |row| {
            row.get(0)
        })
        .optional()?
        .ok_or(StoreError::Missing)?;
    if is_active { Ok(()) } else { Err(CrewError::Inactive.into()) }
}

/// Mengganti daftar prasyarat. Lingkaran diperiksa di transaksi yang sama dengan penulisannya.
fn write_dependencies(
    tx: &Connection,
    project_id: &str,
    task_id: &str,
    waits_for: &[String],
) -> Result<(), StoreError> {
    let mut exists =
        tx.prepare("SELECT 1 FROM tasks WHERE id = ?1 AND project_id = ?2 AND deleted_at_ms IS NULL")?;
    for needed in waits_for {
        if !exists.exists([needed.as_str(), project_id])? {
            return Err(StoreError::Missing);
        }
    }
    tx.execute("DELETE FROM task_dependencies WHERE task_id = ?1", [task_id])?;
    let edges: Vec<(String, String)> = tx
        .prepare(
            "SELECT d.task_id, d.prerequisite_task_id FROM tasks t JOIN task_dependencies d ON d.task_id = t.id \
             WHERE t.project_id = ?1",
        )?
        .query_map([project_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let edges: Vec<(&str, &str)> =
        edges.iter().map(|(task, needed)| (task.as_str(), needed.as_str())).collect();
    let wanted: Vec<&str> = waits_for.iter().map(String::as_str).collect();
    if closes_a_loop(&edges, task_id, &wanted) {
        return Err(StoreError::DependencyLoop);
    }
    for needed in waits_for {
        tx.execute(
            "INSERT INTO task_dependencies (task_id, prerequisite_task_id, project_id) VALUES (?1, ?2, ?3) \
             ON CONFLICT DO NOTHING",
            [task_id, needed, project_id],
        )?;
    }
    Ok(())
}

/// Hasil prasyarat yang disetujui, disebut dengan run-nya supaya tidak berubah lagi.
fn approved_results(tx: &Connection, task_id: &str) -> Result<Vec<Value>, StoreError> {
    let rows: Vec<(String, Option<String>)> = tx
        .prepare(
            "SELECT p.title, (SELECT rv.run_id FROM task_reviews rv WHERE rv.task_id = p.id AND rv.decision = 'approved') \
             FROM task_dependencies d JOIN tasks p ON p.id = d.prerequisite_task_id \
             WHERE d.task_id = ?1 ORDER BY p.created_at_ms, p.id",
        )?
        .query_map([task_id], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    rows.into_iter()
        .map(|(title, run)| {
            let run = run.ok_or(StoreError::PrerequisitesOpen)?;
            Ok(json!({ "title": title, "run_id": run }))
        })
        .collect()
}

/// Referensi model dari profil yang masih aktif dan belum berubah sejak dipilih.
fn usable_profile(tx: &Connection, route: Route, id: &str, version: i64) -> Result<String, StoreError> {
    let (model_ref, current): (String, i64) = tx
        .query_row(
            "SELECT model_ref, version FROM model_profiles WHERE id = ?1 AND active = 1 AND route = ?2",
            [id, route.as_str()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or(StoreError::Missing)?;
    if current == version { Ok(model_ref) } else { Err(StoreError::VersionConflict) }
}

/// Dari kolom rute, provider, region, dan alamat dasar yang berurutan. `None` untuk model lokal.
fn cloud_at(row: &Row<'_>, first: usize) -> rusqlite::Result<Option<CloudModel>> {
    if row.get::<_, Option<String>>(first)?.as_deref() != Some(Route::Cloud.as_str()) {
        return Ok(None);
    }
    let has_region = row.get::<_, Option<String>>(first + 2)?.is_some();
    let region = if has_region { Some(word(row, first + 2, Region::parse)?) } else { None };
    let has_base = row.get::<_, Option<String>>(first + 3)?.is_some();
    let base = if has_base { Some(word(row, first + 3, |base| BaseUrl::parse(base).ok())?) } else { None };
    let provider = if has_base { Provider::Compatible } else { word(row, first + 1, Provider::parse)? };
    Ok(Some(CloudModel { provider, region, base }))
}

fn used_sources(conn: &Connection, project_id: &str, run_id: &str) -> Result<Vec<UsedSource>, StoreError> {
    let mut statement = conn.prepare(
        "SELECT x.version_id, x.start_scalar, x.end_scalar, d.title, v.version_number, \
         substr(v.content_text, x.start_scalar + 1, x.end_scalar - x.start_scalar), d.deleted_at_ms IS NOT NULL \
         FROM run_context x JOIN document_versions v ON v.id = x.version_id JOIN documents d ON d.id = v.document_id \
         WHERE x.run_id = ?1 AND x.project_id = ?2 ORDER BY x.ordinal",
    )?;
    let rows = statement.query_map([run_id, project_id], |row| {
        let source = Source { version_id: row.get(0)?, start: row.get(1)?, end: row.get(2)? };
        Ok(UsedSource {
            source,
            title: row.get(3)?,
            number: row.get(4)?,
            text: row.get(5)?,
            is_gone: row.get(6)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Isi pekerjaan dari salinan yang dibuat saat run diminta.
pub(crate) fn read_job(tx: &Connection, run_id: &str) -> Result<Job, StoreError> {
    let (task_id, project_id, route, model_ref, limits, snapshot, cloud, secret_ref) = tx.query_row(
        "SELECT r.task_id, r.project_id, r.route, r.model_ref, r.input_token_limit, r.output_token_limit, \
         r.max_model_calls, r.snapshot_json, p.route, p.provider_key, p.region_key, p.base_url, p.secret_ref \
         FROM task_runs r LEFT JOIN model_profiles p ON p.id = r.model_profile_id WHERE r.id = ?1",
        [run_id],
        |row| {
            let limits = match (row.get(4)?, row.get(5)?) {
                (Some(input_tokens), Some(output_tokens)) => {
                    Some(Limits { input_tokens, output_tokens, model_calls: row.get(6)? })
                }
                _ => None,
            };
            let route = word(row, 2, Route::parse)?;
            let (task, project): (String, String) = (row.get(0)?, row.get(1)?);
            let cloud = cloud_at(row, 8)?;
            Ok((task, project, route, row.get(3)?, limits, row.get::<_, String>(7)?, cloud, row.get(12)?))
        },
    )?;
    let snapshot: Value = serde_json::from_str(&snapshot).map_err(|_| StoreError::DamagedRow)?;
    let field = |name: &str| snapshot[name].as_str().map(str::to_owned).ok_or(StoreError::DamagedRow);
    let mut inputs = Vec::new();
    for input in snapshot["inputs"].as_array().ok_or(StoreError::DamagedRow)? {
        let (Some(label), Some(run)) = (input["title"].as_str(), input["run_id"].as_str()) else {
            return Err(StoreError::DamagedRow);
        };
        let text =
            tx.query_row("SELECT result_text FROM task_results WHERE run_id = ?1", [run], |row| row.get(0))?;
        inputs.push(Input { label: label.to_owned(), text, kind: InputKind::Result });
    }
    for used in used_sources(tx, &project_id, run_id)? {
        inputs.push(Input { label: used.title, text: used.text, kind: InputKind::Excerpt });
    }
    if let Some(AppSight { app: label, material: text }) = plans::seen_by_model(tx, &task_id)? {
        inputs.push(Input { label, text: text.ok_or(StoreError::TextGone)?, kind: InputKind::Sight });
    }
    for Reading { label, text, is_cut, ends_newest } in
        report_of(tx, &task_id)?.into_iter().flat_map(|report| report.readings)
    {
        let kind = InputKind::Reading { is_cut, ends_newest };
        inputs.push(Input { label, text: text.ok_or(StoreError::TextGone)?, kind });
    }
    let control = control::job_of(tx, run_id)?;
    // Pemeriksanya menerima yang dibaca sesi kendalinya, seperti pelaksananya.
    if control.is_none() {
        inputs.extend(control::readings(tx, &task_id)?);
    }
    let mission = connectors::job_of(tx, run_id)?;
    if mission.is_none() {
        inputs.extend(connectors::replies(tx, &task_id)?);
    }
    let revision = match (snapshot["revises"].as_str(), snapshot["fixes"].as_str()) {
        (Some(run), Some(check)) => {
            let text = |run: &str| -> Result<String, StoreError> {
                let text = "SELECT result_text FROM task_results WHERE run_id = ?1";
                Ok(tx.query_row(text, [run], |row| row.get(0))?)
            };
            let (result, note) = (text(run)?, text(check)?);
            let note = match verdict(&note) {
                Verdict::Fix(notes) | Verdict::Unclear(notes) => notes.to_owned(),
                Verdict::Good => return Err(StoreError::DamagedRow),
            };
            Some(Revision { note, result, earlier: Vec::new() })
        }
        (Some(run), None) => {
            let (note, result, at_ms): (String, String, i64) = tx.query_row(
                "SELECT v.note, t.result_text, v.decided_at_ms FROM task_reviews v \
                 JOIN task_results t ON t.run_id = v.run_id WHERE v.run_id = ?1",
                [run],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )?;
            let mut earlier: Vec<String> = tx
                .prepare_cached(
                    "SELECT note FROM task_reviews WHERE task_id = ?1 AND run_id <> ?2 AND decided_at_ms <= ?3 \
                     AND note <> '' AND decision = 'revision_requested' ORDER BY decided_at_ms DESC, rowid DESC LIMIT ?4",
                )?
                .query_map(params![task_id, run, at_ms, EARLIER_NOTES], |row| row.get(0))?
                .collect::<Result<_, _>>()?;
            earlier.reverse();
            Some(Revision { note, result, earlier })
        }
        (None, _) => None,
    };
    // Run yang diminta sebelum ada penugasan antaragen tidak menyimpannya.
    let colleagues = match &snapshot["colleagues"] {
        Value::Null => Vec::new(),
        stored => Vec::deserialize(stored).map_err(|_| StoreError::DamagedRow)?,
    };
    let replies_to = replies::reply_to(tx, &task_id)?.map(|talk| talk.name);
    Ok(Job {
        run_id: run_id.to_owned(),
        task_id,
        route,
        template: Template::parse(&field("template")?).ok_or(StoreError::DamagedRow)?,
        title: field("title")?,
        instructions: field("instructions")?,
        agent_name: field("agent_name")?,
        role: snapshot["role"]["name"].as_str().map(|name| JobRole {
            name: name.to_owned(),
            instructions: snapshot["role"]["instructions"].as_str().unwrap_or_default().to_owned(),
        }),
        colleagues,
        inputs,
        revision,
        is_check: snapshot["checks"].is_string(),
        replies_to,
        control,
        mission,
        model_ref,
        limits,
        cloud,
        secret_ref,
    })
}
