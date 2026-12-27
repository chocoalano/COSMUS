//! Peserta, bukti persetujuan, dan riwayat lisensi uji coba di `pilot.db`. Aturannya ada di
//! `docs/12-pilot-macos.md`.
//!
//! File ini terpisah dari registry dan tidak pernah ikut cadangan workspace.

use std::path::Path;

use cosmus_domain::new_id;
use cosmus_pilot::{Claims, Consent, Decision, Document, Evidence, Organization, Participant, hex_digest};
use cosmus_secure_store::{Vault, database_key};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::{Finish, Outcome, Registry, StoreError, Workspace, connection, word};

pub(crate) const MIGRATIONS: &[&str] = &[include_str!("../migrations/pilot/0001_awal.sql")];

pub struct PilotStore {
    conn: Connection,
}

/// Satu langkah pengiriman bukti. Diterimanya bukti tidak dicatat di sini, karena yang membuktikannya adalah lisensi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryStep {
    Saved,
    SaveFailed,
    ChatOpened,
    ChatFailed,
}

impl DeliveryStep {
    const ALL: [Self; 4] = [Self::Saved, Self::SaveFailed, Self::ChatOpened, Self::ChatFailed];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Saved => "saved",
            Self::SaveFailed => "save_failed",
            Self::ChatOpened => "chat_opened",
            Self::ChatFailed => "chat_failed",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|step| step.as_str() == text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConsentEntry {
    pub id: String,
    pub decision: Decision,
    pub decided_at_ms: i64,
    pub terms_version: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LicenseEntry {
    pub id: String,
    pub consent_id: String,
    pub starts_at_ms: i64,
    pub expires_at_ms: i64,
    pub activated_at_ms: i64,
    /// `None` selama masih aktif.
    pub ended: Option<(String, i64)>,
    pub erased_at_ms: Option<i64>,
}

impl PilotStore {
    pub fn open(data_dir: &Path, vault: &dyn Vault, now_ms: i64) -> Result<Self, StoreError> {
        let path = data_dir.join("pilot.db");
        let key = database_key(vault, "pilot", &path)?;
        connection::prepare_dir(data_dir)?;
        let conn = connection::open(&path, &key)?;
        connection::migrate(&conn, MIGRATIONS)?;
        conn.execute(
            "INSERT OR IGNORE INTO installation (slot, id, created_at_ms) VALUES (1, ?1, ?2)",
            params![new_id(), now_ms],
        )?;
        Ok(Self { conn })
    }

    pub fn connection(&self) -> &Connection {
        &self.conn
    }

    /// Dibuat sekali di perangkat ini, dan dipakai bila lisensinya dibatasi per perangkat.
    pub fn installation_id(&self) -> Result<String, StoreError> {
        Ok(self.conn.query_row("SELECT id FROM installation", [], |row| row.get(0))?)
    }

    pub fn participant(&self) -> Result<Option<Participant>, StoreError> {
        let read = |row: &Row<'_>| participant(row, 0);
        let sql = "SELECT id, name, organization, capacity FROM participant";
        Ok(self.conn.query_row(sql, [], read).optional()?)
    }

    pub fn save_participant(&self, participant: &Participant, now_ms: i64) -> Result<(), StoreError> {
        let organization = participant.organization.as_ref();
        self.conn.execute(
            "INSERT INTO participant (slot, id, name, organization, capacity, updated_at_ms) \
             VALUES (1, ?1, ?2, ?3, ?4, ?5) ON CONFLICT (slot) DO UPDATE SET id = excluded.id, \
             name = excluded.name, organization = excluded.organization, capacity = excluded.capacity, \
             updated_at_ms = excluded.updated_at_ms",
            params![
                participant.id,
                participant.name,
                organization.map(|organization| &organization.name),
                organization.map(|organization| &organization.capacity),
                now_ms
            ],
        )?;
        Ok(())
    }

    /// Menyimpan keputusan bersama PDF-nya dalam satu transaksi, lalu membacanya lagi.
    pub fn keep(&self, evidence: &Evidence) -> Result<(), StoreError> {
        let consent = &evidence.consent;
        let organization = consent.participant.organization.as_ref();
        self.conn.execute(
            "INSERT INTO consents (id, participant_id, name, organization, capacity, decision, decided_at_ms, \
             terms_version, terms_effective, terms_text, privacy_version, privacy_effective, privacy_text, \
             app_version, record_sha256, pdf, pdf_sha256) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
            params![
                consent.id,
                consent.participant.id,
                consent.participant.name,
                organization.map(|organization| &organization.name),
                organization.map(|organization| &organization.capacity),
                consent.decision.as_str(),
                consent.decided_at_ms,
                consent.terms.version,
                consent.terms.effective,
                consent.terms.text,
                consent.privacy.version,
                consent.privacy.effective,
                consent.privacy.text,
                consent.app_version,
                consent.digest(),
                evidence.pdf,
                evidence.pdf_sha256
            ],
        )?;
        if self.evidence(&consent.id)? == *evidence { Ok(()) } else { Err(StoreError::DamagedRow) }
    }

    /// Keputusan yang terakhir lebih dulu.
    pub fn consents(&self) -> Result<Vec<ConsentEntry>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT id, decision, decided_at_ms, terms_version FROM consents ORDER BY seq DESC")?;
        let rows = statement.query_map([], |row| {
            Ok(ConsentEntry {
                id: row.get(0)?,
                decision: word(row, 1, Decision::parse)?,
                decided_at_ms: row.get(2)?,
                terms_version: row.get(3)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Bukti yang sama persis seperti saat dibuat. Isi yang tidak lagi cocok dengan sidik jarinya ditolak.
    pub fn evidence(&self, id: &str) -> Result<Evidence, StoreError> {
        let read = |row: &Row<'_>| {
            let document = |at: usize| {
                Ok::<_, rusqlite::Error>(Document {
                    version: row.get(at)?,
                    effective: row.get(at + 1)?,
                    text: row.get(at + 2)?,
                })
            };
            let consent = Consent {
                id: row.get(0)?,
                participant: participant(row, 1)?,
                decision: word(row, 5, Decision::parse)?,
                decided_at_ms: row.get(6)?,
                terms: document(7)?,
                privacy: document(10)?,
                app_version: row.get(13)?,
            };
            let evidence = Evidence { consent, pdf: row.get(15)?, pdf_sha256: row.get(16)? };
            Ok((evidence, row.get::<_, String>(14)?))
        };
        let sql = "SELECT id, participant_id, name, organization, capacity, decision, decided_at_ms, \
                   terms_version, terms_effective, terms_text, privacy_version, privacy_effective, privacy_text, \
                   app_version, record_sha256, pdf, pdf_sha256 FROM consents WHERE id = ?1";
        let found = self.conn.query_row(sql, [id], read).optional()?;
        let (evidence, digest) = found.ok_or(StoreError::Missing)?;
        let is_whole =
            evidence.consent.digest() == digest && hex_digest(&evidence.pdf) == evidence.pdf_sha256;
        if is_whole { Ok(evidence) } else { Err(StoreError::DamagedRow) }
    }

    pub fn delivered(&self, consent_id: &str, step: DeliveryStep, now_ms: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO deliveries (consent_id, step, at_ms) VALUES (?1, ?2, ?3)",
            params![consent_id, step.as_str(), now_ms],
        )?;
        Ok(())
    }

    /// Langkah yang terakhir lebih dulu.
    pub fn deliveries(&self, consent_id: &str) -> Result<Vec<(DeliveryStep, i64)>, StoreError> {
        let mut statement = self
            .conn
            .prepare("SELECT step, at_ms FROM deliveries WHERE consent_id = ?1 ORDER BY seq DESC")?;
        let rows =
            statement.query_map([consent_id], |row| Ok((word(row, 0, DeliveryStep::parse)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Mencatat lisensi yang mulai dipakai. Lisensi yang sedang aktif berakhir karena diganti.
    pub fn activate(&self, claims: &Claims, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE licenses SET state = 'ended', reason = 'replaced', ended_at_ms = ?1, erased_at_ms = ?1 \
             WHERE state = 'active' AND id <> ?2",
            params![now_ms, claims.id],
        )?;
        tx.execute(
            "INSERT INTO licenses (id, consent_id, starts_at_ms, expires_at_ms, issued_at_ms, activated_at_ms, state) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'active') ON CONFLICT (id) DO NOTHING",
            params![
                claims.id,
                claims.evidence_id,
                claims.starts_at_ms,
                claims.expires_at_ms,
                claims.issued_at_ms,
                now_ms
            ],
        )?;
        let is_active: bool =
            tx.query_row("SELECT state = 'active' FROM licenses WHERE id = ?1", [&claims.id], |row| {
                row.get(0)
            })?;
        if !is_active {
            return Err(StoreError::InvalidState);
        }
        tx.commit()?;
        Ok(())
    }

    /// Tidak berbuat apa-apa bila lisensinya sudah berakhir.
    pub fn end_license(&self, id: &str, reason: &str, now_ms: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE licenses SET state = 'ended', reason = ?2, ended_at_ms = ?3 WHERE id = ?1 AND state = 'active'",
            params![id, reason, now_ms],
        )?;
        Ok(())
    }

    /// Vault sudah dibaca ulang dan tidak lagi memuat lisensi yang berakhir.
    pub fn license_erased(&self, now_ms: i64) -> Result<(), StoreError> {
        self.conn.execute(
            "UPDATE licenses SET erased_at_ms = ?1 WHERE state = 'ended' AND erased_at_ms IS NULL",
            [now_ms],
        )?;
        Ok(())
    }

    /// Yang terakhir dipakai lebih dulu.
    pub fn licenses(&self) -> Result<Vec<LicenseEntry>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id, consent_id, starts_at_ms, expires_at_ms, activated_at_ms, reason, ended_at_ms, erased_at_ms \
             FROM licenses ORDER BY rowid DESC",
        )?;
        let rows = statement.query_map([], |row| {
            let (reason, at): (Option<String>, Option<i64>) = (row.get(5)?, row.get(6)?);
            Ok(LicenseEntry {
                id: row.get(0)?,
                consent_id: row.get(1)?,
                starts_at_ms: row.get(2)?,
                expires_at_ms: row.get(3)?,
                activated_at_ms: row.get(4)?,
                ended: reason.zip(at),
                erased_at_ms: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

fn participant(row: &Row<'_>, at: usize) -> rusqlite::Result<Participant> {
    let organization: Option<String> = row.get(at + 2)?;
    let capacity: Option<String> = row.get(at + 3)?;
    Ok(Participant {
        id: row.get(at)?,
        name: row.get(at + 1)?,
        organization: organization.zip(capacity).map(|(name, capacity)| Organization { name, capacity }),
    })
}

impl Registry {
    /// Peristiwa uji coba di rantai audit perangkat. Isinya hanya ID dan status, tidak pernah kode lisensi.
    pub fn record_pilot(
        &self,
        action: &str,
        outcome: Outcome,
        details: serde_json::Value,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        self.record(&tx, None, None, action, outcome, details, now_ms)?;
        Ok(tx.commit()?)
    }
}

impl Workspace {
    /// Membawa semua pekerjaan ke keadaan aman sebelum aksesnya ditutup: yang berjalan ditandai terputus, yang masih
    /// antre dibatalkan, dan tidak ada yang dikirim ulang.
    pub fn wind_down(&self, epoch: i64, now_ms: i64) -> Result<(), StoreError> {
        self.recover_runs(now_ms)?;
        self.recover_flows(epoch, now_ms)?;
        let tx = self.conn.unchecked_transaction()?;
        let queued: Vec<String> = tx
            .prepare("SELECT id FROM task_runs WHERE status = 'queued'")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for id in &queued {
            self.close_queued(&tx, id, &Finish::Cancelled, now_ms)?;
        }
        Ok(tx.commit()?)
    }
}
