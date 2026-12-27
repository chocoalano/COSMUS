//! Sambungan agen coding, dan tulisan yang diserahkan kepadanya. Aturannya di `docs/06-security.md` bagian "Agen coding".

use cosmus_domain::{
    guest::{GUEST_NAME_CHARS, GUESTS},
    is_readable, new_id,
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::json;

use crate::{Actor, StoreError, Workspace, hex_digest};

/// Sekerap ini waktu terakhir terlihatnya ditulis.
const SEEN_EVERY_MS: i64 = 60_000;

/// Satu agen coding yang boleh meminta sesi. ID-nya ditulis di konfigurasi agen itu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Guest {
    pub id: String,
    pub name: String,
    pub added_at_ms: i64,
    /// Kosong bila belum pernah tersambung.
    pub seen_at_ms: Option<i64>,
}

impl Workspace {
    /// Menambah satu sambungan. Pengulangan dengan `request_key` yang sama mengembalikan ID yang sama.
    pub fn add_guest(&self, by: &Actor<'_>, name: &str, request_key: &str) -> Result<String, StoreError> {
        let name = name.trim();
        if !is_readable(name, GUEST_NAME_CHARS) {
            return Err(StoreError::InvalidText);
        }
        let tx = self.conn.unchecked_transaction()?;
        let id = self.once(&tx, by, "guest.add", request_key, &[name], || {
            let known = guests(&tx)?;
            if known.len() >= GUESTS {
                return Err(StoreError::InvalidState);
            }
            if known.iter().any(|guest| guest.name.eq_ignore_ascii_case(name)) {
                return Err(StoreError::AlreadyExists);
            }
            let id = new_id();
            tx.execute(
                "INSERT INTO guests (id, name, added_by, added_at_ms) VALUES (?1, ?2, ?3, ?4)",
                params![id, name, by.principal_id, by.now_ms],
            )?;
            self.allowed(&tx, by, "guest.add", ("guest", &id), json!({}))?;
            Ok(id)
        })?;
        tx.commit()?;
        Ok(id)
    }

    /// Yang dicabut tidak pernah berlaku lagi. Agennya perlu dihubungkan dari awal.
    pub fn remove_guest(&self, by: &Actor<'_>, id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let removed = tx.execute(
            "UPDATE guests SET removed_at_ms = ?2 WHERE id = ?1 AND removed_at_ms IS NULL",
            params![id, by.now_ms],
        )?;
        if removed != 1 {
            return Err(StoreError::Missing);
        }
        self.allowed(&tx, by, "guest.remove", ("guest", id), json!({}))?;
        tx.commit()?;
        Ok(())
    }

    /// Yang belum dicabut, menurut namanya.
    pub fn guests(&self) -> Result<Vec<Guest>, StoreError> {
        guests(&self.conn)
    }

    /// Kosong bila tidak dikenal atau sudah dicabut.
    pub fn guest(&self, id: &str) -> Result<Option<Guest>, StoreError> {
        guest(&self.conn, id)
    }

    /// Agennya baru saja memanggil COSMUS.
    pub fn saw_guest(&self, id: &str, now_ms: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE guests SET seen_at_ms = ?2 WHERE id = ?1 AND removed_at_ms IS NULL \
             AND coalesce(seen_at_ms, 0) <= ?2 - ?3",
            params![id, now_ms, SEEN_EVERY_MS],
        )?;
        Ok(())
    }

    /// Mencatat tulisan yang akan diserahkan ke agen sesi ini. Baru boleh diserahkan sesudah ini berhasil.
    pub fn hand_over(&self, run_id: &str, text: &str, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let (id, digest) = (new_id(), hex_digest(text));
        tx.execute(
            "INSERT INTO guest_handoffs (id, run_id, sent_digest, sent_text, sent_at_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, run_id, digest, text, now_ms],
        )?;
        let details = json!({ "handoff_id": id, "digest": digest });
        self.note(&tx, None, now_ms, "guest.hand_over", ("run", run_id), details)?;
        tx.commit()?;
        Ok(())
    }
}

pub(crate) fn guest(conn: &Connection, id: &str) -> Result<Option<Guest>, StoreError> {
    let found =
        "SELECT id, name, added_at_ms, seen_at_ms FROM guests WHERE id = ?1 AND removed_at_ms IS NULL";
    Ok(conn.prepare_cached(found)?.query_row([id], guest_at).optional()?)
}

fn guests(conn: &Connection) -> Result<Vec<Guest>, StoreError> {
    let known = "SELECT id, name, added_at_ms, seen_at_ms FROM guests WHERE removed_at_ms IS NULL \
                 ORDER BY name COLLATE NOCASE, id";
    Ok(conn.prepare_cached(known)?.query_map([], guest_at)?.collect::<Result<_, _>>()?)
}

fn guest_at(row: &Row<'_>) -> rusqlite::Result<Guest> {
    Ok(Guest { id: row.get(0)?, name: row.get(1)?, added_at_ms: row.get(2)?, seen_at_ms: row.get(3)? })
}
