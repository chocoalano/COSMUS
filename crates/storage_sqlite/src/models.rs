//! Model GGUF di perangkat ini: antrean pemindahan, file yang terpasang, dan hasil uji load.

use cosmus_domain::{model::Needs, new_id};
use rusqlite::{OptionalExtension, Row, params};
use serde_json::{Value, json};

use crate::{Actor, Outcome, Registry, StoreError, ledger::is_constraint, word};

/// Asal file. Letak file impor tidak pernah disimpan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransferSource {
    /// ID di katalog aplikasi.
    Catalog(String),
    /// Nama filenya saja.
    Import(String),
}

impl TransferSource {
    const fn kind(&self) -> &'static str {
        match self {
            Self::Catalog(_) => "hugging_face",
            Self::Import(_) => "import",
        }
    }

    fn locator(&self) -> String {
        match self {
            Self::Catalog(id) => json!({ "catalog": id }),
            Self::Import(name) => json!({ "file": name }),
        }
        .to_string()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TransferState {
    Queued,
    Running,
    Paused,
    Verifying,
    Ready,
    Cancelled,
    Failed,
}

impl TransferState {
    const ALL: [Self; 7] = [
        Self::Queued,
        Self::Running,
        Self::Paused,
        Self::Verifying,
        Self::Ready,
        Self::Cancelled,
        Self::Failed,
    ];

    const fn as_str(self) -> &'static str {
        match self {
            Self::Queued => "queued",
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Verifying => "verifying",
            Self::Ready => "ready",
            Self::Cancelled => "cancelled",
            Self::Failed => "failed",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|state| state.as_str() == text)
    }

    /// `Running` hanya lewat antrean dan `Ready` hanya lewat pemasangan, jadi keduanya tidak bisa dituju langsung.
    const fn may_become(self, to: Self) -> bool {
        match to {
            Self::Queued => matches!(self, Self::Paused | Self::Failed),
            Self::Paused => matches!(self, Self::Queued | Self::Running),
            Self::Verifying => matches!(self, Self::Running),
            Self::Failed => matches!(self, Self::Queued | Self::Running | Self::Verifying),
            Self::Cancelled => !matches!(self, Self::Ready | Self::Cancelled),
            Self::Running | Self::Ready => false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct NewTransfer<'a> {
    pub workspace_id: &'a str,
    pub source: &'a TransferSource,
    pub expected: Option<u64>,
    /// Hash yang dituju, bila sudah diketahui.
    pub sha256: Option<&'a str>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Transfer {
    pub id: String,
    pub source: TransferSource,
    pub state: TransferState,
    pub received: u64,
    pub expected: Option<u64>,
    pub sha256: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub repo: String,
    pub revision: String,
}

#[derive(Debug, Clone)]
pub struct NewModel<'a> {
    pub title: &'a str,
    pub architecture: &'a str,
    pub quantization: Option<&'a str>,
    pub origin: Option<Origin>,
    pub license: Option<&'a str>,
    pub file_name: &'a str,
    pub sha256: &'a str,
    pub size: u64,
    pub needs: Option<Needs>,
}

/// Berlaku untuk satu versi runtime. Setelah runtime diganti, model diuji lagi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadCheck {
    pub runtime_build: String,
    pub context: u32,
    /// Lama memuat dalam milidetik, atau kode kegagalannya.
    pub result: Result<u32, String>,
    pub checked_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstalledModel {
    pub id: String,
    pub title: String,
    pub architecture: String,
    pub quantization: Option<String>,
    pub origin: Option<Origin>,
    pub license: Option<String>,
    pub sha256: String,
    pub size: u64,
    pub needs: Option<Needs>,
    pub check: Option<LoadCheck>,
}

// Pemindahan

impl Registry {
    /// Mengantrekan unduhan atau impor yang diminta pengguna.
    pub fn begin_transfer(&self, by: &Actor<'_>, new: &NewTransfer<'_>) -> Result<String, StoreError> {
        let (id, kind) = (new_id(), new.source.kind());
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO model_transfers (id, initiated_workspace_id, source_kind, source_locator_json, state, \
             expected_bytes, resume_validator, updated_at_ms) VALUES (?1, ?2, ?3, ?4, 'queued', ?5, ?6, ?7)",
            params![id, new.workspace_id, kind, new.source.locator(), signed(new.expected)?, new.sha256, by.now_ms],
        )
        .map_err(|error| if is_constraint(&error) { StoreError::AlreadyExists } else { error.into() })?;
        let details = json!({ "transfer": id, "source": kind, "sha256": new.sha256 });
        self.record_model(&tx, by, "model.requested", details)?;
        tx.commit()?;
        Ok(id)
    }

    /// Yang masih berjalan, menunggu, atau gagal, menurut urutan permintaannya.
    pub fn transfers(&self) -> Result<Vec<Transfer>, StoreError> {
        let sql = format!("{TRANSFERS} WHERE state NOT IN ('ready','cancelled') ORDER BY rowid");
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map([], transfer_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn transfer(&self, id: &str) -> Result<Transfer, StoreError> {
        let sql = format!("{TRANSFERS} WHERE id = ?1");
        self.conn.query_row(&sql, [id], transfer_row).optional()?.ok_or(StoreError::Missing)
    }

    /// Mengambil yang paling lama menunggu. Tanpa `can_download` hanya impor yang diambil.
    pub fn claim_transfer(&self, can_download: bool, now_ms: i64) -> Result<Option<Transfer>, StoreError> {
        let id: Option<String> = self
            .conn
            .query_row(
                "UPDATE model_transfers SET state = 'running', error_code = NULL, updated_at_ms = ?2 WHERE rowid = \
                 (SELECT min(rowid) FROM model_transfers WHERE state = 'queued' AND (?1 OR source_kind = 'import')) \
                 RETURNING id",
                params![can_download, now_ms],
                |row| row.get(0),
            )
            .optional()?;
        id.map(|id| self.transfer(&id)).transpose()
    }

    /// Ditolak bila pemindahannya sudah dijeda atau dibatalkan, sehingga yang mengunduh tahu harus berhenti.
    pub fn note_progress(&self, id: &str, received: u64, now_ms: i64) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE model_transfers SET received_bytes = ?2, updated_at_ms = ?3 WHERE id = ?1 AND state = 'running'",
            params![id, signed(Some(received))?, now_ms],
        )?;
        if changed == 1 { Ok(()) } else { Err(StoreError::InvalidState) }
    }

    pub fn move_transfer(
        &self,
        id: &str,
        to: TransferState,
        error: Option<&str>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let Transfer { state, source, .. } = self.transfer(id)?;
        let is_lost = to == TransferState::Queued && matches!(source, TransferSource::Import(_));
        if !state.may_become(to) || is_lost {
            return Err(StoreError::InvalidState);
        }
        let changed = self.conn.execute(
            "UPDATE model_transfers SET state = ?3, error_code = ?4, updated_at_ms = ?5 WHERE id = ?1 AND state = ?2",
            params![id, state.as_str(), to.as_str(), error, now_ms],
        )?;
        if changed == 1 { Ok(()) } else { Err(StoreError::InvalidState) }
    }

    /// Dipanggil saat aplikasi mulai. Unduhan yang terputus dijeda. Impor yang terputus gagal, dan ID-nya
    /// dikembalikan supaya sisa filenya dihapus.
    pub fn recover_transfers(&self, now_ms: i64) -> Result<Vec<String>, StoreError> {
        const LIVE: &str = "state IN ('queued','running','verifying')";
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            &format!(
                "UPDATE model_transfers SET state = 'paused', updated_at_ms = ?1 WHERE source_kind = 'hugging_face' \
                 AND {LIVE}"
            ),
            [now_ms],
        )?;
        let lost = tx
            .prepare(&format!(
                "UPDATE model_transfers SET state = 'failed', error_code = 'INTERRUPTED', updated_at_ms = ?1 \
                 WHERE source_kind = 'import' AND {LIVE} RETURNING id"
            ))?
            .query_map([now_ms], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        tx.commit()?;
        Ok(lost)
    }
}

// Model terpasang

impl Registry {
    /// Mencatat file yang sudah diverifikasi dan sudah berada di tempatnya. File yang sama tetap satu model.
    pub fn install_model(
        &self,
        transfer_id: &str,
        new: &NewModel<'_>,
        now_ms: i64,
    ) -> Result<String, StoreError> {
        let Transfer { source, state, .. } = self.transfer(transfer_id)?;
        if state != TransferState::Verifying {
            return Err(StoreError::InvalidState);
        }
        let tx = self.conn.unchecked_transaction()?;
        let known: Option<String> = tx
            .query_row(
                "UPDATE model_files SET state = 'ready', verified_at_ms = ?2 WHERE manifest_digest = ?1 RETURNING id",
                params![new.sha256, now_ms],
                |row| row.get(0),
            )
            .optional()?;
        let id = known.clone().unwrap_or_else(new_id);
        if known.is_none() {
            let origin = new.origin.as_ref();
            tx.execute(
                "INSERT INTO model_files VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, 'ready', ?11)",
                params![
                    id,
                    source.kind(),
                    origin.map(|origin| &origin.repo),
                    origin.map(|origin| &origin.revision),
                    new.title,
                    new.architecture,
                    new.quantization.unwrap_or_default(),
                    new.license,
                    new.sha256,
                    needs_json(new.needs).to_string(),
                    now_ms,
                ],
            )?;
            tx.execute(
                "INSERT INTO model_file_parts VALUES (?1, 1, ?2, ?3, ?4)",
                params![id, new.file_name, new.sha256, signed(Some(new.size))?],
            )?;
        }
        tx.execute(
            "UPDATE model_transfers SET state = 'ready', model_id = ?2, received_bytes = ?3, updated_at_ms = ?4 \
             WHERE id = ?1",
            params![transfer_id, id, signed(Some(new.size))?, now_ms],
        )?;
        let details = json!({ "transfer": transfer_id, "model": id, "sha256": new.sha256 });
        self.record(&tx, None, None, "model.installed", Outcome::Allowed, details, now_ms)?;
        tx.commit()?;
        Ok(id)
    }

    pub fn models(&self) -> Result<Vec<InstalledModel>, StoreError> {
        let mut statement = self.conn.prepare(&format!("{MODELS} ORDER BY m.display_name, m.id"))?;
        let rows = statement.query_map([], model_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn model(&self, id: &str) -> Result<InstalledModel, StoreError> {
        let sql = format!("{MODELS} WHERE m.id = ?1");
        self.conn.query_row(&sql, [id], model_row).optional()?.ok_or(StoreError::Missing)
    }

    pub fn record_load_check(&self, id: &str, check: &LoadCheck) -> Result<(), StoreError> {
        let (load_ms, code) = match &check.result {
            Ok(load_ms) => (Some(load_ms), None),
            Err(code) => (None, Some(code)),
        };
        self.conn.execute(
            "INSERT OR REPLACE INTO model_load_checks VALUES (?1, ?2, 'cpu', ?3, ?4, ?5, ?6)",
            params![id, check.runtime_build, check.context, code, load_ms, check.checked_at_ms],
        )?;
        Ok(())
    }

    /// Menghapus catatannya dan mengembalikan hash file yang boleh dihapus.
    pub fn remove_model(&self, by: &Actor<'_>, id: &str) -> Result<String, StoreError> {
        let sha256 = self.model(id)?.sha256;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM model_transfers WHERE model_id = ?1", [id])?;
        tx.execute("DELETE FROM model_files WHERE id = ?1", [id])?;
        self.record_model(&tx, by, "model.removed", json!({ "model": id, "sha256": sha256 }))?;
        tx.commit()?;
        Ok(sha256)
    }

    fn record_model(
        &self,
        tx: &rusqlite::Connection,
        by: &Actor<'_>,
        action: &str,
        details: Value,
    ) -> Result<(), StoreError> {
        let (principal, session) = (Some(by.principal_id), Some(by.session_id));
        self.record(tx, principal, session, action, Outcome::Allowed, details, by.now_ms)
    }
}

const TRANSFERS: &str = "SELECT id, source_kind, coalesce(source_locator_json ->> '$.catalog', \
     source_locator_json ->> '$.file'), state, received_bytes, expected_bytes, resume_validator, error_code \
     FROM model_transfers";

const MODELS: &str = "SELECT m.id, m.display_name, m.gguf_arch, m.quantization, m.repo_id, m.revision, m.license_id, \
     p.blob_sha256, p.size_bytes, m.metadata_json, c.runtime_build, c.context_tokens, c.load_ms, \
     c.error_code, c.checked_at_ms FROM model_files m JOIN model_file_parts p ON p.model_id = m.id AND p.ordinal = 1 \
     LEFT JOIN model_load_checks c ON c.model_id = m.id";

fn transfer_row(row: &Row<'_>) -> rusqlite::Result<Transfer> {
    let place: String = row.get(2)?;
    let source = match row.get_ref(1)?.as_str()? {
        "hugging_face" => TransferSource::Catalog(place),
        _ => TransferSource::Import(place),
    };
    Ok(Transfer {
        id: row.get(0)?,
        source,
        state: word(row, 3, TransferState::parse)?,
        received: row.get(4)?,
        expected: row.get(5)?,
        sha256: row.get(6)?,
        error: row.get(7)?,
    })
}

fn model_row(row: &Row<'_>) -> rusqlite::Result<InstalledModel> {
    let origin = match (row.get(4)?, row.get(5)?) {
        (Some(repo), Some(revision)) => Some(Origin { repo, revision }),
        _ => None,
    };
    let check = match row.get(10)? {
        None => None,
        Some(runtime_build) => Some(LoadCheck {
            runtime_build,
            context: row.get(11)?,
            result: match row.get(12)? {
                Some(load_ms) => Ok(load_ms),
                None => Err(row.get(13)?),
            },
            checked_at_ms: row.get(14)?,
        }),
    };
    Ok(InstalledModel {
        id: row.get(0)?,
        title: row.get(1)?,
        architecture: row.get(2)?,
        quantization: Some(row.get(3)?).filter(|name: &String| !name.is_empty()),
        origin,
        license: row.get(6)?,
        sha256: row.get(7)?,
        size: row.get(8)?,
        needs: read_needs(row.get_ref(9)?.as_str()?),
        check,
    })
}

fn needs_json(needs: Option<Needs>) -> Value {
    needs.map_or_else(
        || json!({}),
        |needs| json!({ "weights": needs.weights, "kv_per_token": needs.kv_per_token, "max_context": needs.max_context }),
    )
}

fn read_needs(text: &str) -> Option<Needs> {
    let found: Value = serde_json::from_str(text).ok()?;
    let number = |key: &str| found[key].as_u64();
    Some(Needs {
        weights: number("weights")?,
        kv_per_token: number("kv_per_token")?,
        max_context: number("max_context")?.try_into().ok()?,
    })
}

/// SQLite hanya mengenal bilangan bertanda.
fn signed(bytes: Option<u64>) -> Result<Option<i64>, StoreError> {
    bytes.map(|bytes| i64::try_from(bytes).map_err(|_| StoreError::DamagedRow)).transpose()
}
