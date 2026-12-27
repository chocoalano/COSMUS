//! Riwayat aktivitas ruang kerja, dibaca dari catatan audit. Judul tugas disertakan dari tabelnya sendiri, karena audit
//! hanya menyimpan ID.

use cosmus_domain::automation::FlowStatus;
use rusqlite::{OptionalExtension, Row, ToSql};
use serde_json::json;

use crate::{Actor, Outcome, StoreError, Workspace, audit::Entry, word};

/// Kelompok tindakan untuk saringan. Urutannya sama dengan pilihan di layar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActivityKind {
    Work,
    Crew,
    Automation,
    Models,
    Messages,
    /// Cadangan, pengaturan, dan yang tidak masuk kelompok lain.
    Workspace,
}

impl ActivityKind {
    pub const ALL: [Self; 6] =
        [Self::Work, Self::Crew, Self::Automation, Self::Models, Self::Messages, Self::Workspace];

    /// Bagian nama tindakan sebelum titik.
    const fn families(self) -> &'static [&'static str] {
        match self {
            Self::Work => &["project", "task", "run", "result", "document", "schedule"],
            Self::Crew => &["agent", "role"],
            Self::Automation => &["flow", "step", "approval", "workflow", "target"],
            Self::Models => &["model", "cloud", "usage"],
            Self::Messages => &["notification", "rule", "source", "telegram"],
            Self::Workspace => &[],
        }
    }

    pub fn of(action: &str) -> Self {
        let family = action.split_once('.').map_or(action, |(family, _)| family);
        Self::ALL.into_iter().find(|kind| kind.families().contains(&family)).unwrap_or(Self::Workspace)
    }

    fn condition(self) -> String {
        const FAMILY: &str = "substr(e.action, 1, instr(e.action, '.') - 1)";
        let list = |kinds: &[Self]| {
            let words: Vec<_> =
                kinds.iter().flat_map(|kind| kind.families()).map(|f| format!("'{f}'")).collect();
            words.join(", ")
        };
        match self {
            Self::Workspace => format!("{FAMILY} NOT IN ({})", list(&Self::ALL)),
            kind => format!("{FAMILY} IN ({})", list(&[kind])),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActivityFilter {
    pub kind: Option<ActivityKind>,
    pub agent_id: Option<String>,
    pub outcome: Option<Outcome>,
    pub from_ms: Option<i64>,
    /// Tidak ikut.
    pub to_ms: Option<i64>,
    pub page: usize,
    pub per_page: usize,
}

impl Default for ActivityFilter {
    fn default() -> Self {
        Self { kind: None, agent_id: None, outcome: None, from_ms: None, to_ms: None, page: 0, per_page: 25 }
    }
}

/// Yang bisa dibuka dari sebuah baris riwayat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Subject {
    Task {
        project_id: String,
        task_id: String,
        title: String,
        run_id: Option<String>,
    },
    /// ID run otomasi.
    Flow(String),
    /// Jenis dan ID, untuk yang tidak punya halaman sendiri.
    Other(String, Option<String>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Activity {
    pub sequence: i64,
    pub at_ms: i64,
    pub action: String,
    pub outcome: Outcome,
    /// `None` bila dilakukan COSMUS sendiri.
    pub actor_id: Option<String>,
    pub actor: Option<String>,
    pub agent: Option<String>,
    pub subject: Subject,
    /// Kode alasannya, untuk yang gagal atau ditolak.
    pub code: Option<String>,
    /// Status akhir run otomasi.
    pub ending: Option<FlowStatus>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActivityPage {
    /// Yang terbaru lebih dulu.
    pub entries: Vec<Activity>,
    pub total: usize,
    pub page: usize,
    pub pages: usize,
}

/// Yang sedang berjalan dan menunggu di ruang kerja ini.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pulse {
    /// Run tugas dan run otomasi.
    pub running: i64,
    pub queued: i64,
    pub awaiting_approval: i64,
}

const FROM: &str = "FROM audit_events e LEFT JOIN workspace_members m ON m.principal_id = e.principal_id \
     LEFT JOIN model_calls c ON e.subject_type = 'model_call' AND c.id = e.subject_id \
     LEFT JOIN task_runs r ON r.id = CASE e.subject_type WHEN 'run' THEN e.subject_id ELSE c.run_id END \
     LEFT JOIN tasks t ON t.id = CASE e.subject_type WHEN 'task' THEN e.subject_id ELSE r.task_id END \
     LEFT JOIN agents a ON a.id = CASE e.subject_type WHEN 'agent' THEN e.subject_id \
       ELSE coalesce(r.agent_id, t.agent_id) END";

/// Audit mencatat bahwa run otomasi ditutup, bukan bahwa hasilnya baik. Yang dibatalkan orang bukan kegagalan.
const OUTCOME: &str = "CASE WHEN e.action = 'flow.end' AND json_extract(e.details_json, '$.status') \
       IN ('failed', 'blocked', 'needs_confirmation') THEN 'failed' \
     WHEN e.action = 'run.cancelled' THEN 'allowed' ELSE e.outcome END";

impl Workspace {
    pub fn activities(&self, filter: &ActivityFilter) -> Result<ActivityPage, StoreError> {
        let outcome = filter.outcome.map(Outcome::as_str);
        let outcome_is = format!("{OUTCOME} =");
        let given: [(&str, &dyn ToSql, bool); 4] = [
            ("a.id =", &filter.agent_id, filter.agent_id.is_some()),
            (&outcome_is, &outcome, outcome.is_some()),
            ("e.created_at_ms >=", &filter.from_ms, filter.from_ms.is_some()),
            ("e.created_at_ms <", &filter.to_ms, filter.to_ms.is_some()),
        ];
        let mut conditions = vec!["1".to_owned()];
        conditions.extend(filter.kind.map(ActivityKind::condition));
        let mut values: Vec<&dyn ToSql> = Vec::new();
        for (test, value, _) in given.iter().filter(|(_, _, is_given)| *is_given) {
            values.push(*value);
            conditions.push(format!("{test} ?{}", values.len()));
        }
        let from = format!("{FROM} WHERE {}", conditions.join(" AND "));
        let total: usize =
            self.conn.query_row(&format!("SELECT count(*) {from}"), &*values, |row| row.get(0))?;
        let per_page = filter.per_page.max(1);
        let pages = total.div_ceil(per_page).max(1);
        let page = filter.page.min(pages - 1);
        let mut statement = self.conn.prepare(&format!(
            "SELECT e.sequence, e.created_at_ms, e.action, {OUTCOME}, e.principal_id, m.display_name, \
             a.display_name, e.subject_type, e.subject_id, t.id, t.project_id, t.title, r.id, \
             coalesce(json_extract(e.details_json, '$.code'), json_extract(e.details_json, '$.reason')), \
             CASE WHEN e.action = 'flow.end' THEN json_extract(e.details_json, '$.status') END \
             {from} ORDER BY e.sequence DESC LIMIT {per_page} OFFSET {}",
            page * per_page
        ))?;
        let entries = statement.query_map(&*values, activity_at)?.collect::<Result<_, _>>()?;
        Ok(ActivityPage { entries, total, page, pages })
    }

    /// Mencatat bahwa `rows` baris riwayat keluar dari ruang kerja ini sebagai file.
    pub fn record_export(&self, by: &Actor<'_>, rows: usize) -> Result<(), StoreError> {
        let entry = Entry {
            action: "history.export",
            subject: ("workspace", None),
            outcome: Outcome::Allowed,
            details: json!({ "rows": rows }),
        };
        self.audit(&self.conn, Some(by), by.now_ms, entry)
    }

    pub fn result_text(&self, run_id: &str) -> Result<String, StoreError> {
        let sql = "SELECT result_text FROM task_results WHERE run_id = ?1";
        let text = self.conn.query_row(sql, [run_id], |row| row.get(0)).optional()?;
        text.ok_or(StoreError::Missing)
    }

    /// Mencatat bahwa hasil satu run keluar dari ruang kerja ini sebagai file berbentuk `form`.
    pub fn record_result_export(&self, by: &Actor<'_>, run_id: &str, form: &str) -> Result<(), StoreError> {
        let entry = Entry {
            action: "result.export",
            subject: ("run", Some(run_id)),
            outcome: Outcome::Allowed,
            details: json!({ "form": form }),
        };
        self.audit(&self.conn, Some(by), by.now_ms, entry)
    }

    pub fn pulse(&self) -> Result<Pulse, StoreError> {
        let sql = "SELECT (SELECT count(*) FROM task_runs WHERE status = 'running') \
                   + (SELECT count(*) FROM workflow_runs WHERE status = 'running'), \
                   (SELECT count(*) FROM task_runs WHERE status = 'queued') \
                   + (SELECT count(*) FROM workflow_runs WHERE status = 'queued'), \
                   (SELECT count(*) FROM workflow_runs WHERE status = 'pending_approval') \
                   + (SELECT count(*) FROM control_steps s JOIN task_runs r ON r.id = s.run_id \
                   AND r.status = 'running' WHERE s.status = 'waiting') \
                   + (SELECT count(*) FROM connector_calls s JOIN task_runs r ON r.id = s.run_id \
                   AND r.status = 'running' WHERE s.status = 'waiting')";
        Ok(self.conn.query_row(sql, [], |row| {
            Ok(Pulse { running: row.get(0)?, queued: row.get(1)?, awaiting_approval: row.get(2)? })
        })?)
    }
}

fn activity_at(row: &Row<'_>) -> rusqlite::Result<Activity> {
    let (kind, id): (String, Option<String>) = (row.get(7)?, row.get(8)?);
    let subject = match (row.get::<_, Option<String>>(9)?, id) {
        (Some(task_id), _) => {
            Subject::Task { task_id, project_id: row.get(10)?, title: row.get(11)?, run_id: row.get(12)? }
        }
        (None, Some(id)) if kind == "flow" => Subject::Flow(id),
        (None, id) => Subject::Other(kind, id),
    };
    Ok(Activity {
        sequence: row.get(0)?,
        at_ms: row.get(1)?,
        action: row.get(2)?,
        outcome: word(row, 3, Outcome::parse)?,
        actor_id: row.get(4)?,
        actor: row.get(5)?,
        agent: row.get(6)?,
        subject,
        code: row.get(13)?,
        ending: row.get::<_, Option<String>>(14)?.as_deref().and_then(FlowStatus::parse),
    })
}
