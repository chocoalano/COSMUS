//! Jadwal, dan tugas yang mulai sendiri sesudah prasyaratnya disetujui. Tidak ada yang bisa mengirim ke cloud atau
//! menjalankan workflow dari sini: yang ditulis hanya tugas lokal, draf, atau run yang menunggu persetujuan.

use cosmus_approval::{Denied, Plan};
use cosmus_domain::{
    new_id,
    schedule::{Due, FireOutcome, ScheduleState, Timing},
    work::{NOTE_CHARS, Template, is_note},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

use crate::{
    Actor, How, RunRequest, Source, StoreError, TaskDraft, Terms, Workspace,
    automation::{Asker, unfinished},
    word,
    work::{check_draft, check_sources, insert_task, open_project},
};

const FIRES_SHOWN: i64 = 5;
const VALUES: usize = 20;

/// Yang dibuat sebuah jadwal setiap kali waktunya tiba.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Planned {
    Workflow {
        id: String,
        /// Jawaban untuk pertanyaan workflow-nya, menurut urutannya.
        values: Vec<String>,
    },
    Task(PlannedTask),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedTask {
    pub title: String,
    pub instructions: String,
    pub agent_id: Option<String>,
    pub template: Template,
    pub sources: Vec<Source>,
}

impl PlannedTask {
    fn draft(&self) -> TaskDraft<'_> {
        TaskDraft {
            title: &self.title,
            instructions: &self.instructions,
            agent_id: self.agent_id.as_deref(),
            template: self.template,
            waits_for: &[],
            terms: Terms::default(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NewSchedule<'a> {
    pub project_id: &'a str,
    pub work: &'a Planned,
    pub timing: &'a Timing,
    /// Saat yang terlewat tetap dikerjakan sesudah aplikasinya dibuka lagi.
    pub catches_up: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schedule {
    pub id: String,
    pub project_id: String,
    pub created_by: String,
    pub title: String,
    pub work: Planned,
    rule: String,
    pub catches_up: bool,
    pub state: ScheduleState,
    pub next_due_ms: Option<i64>,
    pub version: i64,
    /// Yang terbaru lebih dulu.
    pub fires: Vec<Fire>,
}

impl Schedule {
    /// `None` bila aturannya tidak lagi bisa dibaca, misalnya karena zona waktunya tidak dikenal perangkat ini.
    pub fn timing(&self) -> Option<Timing> {
        Timing::parse(&self.rule)
    }
}

/// Satu saat yang sudah dipakai.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fire {
    pub due_at_ms: i64,
    pub decided_at_ms: i64,
    pub outcome: FireOutcome,
    pub code: Option<String>,
    pub earlier: i64,
    pub flow_id: Option<String>,
    pub task_id: Option<String>,
}

/// Yang dilakukan pada satu saat.
#[derive(Debug, Clone, Copy)]
pub enum Deed<'a> {
    Flow {
        plan: &'a Plan,
        epoch: i64,
    },
    Task(How<'a>),
    /// Tugasnya dibuat dan menunggu orang, dengan alasannya.
    Draft(&'static str),
    Nothing(FireOutcome, &'static str),
}

/// Tugas yang prasyaratnya sudah lengkap dan boleh mulai sendiri.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Follower {
    pub task_id: String,
    pub template: Template,
    version: i64,
    principal_id: String,
}

impl Workspace {
    pub fn create_schedule(
        &self,
        by: &Actor<'_>,
        new: &NewSchedule<'_>,
        request_key: &str,
    ) -> Result<String, StoreError> {
        let (work, rule) = (written(new.work), new.timing.to_string());
        let tx = self.conn.unchecked_transaction()?;
        let (name, workflow) = check(&tx, new)?;
        let kind = if workflow.is_some() { "workflow" } else { "task" };
        let catches_up = if new.catches_up { "1" } else { "0" };
        let payload = [new.project_id, kind, &name, workflow.unwrap_or(""), &work, &rule, catches_up];
        let id = self.once(&tx, by, "schedule.create", request_key, &payload, || {
            let next = new.timing.next_after(by.now_ms).ok_or(StoreError::NeverDue)?;
            let id = new_id();
            tx.execute(
                "INSERT INTO schedules (id, project_id, created_by, kind, workflow_id, title, work_json, timing, \
                 catches_up, state, next_due_ms, created_at_ms, updated_at_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 'active', ?10, ?11, ?11)",
                params![
                    id,
                    new.project_id,
                    by.principal_id,
                    kind,
                    workflow,
                    name,
                    work,
                    rule,
                    new.catches_up,
                    next,
                    by.now_ms
                ],
            )?;
            let details = json!({ "kind": kind, "workflow_id": workflow, "timing": rule });
            self.allowed(&tx, by, "schedule.create", ("schedule", &id), details)?;
            Ok(id)
        })?;
        tx.commit()?;
        Ok(id)
    }

    /// Mengganti waktu dan isinya. Jenis dan workflow-nya tetap. Jadwal satu kali yang sudah lewat menjadi aktif lagi.
    pub fn change_schedule(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: i64,
        new: &NewSchedule<'_>,
    ) -> Result<(), StoreError> {
        let (work, rule) = (written(new.work), new.timing.to_string());
        self.turn_schedule(by, id, expected_version, "schedule.change", |tx, stored| {
            let (name, workflow) = check(tx, new)?;
            if stored.project_id != new.project_id || stored.workflow_id.as_deref() != workflow {
                return Err(StoreError::InvalidState);
            }
            let next = match stored.state {
                ScheduleState::Paused => None,
                _ => Some(stored.next(new.timing, by.now_ms)?),
            };
            let state = if next.is_some() { ScheduleState::Active } else { ScheduleState::Paused };
            tx.execute(
                "UPDATE schedules SET title = ?2, work_json = ?3, timing = ?4, catches_up = ?5, state = ?6, \
                 next_due_ms = ?7 WHERE id = ?1",
                params![id, name, work, rule, new.catches_up, state.as_str(), next],
            )?;
            Ok(json!({ "timing": rule }))
        })
    }

    pub fn pause_schedule(&self, by: &Actor<'_>, id: &str, expected_version: i64) -> Result<(), StoreError> {
        self.turn_schedule(by, id, expected_version, "schedule.pause", |tx, stored| {
            if stored.state != ScheduleState::Active {
                return Err(StoreError::InvalidState);
            }
            tx.execute("UPDATE schedules SET state = 'paused', next_due_ms = NULL WHERE id = ?1", [id])?;
            Ok(json!({}))
        })
    }

    /// Saat yang lewat selama dijeda tidak disusulkan.
    pub fn resume_schedule(&self, by: &Actor<'_>, id: &str, expected_version: i64) -> Result<(), StoreError> {
        self.turn_schedule(by, id, expected_version, "schedule.resume", |tx, stored| {
            if stored.state != ScheduleState::Paused {
                return Err(StoreError::InvalidState);
            }
            let timing = Timing::parse(&stored.rule).ok_or(StoreError::NeverDue)?;
            tx.execute(
                "UPDATE schedules SET state = 'active', next_due_ms = ?2 WHERE id = ?1",
                params![id, stored.next(&timing, by.now_ms)?],
            )?;
            Ok(json!({}))
        })
    }

    /// Isinya dikosongkan. Riwayatnya tetap ada tanpa judul.
    pub fn remove_schedule(&self, by: &Actor<'_>, id: &str, expected_version: i64) -> Result<(), StoreError> {
        self.turn_schedule(by, id, expected_version, "schedule.remove", |tx, _| {
            tx.execute(
                "UPDATE schedules SET state = 'removed', title = '', work_json = '{}', next_due_ms = NULL WHERE id = ?1",
                [id],
            )?;
            Ok(json!({}))
        })
    }

    fn turn_schedule(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: i64,
        action: &str,
        body: impl FnOnce(&Connection, &Stored) -> Result<Value, StoreError>,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let stored = tx
            .query_row(
                "SELECT project_id, workflow_id, timing, state, version, \
                 (SELECT max(due_at_ms) FROM schedule_fires WHERE schedule_id = ?1) \
                 FROM schedules WHERE id = ?1 AND state <> 'removed'",
                [id],
                |row| {
                    Ok(Stored {
                        project_id: row.get(0)?,
                        workflow_id: row.get(1)?,
                        rule: row.get(2)?,
                        state: word(row, 3, ScheduleState::parse)?,
                        version: row.get(4)?,
                        last_due_ms: row.get(5)?,
                    })
                },
            )
            .optional()?
            .ok_or(StoreError::Missing)?;
        if stored.version != expected_version {
            return Err(StoreError::VersionConflict);
        }
        // Versinya naik lebih dulu, karena jadwal yang sudah dihapus tidak bisa diubah lagi.
        tx.execute(
            "UPDATE schedules SET version = version + 1, updated_at_ms = ?2 WHERE id = ?1",
            params![id, by.now_ms],
        )?;
        let details = body(&tx, &stored)?;
        self.allowed(&tx, by, action, ("schedule", id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Semua jadwal yang belum dihapus, dengan yang terakhir dibuatnya.
    pub fn schedules(&self) -> Result<Vec<Schedule>, StoreError> {
        self.read_schedules("1", [])
    }

    /// Yang waktunya sudah tiba dan dibuat orang yang sedang masuk. Jadwal orang lain menunggu orangnya.
    pub fn due_schedules(&self, principal_id: &str, now_ms: i64) -> Result<Vec<Schedule>, StoreError> {
        self.read_schedules(
            "s.state = 'active' AND s.next_due_ms <= ?1 AND s.created_by = ?2 \
             AND EXISTS (SELECT 1 FROM projects p WHERE p.id = s.project_id AND p.status = 'active')",
            params![now_ms, principal_id],
        )
    }

    fn read_schedules(
        &self,
        filter: &str,
        values: impl rusqlite::Params,
    ) -> Result<Vec<Schedule>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT s.id, s.project_id, s.created_by, s.title, s.workflow_id, s.work_json, s.timing, s.catches_up, \
             s.state, s.next_due_ms, s.version FROM schedules s WHERE s.state <> 'removed' AND {filter} \
             ORDER BY s.created_at_ms, s.id"
        ))?;
        let rows = statement.query_map(values, |row| {
            let (title, workflow, json): (String, Option<String>, String) =
                (row.get(3)?, row.get(4)?, row.get(5)?);
            Ok(Schedule {
                id: row.get(0)?,
                project_id: row.get(1)?,
                created_by: row.get(2)?,
                work: read(&title, workflow, &json).ok_or(rusqlite::Error::InvalidQuery)?,
                title,
                rule: row.get(6)?,
                catches_up: row.get(7)?,
                state: word(row, 8, ScheduleState::parse)?,
                next_due_ms: row.get(9)?,
                version: row.get(10)?,
                fires: Vec::new(),
            })
        })?;
        let mut schedules = rows.collect::<Result<Vec<_>, _>>()?;
        let mut statement = self.conn.prepare(
            "SELECT due_at_ms, decided_at_ms, outcome, code, earlier, workflow_run_id, task_id FROM schedule_fires \
             WHERE schedule_id = ?1 ORDER BY due_at_ms DESC LIMIT ?2",
        )?;
        for schedule in &mut schedules {
            let rows = statement.query_map(params![schedule.id, FIRES_SHOWN], fire_at)?;
            schedule.fires = rows.collect::<Result<_, _>>()?;
        }
        Ok(schedules)
    }

    /// Apakah yang dibuat jadwal ini sebelumnya masih menunggu orang.
    pub fn is_schedule_waiting(&self, schedule: &Schedule) -> Result<bool, StoreError> {
        if let Planned::Workflow { id, .. } = &schedule.work {
            let mine = "SELECT id FROM workflow_versions WHERE workflow_id = ?1";
            let filter = format!("workflow_version_id IN ({mine})");
            let unsure = format!(
                "SELECT 1 FROM workflow_runs WHERE status = 'needs_confirmation' AND workflow_version_id IN ({mine})"
            );
            return Ok(!unfinished(&self.conn, &filter, [id])?.is_empty()
                || self.conn.prepare(&unsure)?.exists([id])?);
        }
        let mut statement = self.conn.prepare(
            "SELECT 1 FROM schedule_fires f JOIN tasks t ON t.id = f.task_id \
             WHERE f.schedule_id = ?1 AND t.status NOT IN ('approved','archived')",
        )?;
        Ok(statement.exists([&schedule.id])?)
    }

    /// Memakai satu saat: yang dibuat, catatannya, dan saat berikutnya ditulis bersama-sama atau tidak sama sekali.
    /// `schedule` yang sudah berubah sejak dibaca ditolak.
    pub fn fire(
        &self,
        schedule: &Schedule,
        due: Due,
        deed: &Deed<'_>,
        now_ms: i64,
    ) -> Result<FireOutcome, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let is_same = tx
            .prepare(
                "SELECT 1 FROM schedules WHERE id = ?1 AND version = ?2 AND state = 'active' AND next_due_ms IS ?3",
            )?
            .exists(params![schedule.id, schedule.version, schedule.next_due_ms])?;
        if !is_same {
            return Err(StoreError::VersionConflict);
        }
        // Dibuat dengan wewenang pembuat jadwalnya, tetapi di audit pelakunya COSMUS.
        let by = Actor { principal_id: &schedule.created_by, session_id: "", now_ms };
        let make_task = || match &schedule.work {
            Planned::Task(task) => Ok((
                insert_task(&tx, &schedule.project_id, &task.draft(), "schedule.created", &by)?,
                &task.sources[..],
            )),
            Planned::Workflow { .. } => Err(StoreError::InvalidState),
        };
        let (outcome, code, flow, task) = match *deed {
            Deed::Flow { plan, epoch } => {
                let flow = self.insert_flow(&tx, &by, plan, epoch, Asker::Schedule)?;
                (FireOutcome::Proposed, None, Some(flow), None)
            }
            Deed::Task(how) => {
                let (id, sources) = make_task()?;
                self.start_by_itself(&tx, &by, (&id, 1), how, sources)?;
                (FireOutcome::Started, None, None, Some(id))
            }
            Deed::Draft(code) => (FireOutcome::Drafted, Some(code), None, Some(make_task()?.0)),
            Deed::Nothing(outcome, code) => (outcome, Some(code), None, None),
        };
        tx.execute(
            "INSERT INTO schedule_fires (schedule_id, due_at_ms, decided_at_ms, outcome, code, earlier, \
             workflow_run_id, task_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![schedule.id, due.at_ms, now_ms, outcome.as_str(), code, due.earlier, flow, task],
        )?;
        let state = if due.next_ms.is_some() { ScheduleState::Active } else { ScheduleState::Ended };
        tx.execute(
            "UPDATE schedules SET next_due_ms = ?2, state = ?3, updated_at_ms = ?4 WHERE id = ?1",
            params![schedule.id, due.next_ms, state.as_str(), now_ms],
        )?;
        let details = json!({
            "outcome": outcome.as_str(), "code": code, "due_at_ms": due.at_ms, "earlier": due.earlier,
            "run_id": flow, "task_id": task,
        });
        self.note(&tx, None, now_ms, "schedule.fire", ("schedule", &schedule.id), details)?;
        tx.commit()?;
        Ok(outcome)
    }

    /// Tugas siap yang prasyaratnya baru lengkap, milik orang yang sedang masuk. Yang pernah dijalankan tidak ikut.
    pub fn followers(&self, principal_id: &str) -> Result<Vec<Follower>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT t.id, t.template_key, t.version, t.starts_for FROM tasks t \
             JOIN projects p ON p.id = t.project_id AND p.status = 'active' \
             WHERE t.starts_for = ?1 AND t.status = 'ready' \
             AND NOT EXISTS (SELECT 1 FROM task_runs r WHERE r.task_id = t.id) \
             AND EXISTS (SELECT 1 FROM task_dependencies d WHERE d.task_id = t.id) \
             AND NOT EXISTS (SELECT 1 FROM task_dependencies d WHERE d.task_id = t.id AND NOT EXISTS ( \
               SELECT 1 FROM task_reviews rv WHERE rv.task_id = d.prerequisite_task_id AND rv.decision = 'approved')) \
             ORDER BY t.created_at_ms, t.id",
        )?;
        let rows = statement.query_map([principal_id], |row| {
            Ok(Follower {
                task_id: row.get(0)?,
                template: word(row, 1, Template::parse)?,
                version: row.get(2)?,
                principal_id: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Memulai satu tugas yang ditemukan [`Self::followers`].
    pub fn follow_task(&self, task: &Follower, how: &How<'_>, now_ms: i64) -> Result<String, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let by = Actor { principal_id: &task.principal_id, session_id: "", now_ms };
        let id = self.start_by_itself(&tx, &by, (&task.task_id, task.version), *how, &[])?;
        self.note(&tx, None, now_ms, "run.follow", ("run", &id), json!({ "task_id": task.task_id }))?;
        tx.commit()?;
        Ok(id)
    }

    /// Tidak menunggu orang, sehingga isinya tidak pernah boleh keluar dari perangkat.
    pub(crate) fn start_by_itself(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        (task_id, expected_version): (&str, i64),
        how: How<'_>,
        sources: &[Source],
    ) -> Result<String, StoreError> {
        if matches!(how, How::Cloud { .. }) {
            return Err(Denied::PresenceRequired.into());
        }
        let request = RunRequest { task_id, expected_version, how, sources, request_key: &new_id() };
        self.enqueue(tx, by, &request, None)
    }
}

struct Stored {
    project_id: String,
    workflow_id: Option<String>,
    rule: String,
    state: ScheduleState,
    version: i64,
    last_due_ms: Option<i64>,
}

impl Stored {
    /// Saat berikutnya, juga bila jamnya sudah mundur melewati saat yang terakhir dipakai.
    fn next(&self, timing: &Timing, now_ms: i64) -> Result<i64, StoreError> {
        let after = self.last_due_ms.map_or(now_ms, |last| last.max(now_ms));
        timing.next_after(after).ok_or(StoreError::NeverDue)
    }
}

/// Judul dan workflow sebuah jadwal, sesudah isinya diperiksa seperti saat ia dibuat orang.
fn check<'a>(tx: &Connection, new: &NewSchedule<'a>) -> Result<(String, Option<&'a str>), StoreError> {
    open_project(tx, new.project_id)?;
    match new.work {
        Planned::Workflow { id, values } => {
            if values.len() > VALUES || !values.iter().all(|value| is_note(value, NOTE_CHARS)) {
                return Err(StoreError::InvalidText);
            }
            let name: Option<String> = tx
                .query_row(
                    "SELECT title FROM automation_workflows WHERE id = ?1 AND project_id = ?2 AND state <> 'archived'",
                    [id, new.project_id],
                    |row| row.get(0),
                )
                .optional()?;
            Ok((name.ok_or(StoreError::Missing)?, Some(id)))
        }
        Planned::Task(task) => {
            let name = check_draft(&task.draft())?;
            check_sources(tx, new.project_id, &task.sources)?;
            Ok((name.to_owned(), None))
        }
    }
}

fn written(work: &Planned) -> String {
    match work {
        Planned::Workflow { values, .. } => json!({ "values": values }),
        Planned::Task(task) => {
            let sources: Vec<Value> =
                task.sources.iter().map(|part| json!([part.version_id, part.start, part.end])).collect();
            json!({
                "instructions": task.instructions, "agent_id": task.agent_id,
                "template": task.template.as_str(), "sources": sources,
            })
        }
    }
    .to_string()
}

fn read(title: &str, workflow: Option<String>, json: &str) -> Option<Planned> {
    let value: Value = serde_json::from_str(json).ok()?;
    if let Some(id) = workflow {
        let values = value["values"].as_array()?.iter().map(|value| value.as_str().map(str::to_owned));
        return Some(Planned::Workflow { id, values: values.collect::<Option<_>>()? });
    }
    let part = |part: &Value| {
        let place = |index: usize| usize::try_from(part[index].as_u64()?).ok();
        Some(Source { version_id: part[0].as_str()?.to_owned(), start: place(1)?, end: place(2)? })
    };
    Some(Planned::Task(PlannedTask {
        title: title.to_owned(),
        instructions: value["instructions"].as_str()?.to_owned(),
        agent_id: value["agent_id"].as_str().map(str::to_owned),
        template: Template::parse(value["template"].as_str()?)?,
        sources: value["sources"].as_array()?.iter().map(part).collect::<Option<_>>()?,
    }))
}

fn fire_at(row: &Row<'_>) -> rusqlite::Result<Fire> {
    Ok(Fire {
        due_at_ms: row.get(0)?,
        decided_at_ms: row.get(1)?,
        outcome: word(row, 2, FireOutcome::parse)?,
        code: row.get(3)?,
        earlier: row.get(4)?,
        flow_id: row.get(5)?,
        task_id: row.get(6)?,
    })
}
