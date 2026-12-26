//! Penanda sambungan di vault OS: nomor dan hash baris audit terakhir. Salinan database yang lebih lama punya rantai
//! yang utuh, tetapi tidak memuat baris itu. Aturannya di `docs/06-security.md` bagian "Audit".
//!
//! Penandanya ditulis sesudah databasenya, jadi proses yang mati di antaranya hanya meninggalkan database yang lebih maju.

use cosmus_secure_store::Vault;
use rusqlite::{Connection, OptionalExtension, params};

use crate::{Registry, StoreError, Workspace, events::FIRST};

const VERSION: &str = "v1";
pub(crate) const REGISTRY: &str = "registry";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Continuity {
    /// Database ini memuat baris yang terakhir ditandai.
    Held,
    /// Belum pernah ditandai.
    New,
    /// Lebih lama dari yang terakhir dipakai di sini, atau penandanya hilang.
    Broken,
}

/// Baris terakhir sebuah rantai.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    pub sequence: i64,
    pub hash: String,
}

impl Head {
    /// Menyimpan baris ini sebagai penanda database `id`.
    pub fn store(&self, vault: &dyn Vault, id: &str) -> Result<(), StoreError> {
        let text = format!("{VERSION} {} {}", self.sequence, self.hash);
        vault.write(&anchor_name(id), text.as_bytes()).map_err(|_| StoreError::VaultUnavailable)
    }

    /// `None` di dalam `Some` berarti isinya tidak dikenal.
    fn stored(vault: &dyn Vault, id: &str) -> Result<Option<Option<Self>>, StoreError> {
        let stored = vault.read(&anchor_name(id)).map_err(|_| StoreError::VaultUnavailable)?;
        Ok(stored.map(|bytes| {
            let text = str::from_utf8(&bytes).ok()?;
            let mut parts = text.split(' ');
            let (version, sequence, hash) = (parts.next()?, parts.next()?, parts.next()?);
            let is_whole = version == VERSION && hash.len() == FIRST.len() && parts.next().is_none();
            is_whole.then_some(Self { sequence: sequence.parse().ok()?, hash: hash.into() })
        }))
    }
}

pub(crate) fn anchor_name(id: &str) -> String {
    format!("anchor/{id}")
}

pub(crate) fn check(
    conn: &Connection,
    vault: &dyn Vault,
    id: &str,
    has: impl FnOnce(&Head) -> Result<bool, StoreError>,
) -> Result<Continuity, StoreError> {
    let was_marked = conn.prepare("SELECT 1 FROM continuity")?.exists([])?;
    Ok(match Head::stored(vault, id)? {
        None if !was_marked => Continuity::New,
        Some(Some(head)) if has(&head)? => Continuity::Held,
        _ => Continuity::Broken,
    })
}

pub(crate) fn mark(
    conn: &Connection,
    vault: &dyn Vault,
    id: &str,
    head: &Head,
    now_ms: i64,
) -> Result<(), StoreError> {
    head.store(vault, id)?;
    conn.execute(
        "INSERT INTO continuity (slot, anchored_at_ms) VALUES (1, ?1) ON CONFLICT DO NOTHING",
        [now_ms],
    )?;
    Ok(())
}

fn hash_at(conn: &Connection, table: &str, sequence: i64) -> Result<Option<String>, StoreError> {
    let sql = format!("SELECT entry_hash FROM {table} WHERE sequence = ?1");
    Ok(conn.query_row(&sql, params![sequence], |row| row.get(0)).optional()?)
}

fn last(conn: &Connection, table: &str) -> Result<Option<Head>, StoreError> {
    let sql = format!("SELECT sequence, entry_hash FROM {table} ORDER BY sequence DESC LIMIT 1");
    let head = conn.query_row(&sql, [], |row| Ok(Head { sequence: row.get(0)?, hash: row.get(1)? }));
    Ok(head.optional()?)
}

impl Workspace {
    pub fn head(&self) -> Result<Head, StoreError> {
        let head = last(&self.conn, "audit_events")?;
        head.map_or_else(|| Ok(self.checkpoint()), Ok::<_, StoreError>)
    }

    /// Baris terakhir yang sudah dibuang.
    fn checkpoint(&self) -> Head {
        let sql = "SELECT through_sequence, chain_hash FROM audit_checkpoints ORDER BY through_sequence DESC LIMIT 1";
        let head = self.conn.query_row(sql, [], |row| Ok(Head { sequence: row.get(0)?, hash: row.get(1)? }));
        head.unwrap_or(Head { sequence: 0, hash: FIRST.into() })
    }

    /// Apakah database ini lanjutan dari yang terakhir dipakai di perangkat ini.
    pub fn continuity(&self, vault: &dyn Vault) -> Result<Continuity, StoreError> {
        check(&self.conn, vault, &self.id()?, |head| {
            if let Some(hash) = hash_at(&self.conn, "audit_events", head.sequence)? {
                return Ok(hash == head.hash);
            }
            let kept = self.checkpoint();
            // Baris yang sudah dibuang hanya bisa dibuktikan oleh checkpoint, dan rantainya diperiksa terpisah.
            Ok(head.sequence < kept.sequence || *head == kept)
        })
    }

    pub fn anchor(&self, vault: &dyn Vault, now_ms: i64) -> Result<(), StoreError> {
        mark(&self.conn, vault, &self.id()?, &self.head()?, now_ms)
    }
}

impl Registry {
    pub fn head(&self) -> Result<Head, StoreError> {
        Ok(last(&self.conn, "security_events")?.unwrap_or(Head { sequence: 0, hash: FIRST.into() }))
    }

    pub(crate) fn continuity(&self, vault: &dyn Vault) -> Result<Continuity, StoreError> {
        check(&self.conn, vault, REGISTRY, |head| {
            let is_start = head.sequence == 0 && head.hash == FIRST;
            Ok(is_start
                || hash_at(&self.conn, "security_events", head.sequence)?.as_ref() == Some(&head.hash))
        })
    }

    pub fn anchor(&self, vault: &dyn Vault, now_ms: i64) -> Result<(), StoreError> {
        mark(&self.conn, vault, REGISTRY, &self.head()?, now_ms)
    }

    /// `false` bila registry ini lebih lama dari yang terakhir dipakai, sehingga isinya tidak boleh memberi wewenang.
    pub fn is_continuous(&self) -> bool {
        self.is_continuous.get()
    }
}
