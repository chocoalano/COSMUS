//! Peristiwa keamanan tingkat perangkat. Tiap baris mengikat baris sebelumnya dengan HMAC.

use cosmus_secure_store::DataKey;
use hmac::{Hmac, KeyInit, Mac};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, TransactionBehavior, params};
use sha2::Sha256;

use crate::StoreError;

pub(crate) const FIRST: &str = "0000000000000000000000000000000000000000000000000000000000000000";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Allowed,
    Denied,
    Failed,
}

impl Outcome {
    pub(crate) const fn as_str(self) -> &'static str {
        match self {
            Self::Allowed => "allowed",
            Self::Denied => "denied",
            Self::Failed => "failed",
        }
    }

    pub(crate) fn parse(text: &str) -> Option<Self> {
        [Self::Allowed, Self::Denied, Self::Failed].into_iter().find(|outcome| outcome.as_str() == text)
    }
}

/// Isi hanya boleh berupa ID, jumlah, dan hasil. Token, nama, dan email tidak pernah dicatat.
pub(crate) struct Event<'a> {
    pub principal_id: Option<&'a str>,
    pub session_id: Option<&'a str>,
    pub action: &'a str,
    pub outcome: Outcome,
    pub details: serde_json::Value,
    pub at_ms: i64,
}

pub(crate) fn append(conn: &Connection, key: &DataKey, event: &Event<'_>) -> Result<(), StoreError> {
    let previous: String = conn
        .query_row("SELECT entry_hash FROM security_events ORDER BY sequence DESC LIMIT 1", [], |row| {
            row.get(0)
        })
        .optional()?
        .unwrap_or_else(|| FIRST.into());
    let details = event.details.to_string();
    let hash = chain_hash(
        key,
        &previous,
        &[
            event.principal_id,
            event.session_id,
            Some(event.action),
            Some(event.outcome.as_str()),
            Some(&details),
        ],
        event.at_ms,
    );
    conn.execute(
        "INSERT INTO security_events (principal_id, session_id, action, outcome, details_json, created_at_ms, \
         previous_hash, entry_hash) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            event.principal_id,
            event.session_id,
            event.action,
            event.outcome.as_str(),
            details,
            event.at_ms,
            previous,
            hash
        ],
    )?;
    Ok(())
}

/// Memeriksa seluruh rantai, termasuk baris terakhir yang dihapus.
pub(crate) fn intact(conn: &Connection, key: &DataKey) -> Result<bool, StoreError> {
    let _one = one_view(conn)?;
    let mut statement = conn.prepare(
        "SELECT principal_id, session_id, action, outcome, details_json, created_at_ms, previous_hash, entry_hash, \
         sequence FROM security_events ORDER BY sequence",
    )?;
    let mut rows = statement.query([])?;
    let (mut previous, mut last) = (FIRST.to_owned(), 0);
    while let Some(row) = rows.next()? {
        let field = |i: usize| -> rusqlite::Result<Option<String>> { row.get(i) };
        let fields = [field(0)?, field(1)?, field(2)?, field(3)?, field(4)?];
        let expected = chain_hash(key, &previous, &fields.each_ref().map(Option::as_deref), row.get(5)?);
        if hash_at(row, 6)? != previous || hash_at(row, 7)? != expected {
            return Ok(false);
        }
        (previous, last) = (expected, row.get(8)?);
    }
    let counted: i64 = conn
        .query_row("SELECT seq FROM sqlite_sequence WHERE name = 'security_events'", [], |row| row.get(0))
        .optional()?
        .unwrap_or(0);
    Ok(counted == last)
}

/// Transaksi baca untuk beberapa pertanyaan yang harus melihat keadaan yang sama. `None` bila sudah ada transaksi.
pub(crate) fn one_view(conn: &Connection) -> Result<Option<Transaction<'_>>, StoreError> {
    let read = || Transaction::new_unchecked(conn, TransactionBehavior::Deferred);
    Ok(conn.is_autocommit().then(read).transpose()?)
}

fn hash_at(row: &Row<'_>, column: usize) -> rusqlite::Result<String> {
    row.get(column)
}

/// Tiap bagian diawali panjangnya, sehingga dua isi yang berbeda tidak pernah menghasilkan masukan yang sama.
pub(crate) fn chain_hash(key: &DataKey, previous: &str, fields: &[Option<&str>], at_ms: i64) -> String {
    let mut mac =
        Hmac::<Sha256>::new_from_slice(key.expose()).expect("HMAC menerima kunci sepanjang apa pun");
    mac.update(previous.as_bytes());
    mac.update(&at_ms.to_be_bytes());
    for field in fields {
        match field {
            Some(text) => {
                mac.update(&[1]);
                mac.update(&(text.len() as u64).to_be_bytes());
                mac.update(text.as_bytes());
            }
            None => mac.update(&[0]),
        }
    }
    crate::hex(&mac.finalize().into_bytes())
}
