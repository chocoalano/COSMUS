//! Agen kantor dan perannya. Peran hanya mengarahkan cara kerja model. Izin tetap diperiksa di gerbangnya
//! masing-masing, apa pun isi instruksinya.

use cosmus_domain::{
    is_readable, new_id,
    work::{RunStatus, TITLE_CHARS, TaskStatus, is_note},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::{Actor, StoreError, Workspace, work};

/// Kursi di denah kantor.
const SEATS: i64 = 30;
const ROLE_INSTRUCTION_CHARS: usize = 2_000;
/// Ruang agen baru bila belum ada rekan seperannya.
const FIRST_ROOM: &str = "hall";

/// Agen yang disertakan saat workspace dibuat.
#[derive(Debug)]
pub struct NewAgent {
    pub name: &'static str,
    pub role_key: &'static str,
    pub home_room: &'static str,
    pub sprite: &'static str,
}

/// Peran yang disertakan COSMUS.
#[derive(Debug)]
pub struct NewRole {
    pub key: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub instructions: &'static str,
}

/// Agen yang belum dikeluarkan dari kantor.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Agent {
    pub id: String,
    pub name: String,
    pub role_key: String,
    pub role_name: String,
    pub home_room: String,
    pub sprite: String,
    /// Agen nonaktif tidak menerima tugas dan run baru.
    pub is_active: bool,
    pub version: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentRole {
    pub key: String,
    pub name: String,
    pub description: String,
    pub instructions: String,
    pub version: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct AgentDraft<'a> {
    pub name: &'a str,
    pub role_key: &'a str,
    pub sprite: &'a str,
}

#[derive(Debug, Clone, Copy)]
pub struct RoleDraft<'a> {
    pub name: &'a str,
    pub description: &'a str,
    pub instructions: &'a str,
}

/// Penerima tugas yang belum selesai dari agen yang dikeluarkan.
#[derive(Debug, Clone, Copy)]
pub enum HandOver<'a> {
    To(&'a str),
    Unassigned,
}

/// Yang terdampak bila seorang agen dinonaktifkan atau dikeluarkan.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AgentLoad {
    /// Belum disetujui dan belum diarsipkan.
    pub open_tasks: i64,
    /// Antre atau sedang berjalan.
    pub live_runs: i64,
    pub all_runs: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CrewError {
    #[error("agennya sedang nonaktif")]
    Inactive,
    #[error("agennya masih punya run yang antre atau berjalan")]
    Busy,
    #[error("perannya masih dipakai agen lain")]
    RoleInUse,
    #[error("nama peran itu sudah ada")]
    RoleNameTaken,
    #[error("semua kursi kantor sudah terisi")]
    OfficeFull,
}

impl Workspace {
    /// Melengkapi peran bawaan. Peran yang sudah diubah atau diarsipkan tidak disentuh.
    pub fn ensure_roles(&self, roles: &[NewRole], now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        for role in roles {
            tx.execute(
                "INSERT INTO agent_roles (role_key, display_name, description, work_instructions, created_at_ms, \
                 updated_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?5) ON CONFLICT DO NOTHING",
                params![role.key, role.name, role.description, role.instructions, now_ms],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Mengisi kantor yang masih kosong. Agen yang sudah diubah, dinonaktifkan, atau dikeluarkan tidak disentuh.
    pub fn ensure_office(&self, crew: &[NewAgent], now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO workspace_preferences (slot, updated_at_ms) VALUES (1, ?1) ON CONFLICT DO NOTHING",
            [now_ms],
        )?;
        if !tx.prepare("SELECT 1 FROM agents")?.exists([])? {
            for agent in crew {
                tx.execute(
                    "INSERT INTO agents (id, display_name, role_key, home_room_id, sprite_id) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![new_id(), agent.name, agent.role_key, agent.home_room, agent.sprite],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Menurut urutan pendaftarannya, termasuk yang nonaktif.
    pub fn agents(&self) -> Result<Vec<Agent>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT a.id, a.display_name, a.role_key, coalesce(r.display_name, a.role_key), a.home_room_id, \
             a.sprite_id, a.active, a.version FROM agents a LEFT JOIN agent_roles r ON r.role_key = a.role_key \
             WHERE a.archived_at_ms IS NULL ORDER BY a.rowid",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(Agent {
                id: row.get(0)?,
                name: row.get(1)?,
                role_key: row.get(2)?,
                role_name: row.get(3)?,
                home_room: row.get(4)?,
                sprite: row.get(5)?,
                is_active: row.get(6)?,
                version: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Peran yang bisa dipilih, menurut abjad.
    pub fn roles(&self) -> Result<Vec<AgentRole>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT role_key, display_name, description, work_instructions, version FROM agent_roles \
             WHERE archived_at_ms IS NULL ORDER BY display_name COLLATE NOCASE",
        )?;
        let rows = statement.query_map([], |row| {
            Ok(AgentRole {
                key: row.get(0)?,
                name: row.get(1)?,
                description: row.get(2)?,
                instructions: row.get(3)?,
                version: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn agent_load(&self, id: &str) -> Result<AgentLoad, StoreError> {
        load_of(&self.conn, id)
    }

    pub fn create_role(
        &self,
        by: &Actor<'_>,
        draft: &RoleDraft<'_>,
        request_key: &str,
    ) -> Result<String, StoreError> {
        let name = check_role(draft)?;
        let payload = [name, draft.description, draft.instructions];
        let tx = self.conn.unchecked_transaction()?;
        let key = self.once(&tx, by, "role.create", request_key, &payload, || {
            name_is_free(&tx, name, None)?;
            let key = new_id();
            tx.execute(
                "INSERT INTO agent_roles (role_key, display_name, description, work_instructions, created_at_ms, \
                 updated_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
                params![key, name, draft.description.trim(), draft.instructions.trim(), by.now_ms],
            )?;
            self.allowed(&tx, by, "role.create", ("role", &key), json!({}))?;
            Ok(key)
        })?;
        tx.commit()?;
        Ok(key)
    }

    /// Berlaku untuk run berikutnya. Run yang sudah diminta memakai salinan instruksi saat diminta.
    pub fn update_role(
        &self,
        by: &Actor<'_>,
        key: &str,
        expected_version: i64,
        draft: &RoleDraft<'_>,
    ) -> Result<(), StoreError> {
        let name = check_role(draft)?;
        let tx = self.conn.unchecked_transaction()?;
        role_at(&tx, key, expected_version)?;
        name_is_free(&tx, name, Some(key))?;
        tx.execute(
            "UPDATE agent_roles SET display_name = ?2, description = ?3, work_instructions = ?4, \
             version = version + 1, updated_at_ms = ?5 WHERE role_key = ?1",
            params![key, name, draft.description.trim(), draft.instructions.trim(), by.now_ms],
        )?;
        let details = json!({ "version": expected_version + 1 });
        self.allowed(&tx, by, "role.update", ("role", key), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Hanya untuk peran yang tidak lagi dipakai, supaya tidak ada agen yang kehilangan arahannya.
    pub fn archive_role(&self, by: &Actor<'_>, key: &str, expected_version: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        role_at(&tx, key, expected_version)?;
        let used = "SELECT 1 FROM agents WHERE role_key = ?1 AND archived_at_ms IS NULL";
        if tx.prepare(used)?.exists([key])? {
            return Err(CrewError::RoleInUse.into());
        }
        tx.execute(
            "UPDATE agent_roles SET archived_at_ms = ?2, version = version + 1, updated_at_ms = ?2 WHERE role_key = ?1",
            params![key, by.now_ms],
        )?;
        self.allowed(&tx, by, "role.archive", ("role", key), json!({}))?;
        tx.commit()?;
        Ok(())
    }

    pub fn create_agent(
        &self,
        by: &Actor<'_>,
        draft: &AgentDraft<'_>,
        request_key: &str,
    ) -> Result<String, StoreError> {
        let name = work::title(draft.name)?;
        let payload = [name, draft.role_key, draft.sprite];
        let tx = self.conn.unchecked_transaction()?;
        let id = self.once(&tx, by, "agent.create", request_key, &payload, || {
            check_agent(&tx, draft)?;
            let present = "SELECT count(*) FROM agents WHERE archived_at_ms IS NULL";
            if tx.query_row(present, [], |row| row.get::<_, i64>(0))? >= SEATS {
                return Err(CrewError::OfficeFull.into());
            }
            let id = new_id();
            tx.execute(
                "INSERT INTO agents (id, display_name, role_key, home_room_id, sprite_id) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, name, draft.role_key, room_for(&tx, draft.role_key)?, draft.sprite],
            )?;
            let details = json!({ "role": draft.role_key });
            self.note(&tx, Some(by), by.now_ms, "agent.create", ("agent", &id), details)?;
            Ok(id)
        })?;
        tx.commit()?;
        Ok(id)
    }

    /// Tugas, run, dan XP tetap milik agen ini, karena ID-nya tidak berubah.
    pub fn update_agent(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: i64,
        draft: &AgentDraft<'_>,
    ) -> Result<(), StoreError> {
        let name = work::title(draft.name)?;
        let tx = self.conn.unchecked_transaction()?;
        let old = agent_at(&tx, id, expected_version)?;
        check_agent(&tx, draft)?;
        let room =
            if old.role_key == draft.role_key { old.home_room } else { room_for(&tx, draft.role_key)? };
        tx.execute(
            "UPDATE agents SET display_name = ?2, role_key = ?3, home_room_id = ?4, sprite_id = ?5, \
             version = version + 1 WHERE id = ?1",
            params![id, name, draft.role_key, room, draft.sprite],
        )?;
        let details = json!({ "version": expected_version + 1, "role": draft.role_key });
        self.allowed(&tx, by, "agent.update", ("agent", id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Run yang sudah antre atau berjalan tetap diselesaikan. Yang ditolak hanya tugas dan run baru.
    pub fn set_agent_active(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: i64,
        is_active: bool,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        if agent_at(&tx, id, expected_version)?.is_active == is_active {
            return Err(StoreError::InvalidState);
        }
        tx.execute(
            "UPDATE agents SET active = ?2, version = version + 1 WHERE id = ?1",
            params![id, is_active],
        )?;
        let action = if is_active { "agent.resume" } else { "agent.pause" };
        self.note(&tx, Some(by), by.now_ms, action, ("agent", id), json!({}))?;
        tx.commit()?;
        Ok(())
    }

    /// Mengeluarkan agen dari kantor dan menyerahkan tugasnya yang belum selesai. Riwayatnya tidak berubah.
    pub fn dismiss_agent(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: i64,
        tasks: HandOver<'_>,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        agent_at(&tx, id, expected_version)?;
        let load = load_of(&tx, id)?;
        if load.live_runs > 0 {
            return Err(CrewError::Busy.into());
        }
        let heir = match tasks {
            HandOver::To(heir) if heir == id => return Err(StoreError::InvalidState),
            HandOver::To(heir) => {
                work::check_agent(&tx, Some(heir))?;
                Some(heir)
            }
            HandOver::Unassigned => None,
        };
        hand_over(&tx, id, heir, by.now_ms)?;
        tx.execute(
            "UPDATE agents SET active = 0, archived_at_ms = ?2, version = version + 1 WHERE id = ?1",
            params![id, by.now_ms],
        )?;
        let details = json!({ "tasks": load.open_tasks, "to": heir });
        self.note(&tx, Some(by), by.now_ms, "agent.dismiss", ("agent", id), details)?;
        tx.commit()?;
        Ok(())
    }
}

struct StoredAgent {
    role_key: String,
    home_room: String,
    is_active: bool,
}

fn agent_at(tx: &Connection, id: &str, expected_version: i64) -> Result<StoredAgent, StoreError> {
    let (agent, version): (StoredAgent, i64) = tx
        .query_row(
            "SELECT role_key, home_room_id, active, version FROM agents WHERE id = ?1 AND archived_at_ms IS NULL",
            [id],
            |row| {
                let agent =
                    StoredAgent { role_key: row.get(0)?, home_room: row.get(1)?, is_active: row.get(2)? };
                Ok((agent, row.get(3)?))
            },
        )
        .optional()?
        .ok_or(StoreError::Missing)?;
    if version == expected_version { Ok(agent) } else { Err(StoreError::VersionConflict) }
}

fn role_at(tx: &Connection, key: &str, expected_version: i64) -> Result<(), StoreError> {
    let version: i64 = tx
        .query_row(
            "SELECT version FROM agent_roles WHERE role_key = ?1 AND archived_at_ms IS NULL",
            [key],
            |row| row.get(0),
        )
        .optional()?
        .ok_or(StoreError::Missing)?;
    if version == expected_version { Ok(()) } else { Err(StoreError::VersionConflict) }
}

fn check_agent(tx: &Connection, draft: &AgentDraft<'_>) -> Result<(), StoreError> {
    if !is_readable(draft.sprite, TITLE_CHARS) {
        return Err(StoreError::InvalidText);
    }
    let known = "SELECT 1 FROM agent_roles WHERE role_key = ?1 AND archived_at_ms IS NULL";
    if tx.prepare(known)?.exists([draft.role_key])? { Ok(()) } else { Err(StoreError::Missing) }
}

fn check_role<'a>(draft: &RoleDraft<'a>) -> Result<&'a str, StoreError> {
    if !is_note(draft.description, TITLE_CHARS) || !is_note(draft.instructions, ROLE_INSTRUCTION_CHARS) {
        return Err(StoreError::InvalidText);
    }
    work::title(draft.name)
}

/// Dibandingkan di sini, karena NOCASE di SQLite hanya mengenal huruf ASCII.
fn name_is_free(tx: &Connection, name: &str, except: Option<&str>) -> Result<(), StoreError> {
    let mut statement =
        tx.prepare("SELECT role_key, display_name FROM agent_roles WHERE archived_at_ms IS NULL")?;
    let rows = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
    for row in rows {
        let (key, taken) = row?;
        if taken.to_lowercase() == name.to_lowercase() && Some(key.as_str()) != except {
            return Err(CrewError::RoleNameTaken.into());
        }
    }
    Ok(())
}

/// Ruang rekan seperannya.
fn room_for(tx: &Connection, role_key: &str) -> Result<String, StoreError> {
    let sql = "SELECT home_room_id FROM agents WHERE role_key = ?1 ORDER BY archived_at_ms IS NOT NULL, rowid LIMIT 1";
    let room = tx.query_row(sql, [role_key], |row| row.get(0)).optional()?;
    Ok(room.unwrap_or_else(|| FIRST_ROOM.to_owned()))
}

fn load_of(conn: &Connection, id: &str) -> Result<AgentLoad, StoreError> {
    let sql = "SELECT (SELECT count(*) FROM tasks WHERE agent_id = ?1 AND status NOT IN ('approved', 'archived')), \
               (SELECT count(*) FROM task_runs WHERE agent_id = ?1 AND status IN (?2, ?3)), \
               (SELECT count(*) FROM task_runs WHERE agent_id = ?1)";
    let live = [RunStatus::Queued.as_str(), RunStatus::Running.as_str()];
    Ok(conn.query_row(sql, [id, live[0], live[1]], |row| {
        Ok(AgentLoad { open_tasks: row.get(0)?, live_runs: row.get(1)?, all_runs: row.get(2)? })
    })?)
}

/// Tugas yang sudah siap kembali menjadi draf bila tidak ada penerimanya.
fn hand_over(tx: &Connection, from: &str, to: Option<&str>, now_ms: i64) -> Result<(), StoreError> {
    let ready: Vec<String> = tx
        .prepare("SELECT id FROM tasks WHERE agent_id = ?1 AND status = ?2")?
        .query_map([from, TaskStatus::Ready.as_str()], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    tx.execute(
        "UPDATE tasks SET agent_id = ?2, version = version + 1, updated_at_ms = ?3 \
         WHERE agent_id = ?1 AND status NOT IN ('approved', 'archived')",
        params![from, to, now_ms],
    )?;
    if to.is_none() {
        for task in ready {
            work::move_task(tx, &task, TaskStatus::Ready, TaskStatus::Draft, "agent.left", now_ms)?;
        }
    }
    Ok(())
}
