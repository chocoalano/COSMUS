//! Audit workspace. Rantainya sama seperti `security_events`, ditambah checkpoint untuk retensi.

use cosmus_domain::new_id;
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior, params};
use serde_json::json;

use crate::{
    Actor, Outcome, StoreError, Workspace,
    events::{self, FIRST, chain_hash},
};

/// Audit yang lebih tua dibuang setelah checkpoint mencatat hash terakhirnya.
const KEPT_MS: i64 = 90 * 24 * 60 * 60 * 1000;
const CHECKPOINT: &str = "audit.checkpoint";

/// Isi hanya boleh berupa ID, jumlah, dan hasil. Judul, instruksi, catatan, dan isi dokumen tidak pernah dicatat.
pub(crate) struct Entry<'a> {
    pub action: &'a str,
    pub subject: (&'a str, Option<&'a str>),
    pub outcome: Outcome,
    pub details: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditEntry {
    pub sequence: i64,
    pub action: String,
    pub outcome: Outcome,
    /// `None` bila dilakukan COSMUS sendiri.
    pub actor: Option<String>,
    pub at_ms: i64,
}

impl Workspace {
    /// `by` kosong untuk tindakan COSMUS sendiri.
    pub(crate) fn audit(
        &self,
        tx: &Connection,
        by: Option<&Actor<'_>>,
        at_ms: i64,
        entry: Entry<'_>,
    ) -> Result<(), StoreError> {
        if tx.is_autocommit() {
            // Hash sebelumnya dan baris barunya harus satu kesatuan. Koneksi lain yang menulis di antaranya memutus
            // rantai ini.
            let tx = Transaction::new_unchecked(tx, TransactionBehavior::Immediate)?;
            self.audit(&tx, by, at_ms, entry)?;
            return Ok(tx.commit()?);
        }
        let previous: String = tx.query_row(
            "SELECT coalesce((SELECT entry_hash FROM audit_events ORDER BY sequence DESC LIMIT 1), \
             (SELECT chain_hash FROM audit_checkpoints ORDER BY through_sequence DESC LIMIT 1), ?1)",
            [FIRST],
            |row| row.get(0),
        )?;
        let (id, details) = (new_id(), entry.details.to_string());
        let kind = if by.is_some() { "member" } else { "system" };
        let (principal, session) = (by.map(|by| by.principal_id), by.map(|by| by.session_id));
        let (subject_type, subject_id) = entry.subject;
        let fields = [
            Some(id.as_str()),
            Some(kind),
            principal,
            session,
            Some(entry.action),
            Some(subject_type),
            subject_id,
            Some(entry.outcome.as_str()),
            Some(details.as_str()),
        ];
        let hash = chain_hash(&self.audit_key, &previous, &fields, at_ms);
        tx.execute(
            "INSERT INTO audit_events (id, actor_kind, principal_id, session_id, action, subject_type, subject_id, \
             outcome, details_json, created_at_ms, previous_hash, entry_hash) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            params![
                id,
                kind,
                principal,
                session,
                entry.action,
                subject_type,
                subject_id,
                entry.outcome.as_str(),
                details,
                at_ms,
                previous,
                hash
            ],
        )?;
        Ok(())
    }

    /// Mencatat permintaan yang ditolak karena role.
    pub fn record_denial(&self, by: &Actor<'_>, action: &str) -> Result<(), StoreError> {
        let entry =
            Entry { action, subject: ("workspace", None), outcome: Outcome::Denied, details: json!({}) };
        self.audit(&self.conn, Some(by), by.now_ms, entry)
    }

    /// `false` bila ada baris yang diubah, disisipkan, atau dihapus.
    pub fn audit_intact(&self) -> Result<bool, StoreError> {
        // Satu keadaan untuk semua pembacaan. Tanpa ini, baris yang ditulis koneksi lain tampak seperti baris sisipan.
        let _one = events::one_view(&self.conn)?;
        let checkpoint: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT through_sequence, chain_hash FROM audit_checkpoints ORDER BY through_sequence DESC LIMIT 1",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let promised = checkpoint.as_ref().map(|(through, hash)| checkpoint_details(*through, hash));
        let mut is_promised = promised.is_none();
        let (mut last, mut previous) = checkpoint.unwrap_or_else(|| (0, FIRST.to_owned()));

        let mut statement = self.conn.prepare(
            "SELECT id, actor_kind, principal_id, session_id, action, subject_type, subject_id, outcome, \
             details_json, created_at_ms, previous_hash, entry_hash, sequence FROM audit_events ORDER BY sequence",
        )?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let mut fields: [Option<String>; 9] = Default::default();
            for (index, field) in fields.iter_mut().enumerate() {
                *field = row.get(index)?;
            }
            let expected =
                chain_hash(&self.audit_key, &previous, &fields.each_ref().map(Option::as_deref), row.get(9)?);
            let sequence: i64 = row.get(12)?;
            if row.get::<_, String>(10)? != previous
                || row.get::<_, String>(11)? != expected
                || sequence != last + 1
            {
                return Ok(false);
            }
            // Checkpoint hanya sah bila rantainya sendiri mencatat pembuatannya.
            is_promised |= fields[4].as_deref() == Some(CHECKPOINT) && fields[8] == promised;
            (previous, last) = (expected, sequence);
        }
        let counted: i64 = self
            .conn
            .query_row("SELECT seq FROM sqlite_sequence WHERE name = 'audit_events'", [], |row| row.get(0))
            .optional()?
            .unwrap_or(0);
        Ok(is_promised && counted == last)
    }

    /// Membuang audit yang lebih tua dari 90 hari. Hanya dipanggil bila rantainya utuh.
    pub fn prune_audit(&self, now_ms: i64) -> Result<usize, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let through: Option<i64> = tx.query_row(
            "SELECT coalesce((SELECT min(sequence) - 1 FROM audit_events WHERE created_at_ms >= ?1), \
             (SELECT max(sequence) FROM audit_events))",
            [now_ms - KEPT_MS],
            |row| row.get(0),
        )?;
        let Some(through) = through else { return Ok(0) };
        let hash: Option<String> = tx
            .query_row("SELECT entry_hash FROM audit_events WHERE sequence = ?1", [through], |row| row.get(0))
            .optional()?;
        let Some(hash) = hash else { return Ok(0) };
        tx.execute(
            "INSERT INTO audit_checkpoints (through_sequence, chain_hash, created_at_ms) VALUES (?1, ?2, ?3)",
            params![through, hash, now_ms],
        )?;
        let details = json!({ "through_sequence": through, "chain_hash": hash });
        let entry =
            Entry { action: CHECKPOINT, subject: ("audit", None), outcome: Outcome::Allowed, details };
        self.audit(&tx, None, now_ms, entry)?;
        let removed = tx.execute("DELETE FROM audit_events WHERE sequence <= ?1", [through])?;
        tx.commit()?;
        Ok(removed)
    }

    /// Yang terbaru lebih dulu.
    pub fn audit_events(&self, limit: usize) -> Result<Vec<AuditEntry>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT e.sequence, e.action, e.outcome, m.display_name, e.created_at_ms FROM audit_events e \
             LEFT JOIN workspace_members m ON m.principal_id = e.principal_id ORDER BY e.sequence DESC LIMIT ?1",
        )?;
        let rows = statement.query_map([limit], |row| {
            Ok(AuditEntry {
                sequence: row.get(0)?,
                action: row.get(1)?,
                outcome: crate::word(row, 2, Outcome::parse)?,
                actor: row.get(3)?,
                at_ms: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// Sama seperti `json!` saat checkpoint dibuat, karena keduanya menyusun kuncinya menurut abjad.
fn checkpoint_details(through: i64, hash: &str) -> String {
    json!({ "through_sequence": through, "chain_hash": hash }).to_string()
}
