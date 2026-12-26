//! Usulan workflow dari model: daftar yang dilihat model, dan workflow yang dibuat dari jawabannya.

use cosmus_domain::{automation::Author, work::ExecutionKind};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::{
    Actor, StoreError, TaskDraft, Workspace,
    automation::targets,
    work::{insert_task, open_project, title},
};

/// Pengganti daftar yang sudah dihapus karena masa simpannya lewat.
const GONE_OFFER: &str = "{}";
const GONE_MATERIAL: &str = "-";

/// Yang terlihat di aplikasinya saat usulan diminta. Tidak pernah berisi gambar.
#[derive(Debug, Clone, Copy)]
pub struct Sight<'a> {
    pub target_id: &'a str,
    /// Bentuk terstruktur untuk membaca jawabannya nanti.
    pub offer: &'a str,
    /// Bentuk yang dibaca model.
    pub material: &'a str,
}

/// Aplikasi yang langkahnya disusun sebuah tugas, dan daftar yang diterima modelnya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppSight {
    pub app: String,
    /// Kosong bila sudah dihapus karena masa simpannya lewat.
    pub material: Option<String>,
}

/// Jawaban model yang belum menjadi workflow.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub offer: String,
    pub answer: String,
    pub title: String,
    pub project_id: String,
}

impl Workspace {
    /// Membuat tugas biasa yang bahannya daftar dari sebuah aplikasi. Belum ada model yang dipanggil.
    pub fn create_plan_task(
        &self,
        by: &Actor<'_>,
        project_id: &str,
        draft: &TaskDraft<'_>,
        sight: &Sight<'_>,
        request_key: &str,
    ) -> Result<String, StoreError> {
        let agent = draft.agent_id.unwrap_or_default();
        let payload =
            [project_id, title(draft.title)?, draft.instructions, agent, sight.target_id, sight.offer];
        let tx = self.conn.unchecked_transaction()?;
        let id = self.once(&tx, by, "task.plan", request_key, &payload, || {
            let target = targets(&tx)?.into_iter().find(|target| target.id == sight.target_id);
            // Bahannya hanya berguna bagi model.
            if !target.ok_or(StoreError::Missing)?.is_enabled || draft.template.kind() != ExecutionKind::Model
            {
                return Err(StoreError::InvalidState);
            }
            let id = insert_task(&tx, project_id, draft, "task.created", by)?;
            tx.execute(
                "INSERT INTO plan_offers (task_id, target_id, offer_json, material, created_at_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, sight.target_id, sight.offer, sight.material, by.now_ms],
            )?;
            let details = json!({ "project_id": project_id, "target_id": sight.target_id });
            self.note(&tx, Some(by), by.now_ms, "task.plan", ("task", &id), details)?;
            Ok(id)
        })?;
        tx.commit()?;
        Ok(id)
    }

    /// Jawaban sebuah run perencanaan yang sudah selesai.
    pub fn suggestion(&self, run_id: &str) -> Result<Suggestion, StoreError> {
        suggestion(&self.conn, run_id)
    }

    /// Menyimpan usulannya sebagai workflow baru yang belum aktif dan belum ditinjau. Run yang sama selalu menghasilkan
    /// workflow yang sama.
    pub fn accept_suggestion(
        &self,
        by: &Actor<'_>,
        run_id: &str,
        definition: &str,
    ) -> Result<String, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let known = tx
            .query_row(
                "SELECT v.workflow_id FROM plan_suggestions s JOIN workflow_versions v ON v.id = s.version_id \
                 WHERE s.run_id = ?1",
                [run_id],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(known) = known {
            return Ok(known);
        }
        let suggestion = suggestion(&tx, run_id)?;
        open_project(&tx, &suggestion.project_id)?;
        let id = self.insert_workflow(&tx, by, &suggestion.project_id, &suggestion.title)?;
        let version = self.add_version_by(&tx, by, &id, Author::ModelSuggestion, definition)?;
        tx.execute("INSERT INTO plan_suggestions (run_id, version_id) VALUES (?1, ?2)", [run_id, &version])?;
        tx.commit()?;
        Ok(id)
    }
}

fn suggestion(conn: &Connection, run_id: &str) -> Result<Suggestion, StoreError> {
    conn.query_row(
        "SELECT o.offer_json, s.result_text, t.title, t.project_id FROM task_runs r \
         JOIN plan_offers o ON o.task_id = r.task_id JOIN tasks t ON t.id = r.task_id \
         JOIN task_results s ON s.run_id = r.id WHERE r.id = ?1 AND r.status = 'succeeded'",
        [run_id],
        |row| {
            if row.get::<_, String>(0)? == GONE_OFFER {
                return Ok(None);
            }
            Ok(Some(Suggestion {
                offer: row.get(0)?,
                answer: row.get(1)?,
                title: row.get(2)?,
                project_id: row.get(3)?,
            }))
        },
    )
    .optional()?
    .ok_or(StoreError::Missing)?
    .ok_or(StoreError::TextGone)
}

/// Kosong bila tugas ini tidak menyusun langkah.
pub(crate) fn seen_by_model(conn: &Connection, task_id: &str) -> Result<Option<AppSight>, StoreError> {
    let found = conn.query_row(
        "SELECT t.display_name, o.material FROM plan_offers o JOIN automation_targets t ON t.id = o.target_id \
         WHERE o.task_id = ?1",
        [task_id],
        |row| {
            let material: String = row.get(1)?;
            Ok(AppSight { app: row.get(0)?, material: (material != GONE_MATERIAL).then_some(material) })
        },
    );
    Ok(found.optional()?)
}
