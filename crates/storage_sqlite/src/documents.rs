//! Sumber teks berversi. Versi lama tidak pernah berubah, sehingga cuplikan di hasil lama tetap sama.

use cosmus_domain::{
    is_readable, new_id,
    work::{IMPORT_BYTES, TITLE_CHARS},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::{Actor, Outcome, StoreError, Workspace, audit::Entry, hex_digest, work::open_project};

const HITS: usize = 20;
const IMPORT: &str = "document.import";

#[derive(Debug, Clone, Copy)]
pub struct NewDocument<'a> {
    pub title: &'a str,
    /// `markdown` atau `text`.
    pub kind: &'a str,
    pub text: &'a str,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Document {
    pub id: String,
    pub title: String,
    pub latest: Version,
    /// Dari hasil yang disetujui, bukan dari file.
    pub is_learned: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Version {
    pub id: String,
    pub number: i64,
    pub chars: usize,
    pub created_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub document_id: String,
    pub version_id: String,
    pub title: String,
    pub snippet: String,
    /// Nomor karakter tempat kata pertama ditemukan.
    pub start: usize,
}

impl Workspace {
    pub fn import_document(
        &self,
        by: &Actor<'_>,
        project_id: &str,
        new: &NewDocument<'_>,
        request_key: &str,
    ) -> Result<String, StoreError> {
        let title = new.title.trim();
        if !is_readable(title, TITLE_CHARS) {
            return Err(StoreError::InvalidTitle);
        }
        check_text(new.text)?;
        let tx = self.conn.unchecked_transaction()?;
        let digest = hex_digest(new.text);
        let payload = [project_id, title, new.kind, &digest];
        let id = self.once(&tx, by, "document.import", request_key, &payload, || {
            open_project(&tx, project_id)?;
            let id = new_id();
            tx.execute(
                "INSERT INTO documents (id, project_id, title, source_kind, created_at_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
                params![id, project_id, title, new.kind, by.now_ms],
            )?;
            self.insert_version(&tx, by, IMPORT, (&id, project_id), 1, (new.text, &digest))?;
            Ok(id)
        })?;
        tx.commit()?;
        Ok(id)
    }

    /// `expected_latest` adalah nomor versi terbaru yang tadi dilihat.
    pub fn add_version(
        &self,
        by: &Actor<'_>,
        document_id: &str,
        expected_latest: i64,
        text: &str,
    ) -> Result<String, StoreError> {
        check_text(text)?;
        let tx = self.conn.unchecked_transaction()?;
        let project_id: String = tx
            .query_row(
                "SELECT project_id FROM documents WHERE id = ?1 AND deleted_at_ms IS NULL",
                [document_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::Missing)?;
        open_project(&tx, &project_id)?;
        let latest: i64 = tx.query_row(
            "SELECT max(version_number) FROM document_versions WHERE document_id = ?1",
            [document_id],
            |row| row.get(0),
        )?;
        if latest != expected_latest {
            return Err(StoreError::VersionConflict);
        }
        let (place, digest) = ((document_id, &*project_id), hex_digest(text));
        let id = self.insert_version(&tx, by, IMPORT, place, latest + 1, (text, &digest))?;
        tx.commit()?;
        Ok(id)
    }

    /// `action` adalah namanya di audit.
    pub(crate) fn insert_version(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        action: &str,
        (document_id, project_id): (&str, &str),
        number: i64,
        (text, digest): (&str, &str),
    ) -> Result<String, StoreError> {
        let id = new_id();
        tx.execute(
            "INSERT INTO document_versions (id, document_id, project_id, version_number, content_text, \
             content_sha256, created_at_ms, char_count) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![id, document_id, project_id, number, text, digest, by.now_ms, text.chars().count()],
        )?;
        let details = json!({ "version_id": id, "version_number": number });
        let entry =
            Entry { action, subject: ("document", Some(document_id)), outcome: Outcome::Allowed, details };
        self.audit(tx, Some(by), by.now_ms, entry)?;
        Ok(id)
    }

    pub fn documents(&self, project_id: &str) -> Result<Vec<Document>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT d.id, d.title, v.id, v.version_number, v.char_count, v.created_at_ms, \
             EXISTS (SELECT 1 FROM learned_documents WHERE document_id = d.id) FROM documents d \
             JOIN document_versions v ON v.document_id = d.id AND v.version_number = \
               (SELECT max(version_number) FROM document_versions WHERE document_id = d.id) \
             WHERE d.project_id = ?1 AND d.deleted_at_ms IS NULL ORDER BY d.created_at_ms DESC, d.id DESC",
        )?;
        let rows = statement.query_map([project_id], |row| {
            let latest = Version {
                id: row.get(2)?,
                number: row.get(3)?,
                chars: row.get(4)?,
                created_at_ms: row.get(5)?,
            };
            Ok(Document { id: row.get(0)?, title: row.get(1)?, latest, is_learned: row.get(6)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Semua versi sebuah dokumen, yang terbaru lebih dulu.
    pub fn versions(&self, document_id: &str) -> Result<Vec<Version>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, version_number, char_count, created_at_ms FROM document_versions WHERE document_id = ?1 \
             ORDER BY version_number DESC",
        )?;
        let rows = statement.query_map([document_id], |row| {
            Ok(Version {
                id: row.get(0)?,
                number: row.get(1)?,
                chars: row.get(2)?,
                created_at_ms: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn document_of(&self, project_id: &str, version_id: &str) -> Result<String, StoreError> {
        self.conn
            .query_row(
                "SELECT document_id FROM document_versions WHERE id = ?1 AND project_id = ?2",
                [version_id, project_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::Missing)
    }

    /// Bagian sebuah versi, dalam nomor karakter.
    pub fn version_part(
        &self,
        project_id: &str,
        version_id: &str,
        start: usize,
        chars: usize,
    ) -> Result<String, StoreError> {
        self.conn
            .query_row(
                "SELECT substr(content_text, ?3 + 1, ?4) FROM document_versions WHERE id = ?1 AND project_id = ?2",
                params![version_id, project_id, start, chars],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::Missing)
    }

    pub fn version_text(&self, project_id: &str, version_id: &str) -> Result<String, StoreError> {
        version_text(&self.conn, project_id, version_id)
    }

    /// Mencari semua kata di versi terbaru. Kata terakhir boleh belum selesai diketik.
    pub fn search(&self, project_id: &str, query: &str) -> Result<Vec<Hit>, StoreError> {
        let words: Vec<_> = query
            .split(|c: char| !c.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .map(|word| format!("\"{word}\""))
            .collect();
        if words.is_empty() {
            return Ok(Vec::new());
        }
        // Cuplikan dan letak kata membaca seluruh isi dokumen, jadi keduanya hanya dihitung untuk yang ditampilkan.
        // Urutan `CROSS JOIN` menjaga pencocokannya berjalan sekali, bukan sekali untuk tiap hasil.
        let mut statement = self.conn.prepare(
            "WITH best AS MATERIALIZED ( \
               SELECT f.rowid AS place, d.id AS document_id, v.id AS version_id, d.title, f.rank AS score \
               FROM document_fts f JOIN document_versions v ON v.id = f.version_id JOIN documents d ON d.id = v.document_id \
               WHERE document_fts MATCH ?1 AND d.project_id = ?2 AND d.deleted_at_ms IS NULL AND v.version_number = \
                 (SELECT max(version_number) FROM document_versions WHERE document_id = d.id) \
               ORDER BY f.rank, v.id LIMIT ?3) \
             SELECT best.document_id, best.version_id, best.title, snippet(document_fts, 2, '', '', '…', 16), \
             instr(highlight(document_fts, 2, char(1), ''), char(1)) - 1 \
             FROM document_fts CROSS JOIN best ON document_fts.rowid = best.place \
             WHERE document_fts MATCH ?1 ORDER BY best.score, best.version_id",
        )?;
        let query = format!("content : ({}*)", words.join(" AND "));
        let rows = statement.query_map(params![query, project_id, HITS], |row| {
            Ok(Hit {
                document_id: row.get(0)?,
                version_id: row.get(1)?,
                title: row.get(2)?,
                snippet: row.get(3)?,
                start: row.get(4)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// Versi milik proyek lain tampak sama seperti tidak ada.
pub(crate) fn version_text(
    conn: &Connection,
    project_id: &str,
    version_id: &str,
) -> Result<String, StoreError> {
    conn.query_row(
        "SELECT v.content_text FROM document_versions v JOIN documents d ON d.id = v.document_id \
         WHERE v.id = ?1 AND v.project_id = ?2 AND d.deleted_at_ms IS NULL",
        [version_id, project_id],
        |row| row.get(0),
    )
    .optional()?
    .ok_or(StoreError::Missing)
}

pub(crate) fn check_text(text: &str) -> Result<(), StoreError> {
    if text.trim().is_empty() || text.len() > IMPORT_BYTES || text.contains('\0') {
        Err(StoreError::InvalidText)
    } else {
        Ok(())
    }
}
