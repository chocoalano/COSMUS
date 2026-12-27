//! Mengarsipkan dan menghapus. Yang dihapus kehilangan isinya di sini, di indeks pencarian, dan paling lama tiga puluh
//! hari kemudian di cadangan otomatis. Aturannya di `docs/03-database.md` bagian "Penghapusan".

use std::{fs, io::ErrorKind, path::Path};

use cosmus_domain::{automation::FlowStatus, work::TaskStatus};
use cosmus_secure_store::{Vault, stored_key};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::{
    Actor, CopyKind, Outcome, Project, Registry, StoreError, Workspace,
    anchor::anchor_name,
    automation::unfinished,
    copies::{copies_folder, local_copies, replaced_folder},
    dek_name, word,
    work::{move_task, note_status, stored_task},
    workspace_path,
};

const TASKS_SHOWN: usize = 100;
/// Tugas yang masih mungkin membutuhkan prasyaratnya.
const UNFINISHED: &str = "status NOT IN ('approved','archived')";
/// Dokumen yang berasal dari hasil tugas itu.
const LEARNED: &str = "id = (SELECT document_id FROM learned_documents WHERE task_id = ?1)";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Item<'a> {
    Document(&'a str),
    Task(&'a str),
    Project(&'a str),
}

/// Tugas yang kehilangan prasyaratnya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Affected {
    pub task_id: String,
    pub title: String,
    pub status: TaskStatus,
}

/// Yang ikut terpengaruh bila sesuatu dihapus.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Impact {
    /// Tugas yang belum selesai dan menunggu tugas ini.
    pub waiting: Vec<Affected>,
    /// Masih dipakai pekerjaan yang antre atau berjalan, atau hasil langkahnya belum dipastikan.
    pub is_working: bool,
    pub documents: i64,
    pub tasks: i64,
    /// Bagian dari `tasks` yang belum disetujui.
    pub unfinished: i64,
    /// Hasil yang ikut hilang. Untuk dokumen, hasil yang pernah mengutipnya dan tetap ada.
    pub results: i64,
    pub workflows: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Archive {
    pub projects: Vec<Project>,
    /// Dari proyek yang masih aktif, yang terakhir diarsipkan lebih dulu.
    pub tasks: Vec<ArchivedTask>,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchivedTask {
    pub id: String,
    pub title: String,
    pub project: String,
    pub is_approved: bool,
    pub version: i64,
}

impl Workspace {
    pub fn impact(&self, item: Item<'_>) -> Result<Impact, StoreError> {
        impact(&self.conn, item)
    }

    /// Tugas yang belum selesai hanya diarsipkan bila semua tugas yang menunggunya ada di `releasing`, yaitu yang
    /// tadi dilihat pengguna. Tugas-tugas itu lalu tidak lagi menunggunya.
    pub fn archive_task(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: i64,
        releasing: &[String],
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let task = stored_task(&tx, id, Some(expected_version))?;
        let released = if task.status == TaskStatus::Approved {
            0
        } else {
            release(&tx, id, waiting_for(&tx, id)?, releasing, by.now_ms)?
        };
        move_task(&tx, id, task.status, TaskStatus::Archived, "task.archived", by.now_ms)?;
        self.allowed(&tx, by, "task.archive", ("task", id), json!({ "released": released }))?;
        tx.commit()?;
        Ok(())
    }

    /// Menghapus isi sebuah tugas bersama semua hasilnya, juga yang sudah menjadi pengetahuan. Prasyarat yang sudah
    /// disetujui juga dilepas, karena hasilnya ikut hilang.
    pub fn delete_task(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: i64,
        releasing: &[String],
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let task = stored_task(&tx, id, Some(expected_version))?;
        let impact = impact(&tx, Item::Task(id))?;
        if impact.is_working {
            return Err(StoreError::InvalidState);
        }
        let released = release(&tx, id, impact.waiting, releasing, by.now_ms)?;
        if task.status != TaskStatus::Archived {
            move_task(&tx, id, task.status, TaskStatus::Archived, "task.deleted", by.now_ms)?;
        }
        erase_tasks(&tx, "SELECT id FROM tasks WHERE id = ?1", id, by.now_ms)?;
        erase_documents(&tx, LEARNED, id, by.now_ms)?;
        let details =
            json!({ "released": released, "results": impact.results, "documents": impact.documents });
        self.allowed(&tx, by, "task.delete", ("task", id), details)?;
        tx.commit()?;
        // Yang gagal dihapus dicoba lagi bersama pembersihan berikutnya.
        let _ = self.sweep_films();
        Ok(())
    }

    /// Menghapus semua versi sebuah dokumen. Hasil yang pernah mengutipnya tetap ada tanpa kutipannya.
    pub fn delete_document(&self, by: &Actor<'_>, id: &str, expected_latest: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let impact = impact(&tx, Item::Document(id))?;
        let latest: i64 = tx.query_row(
            "SELECT max(version_number) FROM document_versions WHERE document_id = ?1",
            [id],
            |row| row.get(0),
        )?;
        if latest != expected_latest {
            return Err(StoreError::VersionConflict);
        }
        if impact.is_working {
            return Err(StoreError::InvalidState);
        }
        erase_documents(&tx, "id = ?1", id, by.now_ms)?;
        let details = json!({ "versions": latest, "results": impact.results });
        self.allowed(&tx, by, "document.delete", ("document", id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Menghapus seluruh isi proyek yang sudah diarsipkan. `name` diketik pengguna.
    pub fn delete_project(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: i64,
        name: &str,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let (known, status) = stored_project(&tx, id, expected_version)?;
        let impact = impact(&tx, Item::Project(id))?;
        if status != "archived" || impact.is_working {
            return Err(StoreError::InvalidState);
        }
        if name.trim() != known {
            return Err(StoreError::NameMismatch);
        }
        let versions = "SELECT v.id FROM workflow_versions v JOIN automation_workflows w ON w.id = v.workflow_id \
                        WHERE w.project_id = ?1";
        for flow in unfinished(&tx, &format!("workflow_version_id IN ({versions})"), [id])? {
            self.end_flow(&tx, Some(by), &flow, (FlowStatus::Cancelled, Some("project_deleted")), by.now_ms)?;
        }
        tx.execute(
            "UPDATE tasks SET status = 'archived' WHERE project_id = ?1 AND status <> 'archived'",
            [id],
        )?;
        erase_tasks(&tx, "SELECT id FROM tasks WHERE project_id = ?1", id, by.now_ms)?;
        erase_documents(&tx, "project_id = ?1", id, by.now_ms)?;
        tx.execute(
            "UPDATE projects SET name = '', deleted_at_ms = ?2, version = version + 1, updated_at_ms = ?2 WHERE id = ?1",
            params![id, by.now_ms],
        )?;
        let runs = format!("SELECT id FROM workflow_runs WHERE workflow_version_id IN ({versions})");
        for erase in [
            "UPDATE schedules SET state = 'removed', title = '', work_json = '{}', next_due_ms = NULL, \
             version = version + 1 WHERE project_id = ?1 AND state <> 'removed'"
                .to_owned(),
            format!(
                "UPDATE notification_rules SET enabled = 0, removed = 1, title = '', filter_json = '{{}}', \
                 rule_version = rule_version + 1 WHERE project_id = ?1 OR workflow_version_id IN ({versions})"
            ),
            format!("DELETE FROM inbox_notifications WHERE subject_id IN ({runs})"),
            format!(
                "UPDATE workflow_step_runs \
                 SET evidence_json = json_set(json_remove(evidence_json, '$.text'), '$.is_gone', json('true')) \
                 WHERE json_type(evidence_json, '$.text') IS NOT NULL AND workflow_run_id IN ({runs})"
            ),
            format!("UPDATE workflow_runs SET plan_json = '{{}}' WHERE workflow_version_id IN ({versions})"),
            "UPDATE automation_workflows SET state = 'archived', active_version_id = NULL, slug = id, title = '', \
             version = version + 1 WHERE project_id = ?1"
                .to_owned(),
            format!("UPDATE workflow_versions SET definition_json = '{{}}' WHERE id IN ({versions})"),
        ] {
            tx.execute(&erase, [id])?;
        }
        let details = json!({
            "documents": impact.documents, "tasks": impact.tasks, "results": impact.results,
            "workflows": impact.workflows,
        });
        self.allowed(&tx, by, "project.delete", ("project", id), details)?;
        tx.commit()?;
        let _ = self.sweep_films();
        Ok(())
    }

    /// Mengaktifkan lagi proyek yang diarsipkan.
    pub fn reopen_project(&self, by: &Actor<'_>, id: &str, expected_version: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        if stored_project(&tx, id, expected_version)?.1 != "archived" {
            return Err(StoreError::InvalidState);
        }
        tx.execute(
            "UPDATE projects SET status = 'active', version = version + 1, updated_at_ms = ?2 WHERE id = ?1",
            params![id, by.now_ms],
        )?;
        self.allowed(&tx, by, "project.reopen", ("project", id), json!({}))?;
        tx.commit()?;
        Ok(())
    }

    pub fn archive(&self) -> Result<Archive, StoreError> {
        let projects = self
            .conn
            .prepare(
                "SELECT id, name, version FROM projects WHERE status = 'archived' AND deleted_at_ms IS NULL \
                 ORDER BY updated_at_ms DESC, id",
            )?
            .query_map([], |row| Ok(Project { id: row.get(0)?, name: row.get(1)?, version: row.get(2)? }))?
            .collect::<Result<_, _>>()?;
        let mut tasks: Vec<ArchivedTask> = self
            .conn
            .prepare(
                "SELECT t.id, t.title, p.name, t.version, EXISTS (SELECT 1 FROM task_reviews rv \
                 WHERE rv.task_id = t.id AND rv.decision = 'approved') FROM tasks t JOIN projects p ON p.id = t.project_id \
                 WHERE t.status = 'archived' AND t.deleted_at_ms IS NULL AND p.status = 'active' \
                 ORDER BY t.updated_at_ms DESC, t.id LIMIT ?1",
            )?
            .query_map([TASKS_SHOWN + 1], |row| {
                Ok(ArchivedTask {
                    id: row.get(0)?,
                    title: row.get(1)?,
                    project: row.get(2)?,
                    version: row.get(3)?,
                    is_approved: row.get(4)?,
                })
            })?
            .collect::<Result<_, _>>()?;
        let has_more = tasks.len() > TASKS_SHOWN;
        tasks.truncate(TASKS_SHOWN);
        Ok(Archive { projects, tasks, has_more })
    }
}

fn impact(tx: &Connection, item: Item<'_>) -> Result<Impact, StoreError> {
    let count = |sql: &str, id: &str| tx.query_row(sql, [id], |row| row.get::<_, i64>(0));
    Ok(match item {
        Item::Document(id) => {
            if count("SELECT count(*) FROM documents WHERE id = ?1 AND deleted_at_ms IS NULL", id)? == 0 {
                return Err(StoreError::Missing);
            }
            let used = "FROM task_runs r WHERE r.id IN (SELECT x.run_id FROM run_context x \
                        JOIN document_versions v ON v.id = x.version_id WHERE v.document_id = ?1)";
            Impact {
                is_working: count(
                    &format!("SELECT count(*) {used} AND r.status IN ('queued','running')"),
                    id,
                )? > 0,
                results: count(&format!("SELECT count(*) {used} AND r.status = 'succeeded'"), id)?,
                documents: 1,
                ..Impact::default()
            }
        }
        Item::Task(id) => {
            let task = stored_task(tx, id, None)?;
            let waiting = waiting_for(tx, id)?;
            let at_work = |status: TaskStatus| matches!(status, TaskStatus::Queued | TaskStatus::Running);
            let learned = format!("SELECT count(*) FROM documents WHERE deleted_at_ms IS NULL AND {LEARNED}");
            Impact {
                is_working: at_work(task.status)
                    || waiting.iter().any(|task| at_work(task.status))
                    || count(
                        "SELECT count(*) FROM learned_documents l JOIN document_versions v ON v.document_id = l.document_id \
                         JOIN run_context x ON x.version_id = v.id JOIN task_runs r ON r.id = x.run_id \
                         WHERE l.task_id = ?1 AND r.status IN ('queued','running')",
                        id,
                    )? > 0,
                waiting,
                tasks: 1,
                documents: count(&learned, id)?,
                results: count(
                    "SELECT count(*) FROM task_results s JOIN task_runs r ON r.id = s.run_id WHERE r.task_id = ?1",
                    id,
                )?,
                ..Impact::default()
            }
        }
        Item::Project(id) => {
            if count("SELECT count(*) FROM projects WHERE id = ?1 AND deleted_at_ms IS NULL", id)? == 0 {
                return Err(StoreError::Missing);
            }
            let kept = "project_id = ?1 AND deleted_at_ms IS NULL";
            let flows = "FROM workflow_runs r JOIN workflow_versions v ON v.id = r.workflow_version_id \
                         JOIN automation_workflows w ON w.id = v.workflow_id WHERE w.project_id = ?1 \
                         AND (r.status = 'needs_confirmation' OR (r.started_at_ms IS NOT NULL AND r.finished_at_ms IS NULL))";
            let tasks =
                |filter: &str| count(&format!("SELECT count(*) FROM tasks WHERE {kept} {filter}"), id);
            Impact {
                is_working: tasks("AND status IN ('queued','running')")? > 0
                    || count(&format!("SELECT count(*) {flows}"), id)? > 0,
                documents: count(&format!("SELECT count(*) FROM documents WHERE {kept}"), id)?,
                tasks: tasks("")?,
                unfinished: tasks(&format!("AND {UNFINISHED}"))?,
                results: count(
                    "SELECT count(*) FROM task_results s JOIN task_runs r ON r.id = s.run_id \
                     JOIN tasks t ON t.id = r.task_id WHERE t.project_id = ?1 AND t.deleted_at_ms IS NULL",
                    id,
                )?,
                workflows: count(
                    "SELECT count(*) FROM automation_workflows WHERE project_id = ?1 AND state <> 'archived'",
                    id,
                )?,
                waiting: Vec::new(),
            }
        }
    })
}

/// Tugas yang belum selesai dan menunggu tugas ini.
fn waiting_for(tx: &Connection, id: &str) -> Result<Vec<Affected>, StoreError> {
    let mut statement = tx.prepare(&format!(
        "SELECT t.id, t.title, t.status FROM task_dependencies d JOIN tasks t ON t.id = d.task_id \
         WHERE d.prerequisite_task_id = ?1 AND t.{UNFINISHED} ORDER BY t.created_at_ms, t.id"
    ))?;
    let rows = statement.query_map([id], |row| {
        Ok(Affected { task_id: row.get(0)?, title: row.get(1)?, status: word(row, 2, TaskStatus::parse)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Melepas tugas dari prasyaratnya. Versinya naik, sehingga formulir yang masih terbuka tidak menulis balik.
fn release(
    tx: &Connection,
    id: &str,
    waiting: Vec<Affected>,
    releasing: &[String],
    now_ms: i64,
) -> Result<usize, StoreError> {
    if waiting.iter().any(|task| !releasing.contains(&task.task_id)) {
        return Err(StoreError::StillNeeded);
    }
    for task in &waiting {
        tx.execute(
            "DELETE FROM task_dependencies WHERE task_id = ?1 AND prerequisite_task_id = ?2",
            [&task.task_id, id],
        )?;
        tx.execute(
            "UPDATE tasks SET version = version + 1, updated_at_ms = ?2 WHERE id = ?1",
            params![task.task_id, now_ms],
        )?;
        note_status(tx, &task.task_id, task.status, "task.released", now_ms)?;
    }
    Ok(waiting.len())
}

/// Mengosongkan tugas yang dipilih `mine`, sebuah query dengan `?1`. Semuanya sudah diarsipkan.
fn erase_tasks(tx: &Connection, mine: &str, id: &str, now_ms: i64) -> Result<(), StoreError> {
    tx.execute(
        &format!(
            "UPDATE tasks SET title = '', instructions = '', deleted_at_ms = ?2, version = version + 1, \
             updated_at_ms = ?2 WHERE deleted_at_ms IS NULL AND id IN ({mine})"
        ),
        params![id, now_ms],
    )?;
    let runs = format!("SELECT id FROM task_runs WHERE task_id IN ({mine})");
    for erase in [
        format!("DELETE FROM task_partials WHERE run_id IN ({runs})"),
        format!("DELETE FROM run_context WHERE run_id IN ({runs})"),
        format!("UPDATE task_results SET result_text = '' WHERE run_id IN ({runs})"),
        format!("UPDATE task_reviews SET note = '' WHERE task_id IN ({mine})"),
        format!("UPDATE task_runs SET snapshot_json = '{{}}' WHERE task_id IN ({mine})"),
        format!("UPDATE control_sessions SET mandate_json = '{{}}' WHERE run_id IN ({runs})"),
        format!("UPDATE control_rounds SET sent_text = NULL WHERE run_id IN ({runs})"),
        format!("UPDATE guest_handoffs SET sent_text = NULL WHERE run_id IN ({runs})"),
        format!("DELETE FROM recording_frames WHERE run_id IN ({runs})"),
        format!("UPDATE control_steps SET step_json = '{{}}', seen_text = NULL WHERE run_id IN ({runs})"),
        format!("UPDATE connector_missions SET mission_json = '{{}}' WHERE run_id IN ({runs})"),
        format!("UPDATE connector_rounds SET sent_text = NULL WHERE run_id IN ({runs})"),
        format!(
            "UPDATE connector_calls SET arguments_json = '{{}}', reply_text = NULL WHERE run_id IN ({runs})"
        ),
        format!("UPDATE plan_offers SET offer_json = '{{}}', material = '-' WHERE task_id IN ({mine})"),
        format!(
            "DELETE FROM task_dependencies WHERE task_id IN ({mine}) OR prerequisite_task_id IN ({mine})"
        ),
        format!("DELETE FROM inbox_notifications WHERE subject_id IN ({mine})"),
        format!("DELETE FROM event_journal WHERE subject_type = 'task' AND subject_id IN ({mine})"),
    ] {
        tx.execute(&erase, [id])?;
    }
    Ok(())
}

fn erase_documents(tx: &Connection, filter: &str, id: &str, now_ms: i64) -> Result<(), StoreError> {
    tx.execute(
        &format!(
            "UPDATE documents SET title = '', deleted_at_ms = ?2 WHERE deleted_at_ms IS NULL AND {filter}"
        ),
        params![id, now_ms],
    )?;
    tx.execute(
        &format!(
            "UPDATE document_versions SET content_text = '' WHERE content_text <> '' \
             AND document_id IN (SELECT id FROM documents WHERE {filter})"
        ),
        [id],
    )?;
    Ok(())
}

fn stored_project(tx: &Connection, id: &str, expected: i64) -> Result<(String, String), StoreError> {
    let (name, status, version): (String, String, i64) = tx
        .query_row(
            "SELECT name, status, version FROM projects WHERE id = ?1 AND deleted_at_ms IS NULL",
            [id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .optional()?
        .ok_or(StoreError::Missing)?;
    if version == expected { Ok((name, status)) } else { Err(StoreError::VersionConflict) }
}

// Ruang kerja

impl Registry {
    /// Menandai sebuah ruang kerja terhapus. `name` diketik pengguna. Kunci dan filenya dihapus
    /// [`Self::finish_deletions`], sehingga proses yang mati di antaranya tetap menyelesaikannya.
    pub fn delete_workspace(
        &self,
        by: &Actor<'_>,
        proof_method: &str,
        id: &str,
        name: &str,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let title: String = tx
            .query_row(
                "SELECT w.title FROM workspace_access a JOIN workspaces w ON w.id = a.workspace_id \
                 WHERE a.principal_id = ?1 AND w.id = ?2 AND w.status <> 'archived'",
                [by.principal_id, id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::Missing)?;
        if name.trim() != title {
            return Err(StoreError::NameMismatch);
        }
        tx.execute(
            "UPDATE workspaces SET status = 'archived', title = '', slug = id, deleted_at_ms = ?2, cleared_at_ms = NULL \
             WHERE id = ?1",
            params![id, by.now_ms],
        )?;
        tx.execute("DELETE FROM telegram_bot_bindings WHERE workspace_id = ?1", [id])?;
        let details = json!({ "workspace_id": id, "proof": proof_method });
        let who = (Some(by.principal_id), Some(by.session_id));
        self.record(&tx, who.0, who.1, "workspace.delete", Outcome::Allowed, details, by.now_ms)?;
        tx.commit()?;
        Ok(())
    }

    /// Menghapus kunci lalu file dari ruang kerja yang sudah ditandai. Aman diulang. Mengembalikan yang selesai.
    pub fn finish_deletions(
        &self,
        data_dir: &Path,
        vault: &dyn Vault,
        now_ms: i64,
    ) -> Result<usize, StoreError> {
        let ids: Vec<String> = self
            .conn
            .prepare("SELECT id FROM workspaces WHERE deleted_at_ms IS NOT NULL AND cleared_at_ms IS NULL")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for id in &ids {
            clear(data_dir, vault, id)?;
            self.conn
                .execute("UPDATE workspaces SET cleared_at_ms = ?2 WHERE id = ?1", params![id, now_ms])?;
        }
        Ok(ids.len())
    }
}

/// Kuncinya lebih dulu, karena tanpa kunci semua salinannya langsung tidak bisa dibaca.
fn clear(data_dir: &Path, vault: &dyn Vault, id: &str) -> Result<(), StoreError> {
    let unavailable = |_| StoreError::VaultUnavailable;
    let database = workspace_path(data_dir, id)?;
    let copies = local_copies(data_dir, id)?;
    // Nama kunci provider dan token bot hanya ada di dalam databasenya.
    if let Ok(Some(key)) = stored_key(vault, &dek_name(id))
        && let Ok(Some(names)) = secret_names(&database, &key)
    {
        for name in names {
            vault.delete(&name).map_err(unavailable)?;
        }
    }
    let old = copies.iter().filter(|copy| copy.kind == CopyKind::Replaced);
    let old = old.map(|copy| format!("{}.lama-{}", dek_name(id), copy.at_ms));
    for name in [dek_name(id), anchor_name(id)].into_iter().chain(old) {
        vault.delete(&name).map_err(unavailable)?;
    }
    let mut folders = vec![copies_folder(data_dir, id), database.with_file_name("").to_owned()];
    for copy in copies.iter().filter(|copy| copy.kind == CopyKind::Replaced) {
        folders.push(replaced_folder(data_dir, id, copy.at_ms)?);
    }
    for folder in folders {
        match fs::remove_dir_all(folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
    }
    Ok(())
}

fn secret_names(
    database: &Path,
    key: &cosmus_secure_store::DataKey,
) -> Result<Option<Vec<String>>, StoreError> {
    if !fs::exists(database)? {
        return Ok(None);
    }
    let conn = crate::connection::open(database, key)?;
    let names = conn
        .prepare(
            "SELECT secret_ref FROM model_profiles WHERE secret_ref IS NOT NULL \
             UNION SELECT secret_ref FROM telegram_connections UNION SELECT secret_ref FROM connectors",
        )?
        .query_map([], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    Ok(Some(names))
}
