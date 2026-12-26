//! Akun SSO, organisasi, dan sesi di registry. Aturannya ada di `docs/08-sso-integration.md`.

use cosmus_domain::{RefreshState, SessionState, Tenant, Verification, principal_id};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::json;

use crate::{
    Registry, StoreError,
    events::{self, Event, Outcome},
};

/// Alasan berhenti yang bukan keputusan orang. Usulan yang belum disetujui melewatinya.
const PAUSES: [&str; 2] = ["app_locked", "app_started"];

const LIVE: &str = "state IN ('online','offline_grace')";

/// Hasil login yang sudah lolos semua pemeriksaan. Tokennya sudah lebih dulu berada di vault.
pub struct SignIn<'a> {
    pub session_id: &'a str,
    /// Nama entri vault, bukan tokennya.
    pub refresh_ref: &'a str,
    pub issuer: &'a str,
    pub subject: &'a str,
    pub name: Option<&'a str>,
    pub email: Option<&'a str>,
    pub tenants: &'a [Tenant],
    pub auth_time_s: i64,
    pub now_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    pub id: String,
    pub issuer: String,
    pub subject: String,
    pub name: String,
    pub email: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredSession {
    pub id: String,
    pub principal: Principal,
    pub state: SessionState,
    pub reason: Option<String>,
    pub refresh: RefreshState,
    pub refresh_ref: Option<String>,
    pub verification: Verification,
}

impl Registry {
    /// Menulis akun, organisasi, dan sesi baru sekaligus. Sesi yang masih hidup ditutup.
    pub fn sign_in(&self, new: &SignIn<'_>) -> Result<(), StoreError> {
        let account = principal_id(new.issuer, new.subject);
        let tx = self.conn.unchecked_transaction()?;
        if let Some(old) = current(&tx)?.filter(|old| old.state.is_live()) {
            self.close(&tx, &old, SessionState::SignedOut, "replaced", new.now_ms)?;
        }
        tx.execute(
            "INSERT INTO principals (id, issuer, subject, display_name, email_cached, created_at_ms, updated_at_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6) \
             ON CONFLICT (id) DO UPDATE SET display_name = excluded.display_name, \
             email_cached = excluded.email_cached, updated_at_ms = excluded.updated_at_ms",
            params![account, new.issuer, new.subject, new.name.unwrap_or(new.subject), new.email, new.now_ms],
        )?;
        write_tenants(&tx, &account, new.issuer, new.tenants, new.now_ms)?;
        let v = Verification::at(new.now_ms);
        tx.execute(
            "INSERT INTO sso_sessions (id, principal_id, state, refresh_ref, refresh_state, auth_time_s, \
             signed_in_at_ms, last_verified_at_ms, grace_expires_at_ms, clock_high_water_ms) \
             VALUES (?1, ?2, 'online', ?3, 'ready', ?4, ?5, ?5, ?6, ?7)",
            params![
                new.session_id,
                account,
                new.refresh_ref,
                new.auth_time_s,
                v.last_verified_at_ms,
                v.grace_expires_at_ms,
                v.clock_high_water_ms
            ],
        )?;
        self.record(
            &tx,
            Some(&account),
            Some(new.session_id),
            "session.sign_in",
            Outcome::Allowed,
            json!({}),
            new.now_ms,
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Akun ini pernah masuk di perangkat ini. Yang tidak bisa dibaca dianggap pernah.
    pub fn knows_account(&self, principal_id: &str) -> bool {
        let known = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM principals WHERE id = ?1)",
            [principal_id],
            |row| row.get(0),
        );
        known.unwrap_or(true)
    }

    /// Sesi terakhir di perangkat ini, hidup atau sudah ditutup.
    pub fn current_session(&self) -> Result<Option<StoredSession>, StoreError> {
        current(&self.conn)
    }

    /// ESAS membenarkan sesi ini. Organisasi yang tidak lagi disebut kehilangan aksesnya.
    pub fn verified(&self, session_id: &str, tenants: &[Tenant], now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let v = Verification::at(now_ms);
        let changed = tx.execute(
            &format!(
                "UPDATE sso_sessions SET state = 'online', last_verified_at_ms = ?2, grace_expires_at_ms = ?3, \
                 clock_high_water_ms = ?4 WHERE id = ?1 AND {LIVE}"
            ),
            params![session_id, v.last_verified_at_ms, v.grace_expires_at_ms, v.clock_high_water_ms],
        )?;
        one(changed)?;
        let session = current(&tx)?.ok_or(StoreError::SessionClosed)?;
        let change = write_tenants(&tx, &session.principal.id, &session.principal.issuer, tenants, now_ms)?;
        if !change.is_empty() {
            let details = json!({ "gained": change.gained, "lost": change.lost });
            let account = Some(session.principal.id.as_str());
            self.record(
                &tx,
                account,
                Some(session_id),
                "session.tenants_changed",
                Outcome::Allowed,
                details,
                now_ms,
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    /// ESAS tidak memberi keputusan. Batas masa tenggang tidak bergeser.
    pub fn unverified(&self, session_id: &str, now_ms: i64) -> Result<(), StoreError> {
        one(self.conn.execute(
            &format!(
                "UPDATE sso_sessions SET state = 'offline_grace', \
                 clock_high_water_ms = max(clock_high_water_ms, ?2) WHERE id = ?1 AND {LIVE}"
            ),
            params![session_id, now_ms],
        )?)
    }

    pub fn close_session(
        &self,
        session_id: &str,
        state: SessionState,
        reason: &str,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let session = current(&tx)?
            .filter(|session| session.id == session_id && session.state.is_live())
            .ok_or(StoreError::SessionClosed)?;
        self.close(&tx, &session, state, reason, now_ms)?;
        tx.commit()?;
        Ok(())
    }

    fn close(
        &self,
        tx: &Connection,
        session: &StoredSession,
        state: SessionState,
        reason: &str,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        // Token yang ditolak ESAS atau mungkin sudah terpakai tidak dikirim lagi untuk apa pun.
        let refresh = match (state, session.refresh) {
            (SessionState::Revoked, _) => RefreshState::None,
            (_, RefreshState::Ready) => RefreshState::Ready,
            (_, RefreshState::InFlight | RefreshState::Lost) => RefreshState::Lost,
            (_, RefreshState::None) => RefreshState::None,
        };
        tx.execute(
            "UPDATE sso_sessions SET state = ?2, state_reason = ?3, refresh_state = ?4, \
             refresh_ref = CASE ?4 WHEN 'ready' THEN refresh_ref END WHERE id = ?1",
            params![session.id, state.as_str(), reason, refresh.as_str()],
        )?;
        let outcome = if state == SessionState::SignedOut { Outcome::Allowed } else { Outcome::Denied };
        let details = json!({ "state": state.as_str(), "reason": reason });
        let account = Some(session.principal.id.as_str());
        self.record(tx, account, Some(&session.id), "session.closed", outcome, details, now_ms)
    }

    /// `Lost` dan `None` juga melepas rujukan ke vault.
    pub fn set_refresh(&self, session_id: &str, refresh: RefreshState) -> Result<(), StoreError> {
        one(self.conn.execute(
            &format!(
                "UPDATE sso_sessions SET refresh_state = ?2, \
                 refresh_ref = CASE WHEN ?2 IN ('ready','in_flight') THEN refresh_ref END WHERE id = ?1 AND {LIVE}"
            ),
            params![session_id, refresh.as_str()],
        )?)
    }

    /// Sesi yang sudah ditutup tetapi tokennya belum dicabut di ESAS, sebagai `(sesi, entri vault)`.
    pub fn pending_revocations(&self) -> Result<Vec<(String, String)>, StoreError> {
        let mut statement = self.conn.prepare(&format!(
            "SELECT id, refresh_ref FROM sso_sessions WHERE refresh_ref IS NOT NULL AND NOT ({LIVE}) ORDER BY rowid"
        ))?;
        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Token sesi yang sudah ditutup selesai dicabut dan entri vaultnya dihapus.
    pub fn forget_refresh(&self, session_id: &str) -> Result<(), StoreError> {
        one(self.conn.execute(
            &format!("UPDATE sso_sessions SET refresh_state = 'none', refresh_ref = NULL WHERE id = ?1 AND NOT ({LIVE})"),
            [session_id],
        )?)
    }

    /// Organisasi yang memberi akun ini akses menurut verifikasi terakhir.
    pub fn tenants_of(&self, principal_id: &str) -> Result<Vec<Tenant>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT t.tenant_id, t.slug, t.display_name, g.app_role, g.permissions_json FROM tenant_grants g \
             JOIN tenants t ON t.issuer = g.issuer AND t.tenant_id = g.tenant_id \
             WHERE g.principal_id = ?1 AND g.state = 'active' ORDER BY t.display_name, t.tenant_id",
        )?;
        let rows = statement.query_map([principal_id], |row| {
            let id: String = row.get(0)?;
            let permissions: String = row.get(4)?;
            Ok(Tenant {
                slug: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
                name: row.get::<_, Option<String>>(2)?.unwrap_or_else(|| id.clone()),
                is_admin: row.get::<_, String>(3)? == "admin",
                permissions: serde_json::from_str(&permissions).unwrap_or_default(),
                id,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Apakah otomasi dihentikan, dan epoch-nya. Perangkat baru dimulai dalam keadaan berhenti. Penghentian yang
    /// belum bisa ditulis tetap berlaku.
    pub fn automation_stop(&self) -> Result<(bool, i64), StoreError> {
        let row = self
            .conn
            .query_row("SELECT engaged, epoch FROM automation_kill_switch", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        let (is_engaged, epoch) = row.unwrap_or((true, 1));
        Ok((is_engaged || self.unwritten_stop.get(), epoch))
    }

    /// Apakah orang yang menghentikannya, dan epoch terakhir yang mengakhiri semua run. Selain itu, penghentian hanya
    /// mencabut persetujuan: usulan yang belum disetujui tetap menunggu.
    pub fn automation_call(&self) -> Result<(bool, i64), StoreError> {
        let row = self
            .conn
            .query_row("SELECT is_called, called_epoch FROM automation_kill_switch", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .optional()?;
        let (is_called, epoch) = row.unwrap_or((false, 1));
        Ok((is_called || self.unwritten_stop.get(), epoch))
    }

    /// Menghentikan otomasi dan menaikkan epoch, sehingga semua persetujuan lama hangus.
    pub fn stop_automation(&self, reason: &str, now_ms: i64) -> Result<(), StoreError> {
        self.unwritten_stop.set(true);
        let is_call = !PAUSES.contains(&reason);
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO automation_kill_switch (slot, engaged, epoch, changed_at_ms) VALUES (1, 1, 1, ?1)",
            [now_ms],
        )?;
        let was_engaged: bool =
            tx.query_row("SELECT engaged FROM automation_kill_switch", [], |row| row.get(0))?;
        let epoch: i64 = tx.query_row(
            "UPDATE automation_kill_switch SET engaged = 1, epoch = epoch + 1, changed_by = NULL, reason = ?1, \
             changed_at_ms = ?2, is_called = max(is_called, ?3), \
             called_epoch = CASE WHEN ?3 THEN epoch + 1 ELSE called_epoch END RETURNING epoch",
            params![reason, now_ms, is_call],
            |row| row.get(0),
        )?;
        if !was_engaged || reason == "user" {
            let details = json!({ "reason": reason, "epoch": epoch });
            self.record(&tx, None, None, "automation.stopped", Outcome::Allowed, details, now_ms)?;
        }
        tx.commit()?;
        self.unwritten_stop.set(false);
        Ok(())
    }

    /// Melepas penghentian. Epoch ikut naik, sehingga persetujuan lama tetap hangus. `method` adalah cara
    /// kehadirannya dibuktikan.
    pub fn release_automation(
        &self,
        session: &StoredSession,
        method: &str,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        if self.unwritten_stop.get() {
            self.stop_automation("retried", now_ms)?;
        }
        let tx = self.conn.unchecked_transaction()?;
        let is_live = current(&tx)?.is_some_and(|now| now.id == session.id && now.state.is_live());
        if !is_live {
            return Err(StoreError::SessionClosed);
        }
        tx.execute(
            "INSERT OR IGNORE INTO automation_kill_switch (slot, engaged, epoch, changed_at_ms) VALUES (1, 1, 1, ?1)",
            [now_ms],
        )?;
        let epoch: Option<i64> = tx
            .query_row(
                "UPDATE automation_kill_switch SET engaged = 0, epoch = epoch + 1, changed_by = ?1, reason = NULL, \
                 changed_at_ms = ?2, is_called = 0 WHERE engaged = 1 RETURNING epoch",
                params![session.principal.id, now_ms],
                |row| row.get(0),
            )
            .optional()?;
        let epoch = epoch.ok_or(StoreError::InvalidState)?;
        let details = json!({ "epoch": epoch, "method": method });
        let (account, id) = (Some(session.principal.id.as_str()), Some(session.id.as_str()));
        self.record(&tx, account, id, "automation.released", Outcome::Allowed, details, now_ms)?;
        tx.commit()?;
        Ok(())
    }

    /// Mencatat peristiwa yang tidak mengubah baris lain, misalnya kunci aplikasi dibuka.
    pub fn record_event(
        &self,
        session: &StoredSession,
        action: &str,
        outcome: Outcome,
        details: serde_json::Value,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        self.record(&tx, Some(&session.principal.id), Some(&session.id), action, outcome, details, now_ms)?;
        tx.commit()?;
        Ok(())
    }

    /// Melanjutkan dengan registry yang lebih lama. Sesinya ditutup dan otomasi berhenti, sehingga isinya tidak
    /// memberi wewenang apa pun sampai ada login baru.
    pub fn accept_older(&self, now_ms: i64) -> Result<(), StoreError> {
        const REASON: &str = "registry_older";
        let session = self.current_session()?.filter(|session| session.state.is_live());
        if let Some(session) = session {
            self.close_session(&session.id, SessionState::Expired, REASON, now_ms)?;
        }
        self.stop_automation(REASON, now_ms)?;
        let tx = self.conn.unchecked_transaction()?;
        self.record(&tx, None, None, "registry.older_accepted", Outcome::Allowed, json!({}), now_ms)?;
        tx.commit()?;
        self.is_continuous.set(true);
        Ok(())
    }

    /// `false` bila ada baris peristiwa keamanan yang diubah atau dihapus.
    pub fn events_intact(&self) -> Result<bool, StoreError> {
        events::intact(&self.conn, &self.audit_key)
    }

    #[expect(clippy::too_many_arguments, reason = "satu tempat untuk semua kolom peristiwa")]
    pub(crate) fn record(
        &self,
        tx: &Connection,
        principal_id: Option<&str>,
        session_id: Option<&str>,
        action: &str,
        outcome: Outcome,
        details: serde_json::Value,
        at_ms: i64,
    ) -> Result<(), StoreError> {
        events::append(
            tx,
            &self.audit_key,
            &Event { principal_id, session_id, action, outcome, details, at_ms },
        )
    }
}

#[derive(Default)]
struct TenantChange {
    gained: Vec<String>,
    lost: Vec<String>,
}

impl TenantChange {
    fn is_empty(&self) -> bool {
        self.gained.is_empty() && self.lost.is_empty()
    }
}

fn write_tenants(
    tx: &Connection,
    account: &str,
    issuer: &str,
    tenants: &[Tenant],
    now_ms: i64,
) -> Result<TenantChange, StoreError> {
    let mut before: Vec<String> = tx
        .prepare("SELECT tenant_id FROM tenant_grants WHERE principal_id = ?1 AND state = 'active'")?
        .query_map([account], |row| row.get(0))?
        .collect::<Result<_, _>>()?;
    let mut change = TenantChange::default();
    for tenant in tenants {
        tx.execute(
            "INSERT INTO tenants (issuer, tenant_id, slug, display_name, updated_at_ms) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (issuer, tenant_id) DO UPDATE SET slug = excluded.slug, \
             display_name = excluded.display_name, updated_at_ms = excluded.updated_at_ms",
            params![issuer, tenant.id, tenant.slug, tenant.name, now_ms],
        )?;
        tx.execute(
            "INSERT INTO tenant_grants (principal_id, issuer, tenant_id, app_role, permissions_json, state, verified_at_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5, 'active', ?6) \
             ON CONFLICT (principal_id, issuer, tenant_id) DO UPDATE SET app_role = excluded.app_role, \
             permissions_json = excluded.permissions_json, state = 'active', verified_at_ms = excluded.verified_at_ms",
            params![
                account,
                issuer,
                tenant.id,
                if tenant.is_admin { "admin" } else { "user" },
                json!(tenant.permissions).to_string(),
                now_ms
            ],
        )?;
        match before.iter().position(|id| *id == tenant.id) {
            Some(known) => drop(before.swap_remove(known)),
            None => change.gained.push(tenant.id.clone()),
        }
    }
    for lost in before {
        tx.execute(
            "UPDATE tenant_grants SET state = 'revoked' WHERE principal_id = ?1 AND issuer = ?2 AND tenant_id = ?3",
            params![account, issuer, lost],
        )?;
        change.lost.push(lost);
    }
    Ok(change)
}

fn current(conn: &Connection) -> Result<Option<StoredSession>, StoreError> {
    conn.query_row(
        "SELECT s.id, s.state, s.state_reason, s.refresh_state, s.refresh_ref, s.last_verified_at_ms, \
         s.grace_expires_at_ms, s.clock_high_water_ms, p.id, p.issuer, p.subject, p.display_name, p.email_cached \
         FROM sso_sessions s JOIN principals p ON p.id = s.principal_id ORDER BY s.rowid DESC LIMIT 1",
        [],
        |row| Ok(read_session(row)),
    )
    .optional()?
    .transpose()
}

fn read_session(row: &Row<'_>) -> Result<StoredSession, StoreError> {
    Ok(StoredSession {
        id: row.get(0)?,
        state: SessionState::parse(&row.get::<_, String>(1)?).ok_or(StoreError::SchemaTooNew)?,
        reason: row.get(2)?,
        refresh: RefreshState::parse(&row.get::<_, String>(3)?).ok_or(StoreError::SchemaTooNew)?,
        refresh_ref: row.get(4)?,
        verification: Verification {
            last_verified_at_ms: row.get(5)?,
            grace_expires_at_ms: row.get(6)?,
            clock_high_water_ms: row.get(7)?,
        },
        principal: Principal {
            id: row.get(8)?,
            issuer: row.get(9)?,
            subject: row.get(10)?,
            name: row.get(11)?,
            email: row.get(12)?,
        },
    })
}

fn one(changed: usize) -> Result<(), StoreError> {
    if changed == 1 { Ok(()) } else { Err(StoreError::SessionClosed) }
}
