//! Laporan dari run yang sudah membaca aplikasi lain: tugas yang bahannya teks yang dibaca run itu. Teksnya tidak
//! disalin, jadi ikut hilang saat masa simpannya habis.

use cosmus_approval::{Action, Plan, Way};
use cosmus_domain::{
    automation::SEEN_TEXT_MS,
    errand::{is_reply_app, is_talk_app, mentions, reply_app, talk_app, wants_reading, wants_reply},
    plain,
    work::{TITLE_CHARS, TaskStatus, Template},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::{
    Actor, AppGrant, How, NOTHING_LEFT, StoreError, TaskDraft, Terms, Workspace,
    automation::{targets, texts_of},
    chat::{has_app_material, is_plan},
    connectors::GAVE_REPLIES,
    control::GAVE_MATERIAL,
    inbox::HAS_LATER,
    work::{insert_task, stored_task},
};

/// Aplikasi yang dimaksud perintah membalas yang tidak menyebutnya, selama belum ada yang didaftarkan.
const USUAL_APP: &str = "WhatsApp";

/// Run yang seluruh workflow-nya selesai dan laporannya belum dibuat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueReport {
    pub run_id: String,
    /// Isi versi workflow yang disetujui.
    pub definition: String,
    title: String,
    project_id: String,
    principal_id: String,
}

/// Satu bacaan dari aplikasi lain. Bukan perintah, dan tidak dipercaya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reading {
    /// Nama aplikasinya, dan percakapannya bila langkahnya membuka beberapa.
    pub label: String,
    /// Kosong bila masa simpannya sudah lewat.
    pub text: Option<String>,
    pub is_cut: bool,
    /// Yang terbaru ada di akhir, seperti di percakapan.
    pub ends_newest: bool,
}

/// Run yang dilaporkan sebuah tugas.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportOf {
    pub run_id: String,
    pub workflow: String,
    pub readings: Vec<Reading>,
}

/// Yang diminta dari agen sesudah aplikasinya dibaca.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Wanted<'a> {
    pub instructions: &'a str,
    pub agent_id: &'a str,
    /// Tugas yang dilanjutkan dengan bacaannya. Kosong untuk tugas baru.
    pub task_id: Option<&'a str>,
}

/// Bahan belum ada: tugasnya meminta sebuah aplikasi dibaca, tetapi tidak ada yang dibaca dari sana.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lack {
    pub project_id: String,
    pub agent_id: String,
    /// Judul dan instruksi tugasnya, didahului tugas yang melahirkannya.
    pub text: String,
    pub app: String,
    /// Kosong bila aplikasinya belum didaftarkan.
    pub target_id: Option<String>,
    /// Pembacaan untuk tugas ini yang sudah diajukan dan belum selesai.
    pub run_id: Option<String>,
}

impl Workspace {
    pub fn lack_of(&self, task_id: &str) -> Result<Option<Lack>, StoreError> {
        lack_of(&self.conn, task_id)
    }

    /// Yang teksnya sudah melewati masa simpan tidak ikut, karena tidak ada lagi yang bisa dilaporkan.
    pub fn due_reports(&self, now_ms: i64) -> Result<Vec<DueReport>, StoreError> {
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT r.id, v.definition_json, w.title, w.project_id, r.requested_by FROM workflow_runs r \
             JOIN workflow_versions v ON v.id = r.workflow_version_id \
             JOIN automation_workflows w ON w.id = v.workflow_id \
             JOIN projects p ON p.id = w.project_id AND p.status = 'active' \
             WHERE r.status = 'succeeded' AND r.requested_by IS NOT NULL AND r.finished_at_ms >= ?1 \
             AND json_type(v.definition_json, '$.report') IS NOT NULL \
             AND (NOT {HAS_LATER} OR r.follow_code = '{NOTHING_LEFT}') \
             AND NOT EXISTS (SELECT 1 FROM flow_reports f WHERE f.run_id = r.id) ORDER BY r.finished_at_ms, r.id"
        ))?;
        let rows = statement.query_map([now_ms - SEEN_TEXT_MS], |row| {
            Ok(DueReport {
                run_id: row.get(0)?,
                definition: row.get(1)?,
                title: row.get(2)?,
                project_id: row.get(3)?,
                principal_id: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Memberikan bacaannya kepada tugas yang dilanjutkan, atau membuat tugas laporannya, dan memulainya bila `how` ada.
    /// Yang memulai sendiri tidak pernah lewat cloud. Agen yang sudah tidak bekerja tidak ikut, dan tugasnya menunggu
    /// orang memilih penggantinya.
    pub fn create_report(
        &self,
        due: &DueReport,
        wanted: Wanted<'_>,
        how: Option<&How<'_>>,
        now_ms: i64,
    ) -> Result<String, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let by = Actor { principal_id: &due.principal_id, session_id: "", now_ms };
        let continued = match wanted.task_id {
            Some(id) => taking(&tx, id, &due.project_id)?.map(|(version, agent)| (id, version, agent)),
            None => None,
        };
        let (id, version, is_working) = match continued {
            Some((id, version, agent_id)) => (id.to_owned(), version, works(&tx, &agent_id)?),
            // Juga bila tugas yang dilanjutkan sudah dihapus, disetujui, atau sedang dikerjakan tanpa bacaan ini.
            None => {
                let is_working = works(&tx, wanted.agent_id)?;
                let title: String = format!("Laporan: {}", due.title).chars().take(TITLE_CHARS).collect();
                let draft = TaskDraft {
                    title: &title,
                    instructions: wanted.instructions,
                    agent_id: is_working.then_some(wanted.agent_id),
                    template: Template::General,
                    waits_for: &[],
                    terms: Terms::default(),
                };
                (insert_task(&tx, &due.project_id, &draft, "task.created", &by)?, 1, is_working)
            }
        };
        tx.execute(
            "INSERT INTO flow_reports (run_id, task_id, created_at_ms) VALUES (?1, ?2, ?3)",
            params![due.run_id, id, now_ms],
        )?;
        self.note(&tx, None, now_ms, "task.report", ("task", &id), json!({ "run_id": due.run_id }))?;
        if let Some(how) = how.filter(|_| is_working) {
            self.start_by_itself(&tx, &by, (&id, version), *how, &[])?;
        }
        tx.commit()?;
        Ok(id)
    }
}

fn works(tx: &Connection, agent_id: &str) -> Result<bool, StoreError> {
    let active = "SELECT 1 FROM agents WHERE id = ?1 AND active = 1 AND archived_at_ms IS NULL";
    Ok(tx.prepare_cached(active)?.exists([agent_id])?)
}

/// Versi dan agen tugas yang masih bisa menerima sebuah bacaan: belum punya, dan bisa langsung dikerjakan.
fn taking(tx: &Connection, task_id: &str, project_id: &str) -> Result<Option<(i64, String)>, StoreError> {
    let found = tx.query_row(
        "SELECT t.version, t.agent_id FROM tasks t WHERE t.id = ?1 AND t.project_id = ?2 \
         AND t.deleted_at_ms IS NULL AND t.template_key = 'general' AND t.agent_id IS NOT NULL \
         AND t.status IN ('ready','revision_requested') \
         AND NOT EXISTS (SELECT 1 FROM flow_reports f WHERE f.task_id = t.id) \
         AND NOT EXISTS (SELECT 1 FROM plan_offers o WHERE o.task_id = t.id) \
         AND NOT EXISTS (SELECT 1 FROM task_dependencies d WHERE d.task_id = t.id AND NOT EXISTS ( \
           SELECT 1 FROM task_reviews v WHERE v.task_id = d.prerequisite_task_id AND v.decision = 'approved'))",
        [task_id, project_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    );
    Ok(found.optional()?)
}

/// Kosong bila bahannya ada, tidak diminta, atau masih ditunggu dari tugas lain.
pub(crate) fn lack_of(conn: &Connection, task_id: &str) -> Result<Option<Lack>, StoreError> {
    let task = match stored_task(conn, task_id, None) {
        Err(StoreError::Missing) => return Ok(None),
        task => task?,
    };
    let is_open =
        matches!(task.status, TaskStatus::Ready | TaskStatus::Review | TaskStatus::RevisionRequested);
    let (true, Template::General, Some(agent_id)) = (is_open, task.template, task.agent_id) else {
        return Ok(None);
    };
    let born_of: Option<String> = conn
        .prepare_cached("SELECT run_id FROM delegations WHERE task_id = ?1")?
        .query_row([task_id], |row| row.get(0))
        .optional()?;
    let text = format!("{}\n{}", task.title, task.instructions);
    let Some(unread) = unread_source(conn, &text, born_of.as_deref())? else { return Ok(None) };
    let has_other = format!(
        "SELECT 1 FROM flow_reports WHERE task_id = ?1 \
                     UNION ALL SELECT 1 FROM control_sessions c JOIN task_runs k ON k.id = c.run_id \
                       WHERE k.task_id = ?1 AND {GAVE_MATERIAL} \
                     UNION ALL SELECT 1 FROM connector_missions c JOIN task_runs k ON k.id = c.run_id \
                       WHERE k.task_id = ?1 AND {GAVE_REPLIES} \
                     UNION ALL SELECT 1 FROM task_dependencies d WHERE d.task_id = ?1 AND NOT EXISTS ( \
                       SELECT 1 FROM task_reviews v WHERE v.task_id = d.prerequisite_task_id \
                       AND v.decision = 'approved')"
    );
    if is_plan(conn, task_id)? || conn.prepare_cached(&has_other)?.exists([task_id])? {
        return Ok(None);
    }
    let runs: Vec<String> = conn
        .prepare_cached(
            "SELECT id FROM (SELECT id FROM task_runs WHERE task_id = ?1 ORDER BY queued_at_ms DESC, id DESC LIMIT 1) \
             UNION SELECT v.run_id FROM task_dependencies d JOIN task_reviews v \
               ON v.task_id = d.prerequisite_task_id AND v.decision = 'approved' WHERE d.task_id = ?1",
        )?
        .query_map([task_id], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    for run in &runs {
        if has_material(conn, run)? {
            return Ok(None);
        }
    }
    let run_id = conn
        .prepare_cached(
            "SELECT r.id FROM workflow_runs r JOIN workflow_versions v ON v.id = r.workflow_version_id \
             WHERE r.status IN ('pending_approval','queued','running') \
             AND v.definition_json ->> '$.report.task_id' = ?1 ORDER BY r.created_at_ms DESC, r.id DESC LIMIT 1",
        )?
        .query_row([task_id], |row| row.get(0))
        .optional()?;
    let Unread { text, app, target_id } = unread;
    Ok(Some(Lack { project_id: task.project_id, agent_id, text, app, target_id, run_id }))
}

/// Aplikasi yang harus dibaca lebih dulu untuk sebuah pekerjaan.
pub(crate) struct Unread {
    text: String,
    app: String,
    target_id: Option<String>,
}

/// Aplikasi yang diminta teks ini, atau oleh tugas yang melahirkannya lewat hasil run `born_of`. Tugas turunan sering
/// hanya menyebut "langkah 5". Kosong bila di sepanjang jalurnya bahannya sudah pernah ada.
pub(crate) fn unread_source(
    conn: &Connection,
    text: &str,
    born_of: Option<&str>,
) -> Result<Option<Unread>, StoreError> {
    let origins = born_of.map_or(Ok(Vec::new()), |run| origins(conn, run))?;
    let mut found = unread_app(conn, text)?;
    for (_, asked) in &origins {
        if found.is_none() {
            found = unread_app(conn, asked)?;
        }
    }
    let Some((app, target_id)) = found else { return Ok(None) };
    for (run, _) in &origins {
        if has_material(conn, run)? {
            return Ok(None);
        }
    }
    // Nama percakapannya biasanya hanya ada di kata-kata orangnya sendiri.
    let mut whole: Vec<&str> = origins.iter().map(|(_, asked)| asked.as_str()).collect();
    whole.push(text);
    Ok(Some(Unread { text: whole.join("\n"), app, target_id }))
}

/// Run ini dan semua run yang melahirkan tugasnya, dengan judul dan instruksi tugas masing-masing. Yang paling awal lebih
/// dulu.
fn origins(conn: &Connection, run_id: &str) -> Result<Vec<(String, String)>, StoreError> {
    let mut statement = conn.prepare_cached(
        "WITH RECURSIVE up(run) AS ( \
           SELECT ?1 \
           UNION SELECT g.run_id FROM up JOIN task_runs r ON r.id = up.run \
             JOIN delegations g ON g.task_id = r.task_id) \
         SELECT r.id, t.title || char(10) || t.instructions FROM up JOIN task_runs r ON r.id = up.run \
         JOIN tasks t ON t.id = r.task_id ORDER BY t.created_at_ms, t.id",
    )?;
    let rows = statement.query_map([run_id], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Aplikasi yang diminta dibaca oleh teks ini, dan ID-nya bila sudah didaftarkan.
fn unread_app(conn: &Connection, text: &str) -> Result<Option<(String, Option<String>)>, StoreError> {
    let is_reply = wants_reply(text);
    if !is_reply && !wants_reading(text) {
        return Ok(None);
    }
    if let Some(grant) = app_to_read(text, &targets(conn)?) {
        return Ok(Some((plain(&grant.name), Some(grant.id.clone()))));
    }
    let known = if is_reply { Some(reply_app(text).unwrap_or(USUAL_APP)) } else { talk_app(text) };
    Ok(known.map(|app| (app.to_owned(), None)))
}

/// Aplikasi terdaftar yang harus dibaca untuk tugas ini. Percakapan yang harus dibalas juga dibaca dulu.
pub fn app_to_read<'a>(text: &str, apps: &'a [AppGrant]) -> Option<&'a AppGrant> {
    if !wants_reply(text) {
        return apps.iter().filter(|_| wants_reading(text)).find(|grant| mentions(text, &grant.name));
    }
    let mut talks = apps.iter().filter(|grant| is_talk_app(&grant.name));
    if reply_app(text).is_some() {
        return talks.find(|grant| is_reply_app(text, &grant.name));
    }
    let mut talks: Vec<_> = talks.collect();
    // Yang sudah diizinkan lebih dulu, bila orangnya tidak menyebut aplikasinya.
    talks.sort_by_key(|grant| !grant.is_enabled);
    talks.first().copied()
}

/// Run ini bekerja dengan bacaan dari aplikasi lain, atau dengan dokumen yang dipilih orangnya.
fn has_material(conn: &Connection, run_id: &str) -> Result<bool, StoreError> {
    let picked = "SELECT 1 FROM run_context WHERE run_id = ?1";
    Ok(conn.prepare_cached(picked)?.exists([run_id])? || has_app_material(conn, run_id)?)
}

/// Kosong bila tugas ini bukan laporan.
pub(crate) fn report_of(conn: &Connection, task_id: &str) -> Result<Option<ReportOf>, StoreError> {
    let found: Option<(String, String)> = conn
        .query_row(
            "SELECT f.run_id, w.title FROM flow_reports f JOIN workflow_runs r ON r.id = f.run_id \
             JOIN workflow_versions v ON v.id = r.workflow_version_id \
             JOIN automation_workflows w ON w.id = v.workflow_id WHERE f.task_id = ?1",
            [task_id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    let Some((run_id, workflow)) = found else { return Ok(None) };
    let readings = readings(conn, &run_id)?;
    Ok(Some(ReportOf { run_id, workflow, readings }))
}

fn readings(conn: &Connection, run_id: &str) -> Result<Vec<Reading>, StoreError> {
    let mut readings = Vec::new();
    for (run, ordinal, text) in texts_of(conn, run_id)? {
        let plan: String =
            conn.query_row("SELECT plan_json FROM workflow_runs WHERE id = ?1", [&run], |row| row.get(0))?;
        let plan = Plan::read(&plan).map_err(|_| StoreError::DamagedRow)?;
        let step = plan.step(ordinal).ok_or(StoreError::DamagedRow)?;
        let app = &step.target.name;
        let ends_newest = matches!(
            step.action,
            Action::ScreenScroll { way: Way::Up, .. } | Action::ScreenTour { way: Way::Up, .. }
        );
        match (&step.action, text.text) {
            (Action::ScreenTour { names, .. }, Some(all)) if !talks(names, &all).is_empty() => {
                for (name, part) in talks(names, &all) {
                    let label = format!("{app} › {name}");
                    readings.push(Reading {
                        label,
                        text: Some(part.to_owned()),
                        is_cut: text.is_cut,
                        ends_newest,
                    });
                }
            }
            (_, all) => {
                readings.push(Reading { label: app.clone(), text: all, is_cut: text.is_cut, ends_newest })
            }
        }
    }
    Ok(readings)
}

/// Memisahkan hasil kunjungan ke beberapa percakapan menurut judul yang ditulis COSMUS. Baris isi tidak pernah diawali
/// tanda judul, lihat `platform_bridge`.
fn talks<'a>(names: &'a [String], text: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut found: Vec<(&str, usize, usize)> = Vec::new();
    let mut from = 0;
    for name in names {
        let mark = format!("## {name}\n");
        let at = if from == 0 && text.starts_with(&mark) {
            Some(0)
        } else {
            text[from..].find(&format!("\n\n{mark}")).map(|at| from + at + 2)
        };
        let Some(at) = at else { continue };
        found.push((name, at, at + mark.len()));
        from = at + mark.len();
    }
    let ends = found.iter().skip(1).map(|(_, at, _)| at - 2).chain([text.len()]);
    found
        .iter()
        .zip(ends)
        .map(|((name, _, start), end)| (*name, text[*start..end.max(*start)].trim()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::talks;

    #[test]
    fn each_conversation_keeps_its_own_words() {
        let names = ["Tim Gudang", "Tim Toko", "Tim Kurir"].map(String::from);
        let text = "## Tim Gudang\nStok 40\n\nbesok kirim\n\n## Tim Toko\n[Tidak dibuka]\n\n## Tim Kurir\n";
        assert_eq!(
            talks(&names, text),
            [("Tim Gudang", "Stok 40\n\nbesok kirim"), ("Tim Toko", "[Tidak dibuka]"), ("Tim Kurir", "")]
        );
        assert_eq!(talks(&names, "teks lama tanpa judul"), []);
    }
}
