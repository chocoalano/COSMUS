//! Rute workspace di registry. Pembuatannya bisa terhenti di langkah mana pun dan dilanjutkan.

use cosmus_domain::{is_readable, new_id, slug};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::{Binding, Outcome, Principal, Registry, StoreError, Workspace, hex_digest};

const TITLE_CHARS: usize = 160;
const CREATE: &str = "workspace.create";

pub struct NewWorkspace<'a> {
    pub owner: &'a Principal,
    pub session_id: &'a str,
    pub tenant_id: &'a str,
    pub title: &'a str,
    /// Permintaan yang sama dengan kunci yang sama menghasilkan workspace yang sama.
    pub request_key: &'a str,
    pub now_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub id: String,
    pub slug: String,
    pub title: String,
    pub tenant_id: String,
    pub tenant_name: String,
    /// `false` bila pembuatannya terhenti dan perlu dilanjutkan.
    pub is_ready: bool,
    /// `false` bila organisasi mencabut akses. Datanya tetap ada.
    pub has_access: bool,
}

impl Registry {
    /// Mencatat workspace baru sebagai `provisioning` dan mengembalikan ID-nya. File dibuat sesudahnya.
    pub fn plan_workspace(&self, new: &NewWorkspace<'_>) -> Result<String, StoreError> {
        let title = new.title.trim();
        if !is_readable(title, TITLE_CHARS) {
            return Err(StoreError::InvalidTitle);
        }
        let (owner, issuer) = (new.owner.id.as_str(), new.owner.issuer.as_str());
        let digest = hex_digest(&format!("{}\n{title}", new.tenant_id));
        let tx = self.conn.unchecked_transaction()?;

        let known: Option<(String, String)> = tx
            .query_row(
                "SELECT payload_digest, workspace_id FROM registry_request_keys \
                 WHERE principal_id = ?1 AND operation = ?2 AND request_key = ?3",
                params![owner, CREATE, new.request_key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        if let Some((known_digest, id)) = known {
            return if known_digest == digest { Ok(id) } else { Err(StoreError::RequestConflict) };
        }
        if !has_access(&tx, owner, issuer, new.tenant_id)? {
            return Err(StoreError::TenantAccessLost);
        }

        let id = new_id();
        tx.execute(
            "INSERT INTO workspaces (id, issuer, tenant_id, slug, title, dek_ref, status, created_at_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'provisioning', ?7)",
            params![
                id,
                issuer,
                new.tenant_id,
                free_slug(&tx, issuer, new.tenant_id, title)?,
                title,
                crate::dek_name(&id),
                new.now_ms
            ],
        )?;
        tx.execute(
            "INSERT INTO workspace_access (workspace_id, issuer, tenant_id, principal_id, created_at_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, issuer, new.tenant_id, owner, new.now_ms],
        )?;
        tx.execute(
            "INSERT INTO registry_request_keys (principal_id, operation, request_key, payload_digest, workspace_id, \
             created_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![owner, CREATE, new.request_key, digest, id, new.now_ms],
        )?;
        let details = json!({ "workspace_id": id, "tenant_id": new.tenant_id });
        self.record(&tx, Some(owner), Some(new.session_id), CREATE, Outcome::Allowed, details, new.now_ms)?;
        tx.commit()?;
        Ok(id)
    }

    /// Menandai workspace siap setelah file, ikatan, dan pemiliknya tertulis.
    pub fn activate_workspace(&self, workspace_id: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE workspaces SET status = 'active' WHERE id = ?1 AND status = 'provisioning'",
            [workspace_id],
        )?;
        Ok(())
    }

    /// Workspace yang punya rute untuk akun ini. Workspace akun lain tidak ikut disebut.
    pub fn workspaces(&self, principal_id: &str) -> Result<Vec<WorkspaceEntry>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT w.id, w.slug, w.title, w.tenant_id, coalesce(t.display_name, w.tenant_id), \
             w.status = 'active', g.state = 'active' \
             FROM workspace_access a \
             JOIN workspaces w ON w.id = a.workspace_id \
             JOIN tenants t ON t.issuer = w.issuer AND t.tenant_id = w.tenant_id \
             JOIN tenant_grants g ON g.principal_id = a.principal_id AND g.issuer = a.issuer AND g.tenant_id = a.tenant_id \
             WHERE a.principal_id = ?1 AND w.status <> 'archived' ORDER BY w.created_at_ms, w.id",
        )?;
        let rows = statement.query_map([principal_id], |row| {
            Ok(WorkspaceEntry {
                id: row.get(0)?,
                slug: row.get(1)?,
                title: row.get(2)?,
                tenant_id: row.get(3)?,
                tenant_name: row.get(4)?,
                is_ready: row.get(5)?,
                has_access: row.get(6)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Ikatan untuk membuka workspace. Milik akun lain tampak sama seperti tidak ada.
    pub fn workspace_binding(&self, principal_id: &str, workspace_id: &str) -> Result<Binding, StoreError> {
        let binding = self
            .conn
            .query_row(
                "SELECT w.id, w.issuer, w.tenant_id FROM workspace_access a \
                 JOIN workspaces w ON w.id = a.workspace_id \
                 WHERE a.principal_id = ?1 AND a.workspace_id = ?2 AND w.status <> 'archived'",
                [principal_id, workspace_id],
                |row| Ok(Binding { workspace_id: row.get(0)?, issuer: row.get(1)?, tenant_id: row.get(2)? }),
            )
            .optional()?
            .ok_or(StoreError::Missing)?;
        if has_access(&self.conn, principal_id, &binding.issuer, &binding.tenant_id)? {
            Ok(binding)
        } else {
            Err(StoreError::TenantAccessLost)
        }
    }
}

impl Workspace {
    /// Menulis pemilik pertama. Anggota yang sudah ada tidak diubah.
    pub fn ensure_owner(&self, owner: &Principal, now_ms: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO workspace_members (principal_id, issuer, subject, display_name, role, active, updated_at_ms) \
             VALUES (?1, ?2, ?3, ?4, 'owner', 1, ?5) ON CONFLICT DO NOTHING",
            params![owner.id, owner.issuer, owner.subject, owner.name, now_ms],
        )?;
        Ok(())
    }

    /// Role anggota yang masih aktif di dalam workspace ini.
    pub fn role_of(&self, principal_id: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT role FROM workspace_members WHERE principal_id = ?1 AND active = 1",
                [principal_id],
                |row| row.get(0),
            )
            .optional()?)
    }
}

pub(crate) fn has_access(
    conn: &Connection,
    principal: &str,
    issuer: &str,
    tenant: &str,
) -> Result<bool, StoreError> {
    Ok(conn
        .prepare(
            "SELECT 1 FROM tenant_grants WHERE principal_id = ?1 AND issuer = ?2 AND tenant_id = ?3 AND state = 'active'",
        )?
        .exists([principal, issuer, tenant])?)
}

pub(crate) fn free_slug(
    conn: &Connection,
    issuer: &str,
    tenant: &str,
    title: &str,
) -> Result<String, StoreError> {
    let base = slug(title);
    let mut taken =
        conn.prepare("SELECT 1 FROM workspaces WHERE issuer = ?1 AND tenant_id = ?2 AND slug = ?3")?;
    let mut candidate = base.clone();
    let mut number = 2;
    while taken.exists([issuer, tenant, &candidate])? {
        candidate = format!("{base}-{number}");
        number += 1;
    }
    Ok(candidate)
}
