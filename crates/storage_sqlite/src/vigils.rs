//! Pantauan: satu tempat yang dilihat berkala sampai syaratnya terpenuhi. Aturannya di `docs/06-security.md` bagian
//! "Pantau layar".

use cosmus_approval::{Denied, Digest, Grant, Standing, StepScope, Vigil, VigilCase, standing};
use cosmus_domain::automation::{Purpose, SEEN_TEXT_MS, VIGILS_AT_ONCE, VigilStatus};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::json;

use crate::{
    Actor, NewProof, StoreError, Workspace,
    automation::{targets, write_proof},
    control::consent_of,
    word,
};

const MINUTE_MS: i64 = 60_000;
/// Baris yang cocok, seperti yang tampil di pantauannya.
const SEEN_CHARS: usize = 300;
/// Dihentikan orangnya sendiri, jadi tidak dikabarkan lagi.
const BY_PERSON: &str = "cancelled";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VigilRun {
    pub id: String,
    pub vigil: Vigil,
    pub status: VigilStatus,
    /// Selama berjalan: mengapa tempatnya sedang tidak terlihat. Sesudahnya: mengapa berakhir.
    pub code: Option<String>,
    /// Baris yang cocok. Kosong sesudah masa simpannya.
    pub seen: Option<String>,
    pub looks: u32,
    pub started_at_ms: i64,
    pub ends_at_ms: i64,
    pub looked_at_ms: Option<i64>,
    pub ended_at_ms: Option<i64>,
}

/// Akhir sebuah pantauan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VigilEnd<'a> {
    /// Dengan baris yang cocok.
    Met(&'a str),
    Expired,
    Stopped(&'a str),
}

impl Workspace {
    /// Memulai satu pantauan bersama persetujuan yang baru dibuktikan orangnya. Pengulangannya tidak memulai yang kedua.
    pub fn start_vigil(
        &self,
        by: &Actor<'_>,
        id: &str,
        vigil: &Vigil,
        epoch: i64,
        proof: &NewProof<'_>,
    ) -> Result<(), StoreError> {
        vigil.check().map_err(|_| StoreError::InvalidText)?;
        let digest = vigil.digest().to_string();
        let tx = self.conn.unchecked_transaction()?;
        self.once(&tx, by, "vigil.start", id, &[&digest], || {
            let wanted = &vigil.target;
            let target = targets(&tx)?.into_iter().find(|target| target.id == wanted.id);
            let target = target.filter(|target| target.is_enabled).ok_or(Denied::TargetDisabled)?;
            if target.version != wanted.grant_version || target.app != wanted.app {
                return Err(Denied::TargetChanged.into());
            }
            if standing(&target.app, false) == Standing::Blocked {
                return Err(Denied::TargetBlocked.into());
            }
            if !target.allowed.contains(&vigil.action.key()) {
                return Err(Denied::TargetDisabled.into());
            }
            if watching(&tx)?.len() >= VIGILS_AT_ONCE {
                return Err(Denied::RunActive.into());
            }
            let proof_id = write_proof(&tx, by, proof, Purpose::AutomationRun, id)?;
            tx.execute(
                "INSERT INTO vigils (id, target_id, requested_by, vigil_json, vigil_digest, proof_id, stop_epoch, \
                 status, started_at_ms, ends_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'watching', ?8, ?9)",
                params![
                    id,
                    wanted.id,
                    by.principal_id,
                    vigil.to_json(),
                    digest,
                    proof_id,
                    epoch,
                    by.now_ms,
                    by.now_ms + i64::from(vigil.minutes) * MINUTE_MS
                ],
            )?;
            // Tulisan yang ditunggu tidak ikut tercatat.
            let details = json!({
                "target_id": wanted.id, "action": vigil.action.key().as_str(), "vigil_digest": digest,
                "minutes": vigil.minutes,
            });
            self.note(&tx, Some(by), by.now_ms, "vigil.start", ("vigil", id), details)?;
            Ok(id.to_owned())
        })?;
        tx.commit()?;
        Ok(())
    }

    /// Yang terbaru, dengan yang masih berjalan lebih dulu.
    pub fn vigils(&self, count: usize) -> Result<Vec<VigilRun>, StoreError> {
        let mut statement = self.conn.prepare_cached(
            "SELECT id, vigil_json, status, code, seen_text, looks, started_at_ms, ends_at_ms, looked_at_ms, \
             ended_at_ms FROM vigils ORDER BY status = 'watching' DESC, started_at_ms DESC, id DESC LIMIT ?1",
        )?;
        let rows = statement.query_map([count], vigil_at)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Yang sedang berjalan, dengan yang paling lama tidak dilihat lebih dulu.
    pub fn watching(&self) -> Result<Vec<VigilRun>, StoreError> {
        watching(&self.conn)
    }

    /// Yang dinilai gerbang sebelum setiap kali melihat, dibaca ulang dari database.
    pub fn vigil_case(&self, id: &str) -> Result<VigilCase, StoreError> {
        let row = self.conn.query_row(
            "SELECT vigil_json, vigil_digest, proof_id, stop_epoch, started_at_ms, ends_at_ms FROM vigils \
             WHERE id = ?1 AND status = 'watching'",
            [id],
            |row| {
                let texts: (String, String, String) = (row.get(0)?, row.get(1)?, row.get(2)?);
                Ok((texts, row.get(3)?, row.get(4)?, row.get(5)?))
            },
        );
        let ((vigil, digest, proof_id), epoch, started_at_ms, ends_at_ms) =
            row.optional()?.ok_or(StoreError::InvalidState)?;
        let vigil = Vigil::read(&vigil).map_err(|_| StoreError::DamagedRow)?;
        let grant = targets(&self.conn)?.into_iter().find(|grant| grant.id == vigil.target.id);
        let grant = grant.ok_or(StoreError::Missing)?;
        Ok(VigilCase {
            id: id.to_owned(),
            vigil,
            digest: Digest::parse(&digest).ok_or(StoreError::DamagedRow)?,
            epoch,
            given: consent_of(&self.conn, &proof_id, started_at_ms)?,
            ends_at_ms,
            grant: Grant {
                is_enabled: grant.is_enabled,
                version: grant.version,
                app: grant.app,
                allowed: grant.allowed,
            },
        })
    }

    /// Gerbang terakhir sebelum tempatnya dilihat. Yang pernah tidak terlihat dianggap terlihat lagi.
    pub fn look_vigil(&self, scope: &StepScope, now_ms: i64) -> Result<(), StoreError> {
        let looked = self.conn.execute(
            "UPDATE vigils SET looks = looks + 1, looked_at_ms = ?2, code = NULL WHERE id = ?1 AND status = 'watching'",
            params![scope.run_id, now_ms],
        )?;
        if looked == 1 { Ok(()) } else { Err(StoreError::InvalidState) }
    }

    /// Tempatnya sedang tidak terlihat. `true` bila alasannya baru.
    pub fn miss_vigil(&self, id: &str, code: &str) -> Result<bool, StoreError> {
        let changed = self.conn.execute(
            "UPDATE vigils SET code = ?2 WHERE id = ?1 AND status = 'watching' AND code IS NOT ?2",
            [id, code],
        )?;
        Ok(changed > 0)
    }

    /// Mengakhiri satu pantauan yang masih berjalan.
    pub fn end_vigil(&self, id: &str, end: VigilEnd<'_>, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        self.close_vigil(&tx, None, id, end, now_ms)?;
        tx.commit()?;
        Ok(())
    }

    /// Dihentikan orangnya.
    pub fn stop_vigil(&self, by: &Actor<'_>, id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        self.close_vigil(&tx, Some(by), id, VigilEnd::Stopped(BY_PERSON), by.now_ms)?;
        tx.commit()?;
        Ok(())
    }

    /// Mengakhiri semuanya. Yang muncul selama tidak dilihat tidak bisa diketahui lagi.
    pub fn close_vigils(&self, code: &str, now_ms: i64) -> Result<usize, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let open = watching(&tx)?;
        for vigil in &open {
            self.close_vigil(&tx, None, &vigil.id, VigilEnd::Stopped(code), now_ms)?;
        }
        tx.commit()?;
        Ok(open.len())
    }

    fn close_vigil(
        &self,
        tx: &Connection,
        by: Option<&Actor<'_>>,
        id: &str,
        end: VigilEnd<'_>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let (status, code, seen) = match end {
            VigilEnd::Met(line) => (VigilStatus::Met, None, Some(line.chars().take(SEEN_CHARS).collect())),
            VigilEnd::Expired => (VigilStatus::Expired, None, None::<String>),
            VigilEnd::Stopped(code) => (VigilStatus::Stopped, Some(code), None),
        };
        let looks: Option<u32> = tx
            .query_row(
                "UPDATE vigils SET status = ?2, code = coalesce(?3, code), seen_text = ?4, ended_at_ms = ?5 \
                 WHERE id = ?1 AND status = 'watching' RETURNING looks",
                params![id, status.as_str(), code, seen, now_ms],
                |row| row.get(0),
            )
            .optional()?;
        let looks = looks.ok_or(StoreError::InvalidState)?;
        let details = json!({ "status": status.as_str(), "code": code, "looks": looks });
        self.note(tx, by, now_ms, "vigil.end", ("vigil", id), details)
    }
}

/// Baris yang cocok dihapus sesudah masa simpannya.
pub(crate) fn purge(tx: &Connection, now_ms: i64) -> Result<usize, StoreError> {
    Ok(tx.execute(
        "UPDATE vigils SET seen_text = NULL WHERE seen_text IS NOT NULL AND ended_at_ms < ?1",
        [now_ms - SEEN_TEXT_MS],
    )?)
}

fn watching(conn: &Connection) -> Result<Vec<VigilRun>, StoreError> {
    let mut statement = conn.prepare_cached(
        "SELECT id, vigil_json, status, code, seen_text, looks, started_at_ms, ends_at_ms, looked_at_ms, ended_at_ms \
         FROM vigils WHERE status = 'watching' ORDER BY coalesce(looked_at_ms, 0), id",
    )?;
    let rows = statement.query_map([], vigil_at)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn vigil_at(row: &Row<'_>) -> rusqlite::Result<VigilRun> {
    Ok(VigilRun {
        id: row.get(0)?,
        vigil: word(row, 1, |text| Vigil::read(text).ok())?,
        status: word(row, 2, VigilStatus::parse)?,
        code: row.get(3)?,
        seen: row.get(4)?,
        looks: row.get(5)?,
        started_at_ms: row.get(6)?,
        ends_at_ms: row.get(7)?,
        looked_at_ms: row.get(8)?,
        ended_at_ms: row.get(9)?,
    })
}
