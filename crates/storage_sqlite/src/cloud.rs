//! Koneksi provider, izin cloud, dan pengiriman yang disetujui. Aturannya di `docs/06-security.md` bagian
//! "Persetujuan pengiriman ke cloud".

use cosmus_domain::{
    address::BaseUrl,
    automation::Purpose,
    cost::Price,
    new_id,
    work::{Ability, Provider, Region, Role, Route},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::{
    Actor, CallEnd, Job, NewProof, Outcome, RunRequest, StoreError, Usage, Workspace,
    audit::Entry,
    automation::write_proof,
    costs::{reserve, write_price},
    ledger::{call_row, is_constraint},
    word,
    work::{journal, read_job},
};

/// Objek bukti `enable_cloud` untuk izin ruang kerja. Untuk sebuah koneksi, objeknya ID koneksi itu.
const WHOLE_WORKSPACE: &str = "workspace";

/// Tempat sebuah model cloud berjalan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloudModel {
    pub provider: Provider,
    pub region: Option<Region>,
    /// Hanya untuk layanan yang kompatibel dengan OpenAI.
    pub base: Option<BaseUrl>,
}

#[derive(Debug, Clone)]
pub struct NewConnection<'a> {
    pub provider: Provider,
    pub region: Option<Region>,
    pub base: Option<BaseUrl>,
    pub model_ref: &'a str,
    /// Nama entri di vault OS, bukan kuncinya.
    pub secret_ref: &'a str,
    pub price: Price,
}

/// Alasan sebuah run tidak dikirim. Tidak ada yang keluar dari perangkat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EgressRefusal {
    #[error("ruang kerja ini tidak mengizinkan model cloud")]
    CloudOff,
    #[error("pengiriman ini tidak disetujui atau persetujuannya dicabut")]
    NotApproved,
    #[error("persetujuan pengiriman sudah lewat 30 menit")]
    Expired,
    #[error("isi yang akan dikirim berbeda dari yang disetujui")]
    Changed,
    #[error("peminta run tidak lagi berhak mengirimnya")]
    Forbidden,
    #[error("koneksi model diputus atau diubah setelah run disetujui")]
    ConnectionChanged,
    #[error("batas panggilan run ini sudah tercapai")]
    NoCallsLeft,
    #[error("harga modelnya belum diisi, jadi biayanya tidak bisa diperkirakan")]
    NoPrice,
    #[error("batas biaya hari ini tidak cukup untuk permintaan ini")]
    DailyLimit,
    #[error("batas biaya bulan ini tidak cukup untuk permintaan ini")]
    MonthlyLimit,
}

// Koneksi

impl Workspace {
    /// `proof` adalah bukti kehadiran untuk tujuan dan model ini, dan tersimpan bersama koneksinya.
    pub fn connect_model(
        &self,
        by: &Actor<'_>,
        new: &NewConnection<'_>,
        proof: &NewProof<'_>,
    ) -> Result<String, StoreError> {
        let is_known_shape = new.provider.accepts(new.region, new.base.as_ref());
        if !is_known_shape || !new.provider.names(new.model_ref) || new.secret_ref.is_empty() {
            return Err(StoreError::InvalidConnection);
        }
        let price = Price::new(new.price.input, new.price.output).ok_or(StoreError::InvalidConnection)?;
        let (region, base) = (new.region.map(Region::as_str), new.base.as_ref().map(ToString::to_string));
        // Bentuk permintaannya milik OpenAI. Yang membedakan layanannya adalah alamat dasarnya.
        let provider = if base.is_some() { Provider::OpenAi } else { new.provider };
        let tx = self.conn.unchecked_transaction()?;
        let is_known = tx
            .prepare(
                "SELECT 1 FROM model_profiles WHERE active = 1 AND provider_key = ?1 AND region_key IS ?2 \
                 AND model_ref = ?3 AND base_url IS ?4",
            )?
            .exists(params![provider.as_str(), region, new.model_ref, base])?;
        if is_known {
            return Err(StoreError::AlreadyConnected);
        }
        let id = new_id();
        let proof_id = write_proof(&tx, by, proof, Purpose::EnableCloud, &id)?;
        tx.execute(
            "INSERT INTO model_profiles (id, title, route, provider_key, model_ref, secret_ref, region_key, \
             parameters_json, updated_at_ms, base_url, proof_id) \
             VALUES (?1, ?2, 'cloud', ?3, ?2, ?4, ?5, '{}', ?6, ?7, ?8)",
            params![id, new.model_ref, provider.as_str(), new.secret_ref, region, by.now_ms, base, proof_id],
        )?;
        write_price(&tx, &id, price, &proof_id, by.now_ms)?;
        let details = json!({
            "provider": new.provider.as_str(), "region": region, "base": base, "method": proof.method,
            "input": price.input, "output": price.output,
        });
        self.audit(&tx, Some(by), by.now_ms, about("model.connect", &id, Outcome::Allowed, details))?;
        tx.commit()?;
        Ok(id)
    }

    /// Nama entri kuncinya di vault. Hanya untuk koneksi aktif yang belum berubah sejak dilihat.
    pub fn connection_secret(&self, id: &str, version: i64) -> Result<String, StoreError> {
        let (secret, current): (String, i64) = self
            .conn
            .query_row(
                "SELECT secret_ref, version FROM model_profiles WHERE id = ?1 AND active = 1 AND route = 'cloud'",
                [id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?
            .ok_or(StoreError::Missing)?;
        if current == version { Ok(secret) } else { Err(StoreError::VersionConflict) }
    }

    /// Run yang sudah disetujui dengan koneksi ini tidak akan dikirim.
    pub fn disconnect_model(&self, by: &Actor<'_>, id: &str, version: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        self.connection_secret(id, version)?;
        tx.execute(
            "UPDATE model_profiles SET active = 0, version = version + 1, updated_at_ms = ?2 WHERE id = ?1",
            params![id, by.now_ms],
        )?;
        self.audit(&tx, Some(by), by.now_ms, about("model.disconnect", id, Outcome::Allowed, json!({})))?;
        tx.commit()?;
        Ok(())
    }

    /// Hasil pemeriksaan sambungan. `code` kosong bila berhasil.
    pub fn record_check(&self, by: &Actor<'_>, id: &str, code: Option<&str>) -> Result<(), StoreError> {
        let outcome = if code.is_none() { Outcome::Allowed } else { Outcome::Failed };
        self.audit(
            &self.conn,
            Some(by),
            by.now_ms,
            about("model.check", id, outcome, json!({ "code": code })),
        )
    }
}

// Izin cloud

impl Workspace {
    pub fn is_cloud_allowed(&self) -> Result<bool, StoreError> {
        let mode: Option<String> = self
            .conn
            .query_row("SELECT egress_mode FROM workspace_preferences", [], |row| row.get(0))
            .optional()?;
        Ok(mode.as_deref() == Some("cloud_allowed"))
    }

    /// Koneksi yang dipakai run cloud terakhir.
    pub fn last_cloud_profile(&self) -> Result<Option<String>, StoreError> {
        let last = "SELECT model_profile_id FROM task_runs WHERE route = 'cloud' \
                    ORDER BY queued_at_ms DESC, id DESC LIMIT 1";
        Ok(self.conn.query_row(last, [], |row| row.get(0)).optional()?)
    }

    pub fn allow_cloud(&self, by: &Actor<'_>, proof: &NewProof<'_>) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let proof_id = write_proof(&tx, by, proof, Purpose::EnableCloud, WHOLE_WORKSPACE)?;
        let changed = tx.execute(
            "UPDATE workspace_preferences SET egress_mode = 'cloud_allowed', cloud_proof_id = ?1, \
             version = version + 1, updated_at_ms = ?2",
            params![proof_id, by.now_ms],
        )?;
        if changed == 0 {
            return Err(StoreError::Missing);
        }
        self.audit(&tx, Some(by), by.now_ms, about_cloud("cloud.allow", json!({ "method": proof.method })))?;
        tx.commit()?;
        Ok(())
    }

    /// Persetujuan yang belum selesai dipakai ikut dicabut, sehingga tidak hidup lagi saat cloud diizinkan kembali.
    pub fn forbid_cloud(&self, by: &Actor<'_>) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE workspace_preferences SET egress_mode = 'local_only', cloud_proof_id = NULL, \
             version = version + 1, updated_at_ms = ?1",
            [by.now_ms],
        )?;
        let revoked = tx.execute(
            "UPDATE egress_approvals SET revoked_at_ms = ?1 WHERE revoked_at_ms IS NULL \
             AND run_id IN (SELECT id FROM task_runs WHERE status IN ('queued','running'))",
            [by.now_ms],
        )?;
        self.audit(&tx, Some(by), by.now_ms, about_cloud("cloud.forbid", json!({ "revoked": revoked })))?;
        tx.commit()?;
        Ok(())
    }
}

// Pengiriman

impl Workspace {
    /// Isi run ini bila dijalankan sekarang. Memakai jalur yang sama dengan `start_run`, lalu dibatalkan seluruhnya.
    pub fn preview_run(&self, by: &Actor<'_>, request: &RunRequest<'_>) -> Result<Job, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let id = self.enqueue(&tx, by, request, None)?;
        let job = read_job(&tx, &id)?;
        tx.rollback()?;
        Ok(job)
    }

    /// Apakah pratinjau dengan ID ini sudah menjadi run milik peminta yang sama.
    pub fn has_run(&self, by: &Actor<'_>, run_id: &str) -> Result<bool, StoreError> {
        let mut statement =
            self.conn.prepare("SELECT 1 FROM task_runs WHERE id = ?1 AND requested_by = ?2")?;
        Ok(statement.exists([run_id, by.principal_id])?)
    }

    /// Mengambil run cloud terlama milik peminta yang sedang masuk. Run orang lain menunggu orangnya. Dengan
    /// `only_from_chat`, yang disetujui di komputernya juga menunggu, karena aplikasinya sedang terkunci.
    pub fn claim_cloud_run(&self, by: &Actor<'_>, only_from_chat: bool) -> Result<Option<Job>, StoreError> {
        self.claim(&[Route::Cloud], false, Some(by.principal_id), only_from_chat, by.now_ms)
    }

    /// Memeriksa semua syarat dan menandai panggilannya terkirim dalam satu transaksi. `digest` dihitung dari
    /// permintaan yang benar-benar akan dikirim, dan `input_tokens` batas atas token masukannya. Dengan
    /// `only_from_chat`, persetujuannya harus dari tombol di chat. Mengembalikan ID panggilan.
    pub fn dispatch_cloud_call(
        &self,
        by: &Actor<'_>,
        run_id: &str,
        digest: &str,
        input_tokens: i64,
        only_from_chat: bool,
    ) -> Result<String, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let id = self.admit(&tx, by, (run_id, digest), input_tokens, only_from_chat)?;
        tx.execute(
            "UPDATE model_calls SET status = 'dispatched', dispatched_at_ms = ?2 WHERE id = ?1",
            params![id, by.now_ms],
        )?;
        self.note_sent(&tx, by, run_id, &id, digest)?;
        tx.commit()?;
        Ok(id)
    }

    /// Satu-satunya jalan ke sebuah panggilan cloud. Semua syaratnya diperiksa, lalu panggilannya dicatat bersama
    /// cadangan biayanya. `approved` harus digest yang disetujui orangnya.
    pub(crate) fn admit(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        (run_id, approved): (&str, &str),
        input_tokens: i64,
        only_from_chat: bool,
    ) -> Result<String, StoreError> {
        if let Some(refusal) = self.egress_refusal(tx, by, run_id, approved, only_from_chat)? {
            return Err(refusal.into());
        }
        let call = call_row(tx, run_id, None, by.now_ms)?;
        reserve(tx, run_id, &call, input_tokens, by.now_ms)?;
        Ok(call)
    }

    /// Syarat pertama yang tidak terpenuhi untuk satu pengiriman, selain biayanya.
    fn egress_refusal(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        run_id: &str,
        approved: &str,
        only_from_chat: bool,
    ) -> Result<Option<EgressRefusal>, StoreError> {
        let refusal = tx
            .query_row(
                "SELECT r.egress_digest, w.egress_mode = 'cloud_allowed', m.active, m.role, \
                 p.active = 1 AND p.version = r.profile_version, \
                 e.revoked_at_ms IS NULL AND e.principal_id = ?2 AND (e.proof_id IS NOT NULL AND NOT ?4 OR EXISTS ( \
                   SELECT 1 FROM chat_buttons b JOIN chat_managers g ON g.pairing_id = b.pairing_id \
                   WHERE b.act = 'send_cloud' AND b.subject_id = r.id AND b.subject_digest = e.egress_digest \
                   AND b.used_at_ms = e.approved_at_ms)), \
                 ?3 BETWEEN e.approved_at_ms AND e.expires_at_ms, \
                 (SELECT count(*) FROM model_calls WHERE run_id = r.id) < r.max_model_calls \
                 FROM task_runs r JOIN workspace_members m ON m.principal_id = r.requested_by \
                 JOIN model_profiles p ON p.id = r.model_profile_id JOIN workspace_preferences w \
                 JOIN egress_approvals e ON e.run_id = r.id AND e.egress_digest = r.egress_digest \
                 WHERE r.id = ?1 AND r.status = 'running' AND r.route = 'cloud'",
                params![run_id, by.principal_id, by.now_ms, only_from_chat],
                |row| {
                    let is_member = row.get(2)? && word(row, 3, Role::parse)?.can(Ability::ChangeWork);
                    let checks = [
                        (row.get::<_, String>(0)? == approved, EgressRefusal::Changed),
                        (row.get(1)?, EgressRefusal::CloudOff),
                        (is_member, EgressRefusal::Forbidden),
                        (row.get(4)?, EgressRefusal::ConnectionChanged),
                        (row.get(5)?, EgressRefusal::NotApproved),
                        (row.get(6)?, EgressRefusal::Expired),
                        (row.get(7)?, EgressRefusal::NoCallsLeft),
                    ];
                    Ok(checks.into_iter().find(|(is_met, _)| !is_met).map(|(_, refusal)| refusal))
                },
            )
            .optional()?
            .ok_or(StoreError::InvalidState)?;
        Ok(refusal)
    }

    pub(crate) fn note_sent(
        &self,
        tx: &Connection,
        by: &Actor<'_>,
        run_id: &str,
        id: &str,
        digest: &str,
    ) -> Result<(), StoreError> {
        let entry = Entry {
            action: "cloud.send",
            subject: ("run", Some(run_id)),
            outcome: Outcome::Allowed,
            details: json!({ "call_id": id, "egress_digest": digest }),
        };
        self.audit(tx, Some(by), by.now_ms, entry)?;
        journal(tx, ("run", run_id), "run.sent", &json!({ "call_id": id }), by.now_ms)
    }

    /// Menutup panggilan cloud. Laporan yang tidak masuk akal atau ID jawaban yang sudah pernah dipakai membuat
    /// pemakaiannya `unknown`, bukan membiarkan panggilannya terbuka.
    pub fn settle_cloud_call(
        &self,
        call_id: &str,
        end: CallEnd,
        usage: Option<&Usage>,
        response_id: Option<&str>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        match self.settle(call_id, end, usage, response_id, now_ms) {
            Err(StoreError::Database(error)) if is_constraint(&error) => {
                self.settle(call_id, end, None, None, now_ms)?;
                let entry = Entry {
                    action: "usage.unusable",
                    subject: ("model_call", Some(call_id)),
                    outcome: Outcome::Failed,
                    details: json!({}),
                };
                self.audit(&self.conn, None, now_ms, entry)
            }
            settled => settled,
        }
    }
}

fn about<'a>(action: &'a str, profile_id: &'a str, outcome: Outcome, details: Value) -> Entry<'a> {
    Entry { action, subject: ("model_profile", Some(profile_id)), outcome, details }
}

fn about_cloud(action: &str, details: Value) -> Entry<'_> {
    Entry { action, subject: ("workspace", None), outcome: Outcome::Allowed, details }
}
