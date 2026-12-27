//! Frasa singkat milik satu ruang kerja.

use cosmus_domain::{
    new_id,
    phrase::{PHRASES, folded, is_meaning, is_phrase},
};
use rusqlite::{OptionalExtension, Row, params};
use serde_json::json;

use crate::{Actor, StoreError, Workspace};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Phrase {
    pub id: String,
    /// Seperti yang ditulis orangnya.
    pub phrase: String,
    pub meaning: String,
}

fn phrase(row: &Row<'_>) -> rusqlite::Result<Phrase> {
    Ok(Phrase { id: row.get(0)?, phrase: row.get(1)?, meaning: row.get(2)? })
}

impl Workspace {
    pub fn phrases(&self) -> Result<Vec<Phrase>, StoreError> {
        let mut statement =
            self.conn.prepare_cached("SELECT id, phrase, meaning FROM phrases ORDER BY folded")?;
        Ok(statement.query_map([], phrase)?.collect::<Result<_, _>>()?)
    }

    /// Frasa yang sama persis dengan seluruh `text`, tanpa membedakan huruf besar, spasi, dan tanda baca di akhir.
    pub fn phrase_for(&self, text: &str) -> Result<Option<Phrase>, StoreError> {
        let mut statement =
            self.conn.prepare_cached("SELECT id, phrase, meaning FROM phrases WHERE folded = ?1")?;
        Ok(statement.query_row([folded(text)], phrase).optional()?)
    }

    /// Menyimpan frasa baru, atau mengganti tulisan panjang milik frasa yang sudah ada.
    pub fn save_phrase(&self, by: &Actor<'_>, words: &str, meaning: &str) -> Result<(), StoreError> {
        if !is_phrase(words) || !is_meaning(meaning) {
            return Err(StoreError::InvalidText);
        }
        let folded = folded(words);
        let tx = self.conn.unchecked_transaction()?;
        let known = "SELECT id FROM phrases WHERE folded = ?1";
        let known: Option<String> = tx.query_row(known, [&folded], |row| row.get(0)).optional()?;
        let count: usize = tx.query_row("SELECT count(*) FROM phrases", [], |row| row.get(0))?;
        if known.is_none() && count >= PHRASES {
            return Err(StoreError::InvalidState);
        }
        let id = known.unwrap_or_else(new_id);
        tx.execute(
            "INSERT INTO phrases (id, folded, phrase, meaning, updated_at_ms) VALUES (?1, ?2, ?3, ?4, ?5) \
             ON CONFLICT (folded) DO UPDATE SET phrase = excluded.phrase, meaning = excluded.meaning, \
             updated_at_ms = excluded.updated_at_ms",
            params![id, folded, words.trim(), meaning.trim(), by.now_ms],
        )?;
        self.allowed(&tx, by, "phrase.save", ("phrase", &id), json!({}))?;
        Ok(tx.commit()?)
    }

    pub fn remove_phrase(&self, by: &Actor<'_>, id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        if tx.execute("DELETE FROM phrases WHERE id = ?1", [id])? == 0 {
            return Err(StoreError::Missing);
        }
        self.allowed(&tx, by, "phrase.remove", ("phrase", id), json!({}))?;
        Ok(tx.commit()?)
    }
}
