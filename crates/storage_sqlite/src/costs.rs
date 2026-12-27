//! Harga, batas, dan cadangan biaya model cloud. Aturannya di `docs/06-security.md` bagian "Batas biaya".

use cosmus_domain::{
    automation::Purpose,
    cost::{CostLimits, Price},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::json;

use crate::{
    Actor, EgressRefusal, NewProof, Outcome, StoreError, Usage, Workspace, audit::Entry,
    automation::write_proof,
};

/// Objek bukti `enable_cloud` untuk batas biaya.
const LIMITS: &str = "cost_limits";

/// Yang terpakai dan batasnya. Panggilan yang pemakaiannya belum dilaporkan dihitung sebesar cadangannya.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Costs {
    pub today: i64,
    pub month: i64,
    pub limits: CostLimits,
}

impl Workspace {
    /// Berlaku mulai pengiriman berikutnya. Run yang sudah disetujui tidak perlu disetujui ulang.
    pub fn set_price(
        &self,
        by: &Actor<'_>,
        id: &str,
        version: i64,
        price: Price,
        proof: &NewProof<'_>,
    ) -> Result<(), StoreError> {
        let price = Price::new(price.input, price.output).ok_or(StoreError::InvalidConnection)?;
        let tx = self.conn.unchecked_transaction()?;
        self.connection_secret(id, version)?;
        let proof_id = write_proof(&tx, by, proof, Purpose::EnableCloud, id)?;
        write_price(&tx, id, price, &proof_id, by.now_ms)?;
        let entry = Entry {
            action: "model.price",
            subject: ("model_profile", Some(id)),
            outcome: Outcome::Allowed,
            details: json!({ "input": price.input, "output": price.output, "method": proof.method }),
        };
        self.audit(&tx, Some(by), by.now_ms, entry)?;
        tx.commit()?;
        Ok(())
    }

    /// Berlaku seketika, juga untuk run yang sudah menunggu.
    pub fn set_cost_limits(
        &self,
        by: &Actor<'_>,
        limits: CostLimits,
        proof: &NewProof<'_>,
    ) -> Result<(), StoreError> {
        if !limits.is_sensible() {
            return Err(StoreError::InvalidConnection);
        }
        let tx = self.conn.unchecked_transaction()?;
        let proof_id = write_proof(&tx, by, proof, Purpose::EnableCloud, LIMITS)?;
        tx.execute(
            "INSERT INTO cost_limits (slot, daily_micros, monthly_micros, proof_id, set_at_ms) \
             VALUES (1, ?1, ?2, ?3, ?4) ON CONFLICT (slot) DO UPDATE SET daily_micros = excluded.daily_micros, \
             monthly_micros = excluded.monthly_micros, proof_id = excluded.proof_id, set_at_ms = excluded.set_at_ms",
            params![limits.daily, limits.monthly, proof_id, by.now_ms],
        )?;
        let entry = Entry {
            action: "cost.limit",
            subject: ("workspace", None),
            outcome: Outcome::Allowed,
            details: json!({ "daily": limits.daily, "monthly": limits.monthly, "method": proof.method }),
        };
        self.audit(&tx, Some(by), by.now_ms, entry)?;
        tx.commit()?;
        Ok(())
    }

    pub fn costs(&self, now_ms: i64) -> Result<Costs, StoreError> {
        costs(&self.conn, now_ms)
    }

    /// Biaya terbesar sebuah permintaan bila dikirim sekarang, atau alasan ia ditahan. Tidak mencadangkan apa pun, jadi
    /// yang menentukan tetap pemeriksaan saat dikirim.
    pub fn most_cost(
        &self,
        profile_id: &str,
        (input_tokens, output_tokens): (i64, i64),
        now_ms: i64,
    ) -> Result<i64, StoreError> {
        Ok(quote(&self.conn, profile_id, (input_tokens, output_tokens), now_ms)?.1)
    }
}

impl Costs {
    fn refusal(&self, cost: i64) -> Option<EgressRefusal> {
        let is_over =
            |spent: i64, limit: Option<i64>| limit.is_some_and(|limit| spent.saturating_add(cost) > limit);
        match cost {
            0 => None,
            _ if is_over(self.today, self.limits.daily) => Some(EgressRefusal::DailyLimit),
            _ if is_over(self.month, self.limits.monthly) => Some(EgressRefusal::MonthlyLimit),
            _ => None,
        }
    }
}

pub(crate) fn write_price(
    tx: &Connection,
    profile_id: &str,
    price: Price,
    proof_id: &str,
    now_ms: i64,
) -> Result<(), StoreError> {
    tx.execute(
        "INSERT INTO model_prices (profile_id, input_micros, output_micros, proof_id, set_at_ms) \
         VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT (profile_id) DO UPDATE SET input_micros = excluded.input_micros, \
         output_micros = excluded.output_micros, proof_id = excluded.proof_id, set_at_ms = excluded.set_at_ms",
        params![profile_id, price.input, price.output, proof_id, now_ms],
    )?;
    Ok(())
}

/// Mencadangkan biaya terbesar panggilan ini, atau menolaknya. Harus di transaksi yang sama dengan pengirimannya, supaya
/// dua worker tidak memakai sisa batas yang sama.
pub(crate) fn reserve(
    tx: &Connection,
    run_id: &str,
    call_id: &str,
    input_tokens: i64,
    now_ms: i64,
) -> Result<(), StoreError> {
    let (profile_id, output_tokens): (String, i64) = tx.query_row(
        "SELECT model_profile_id, output_token_limit FROM task_runs WHERE id = ?1",
        [run_id],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    let (price, cost) = quote(tx, &profile_id, (input_tokens, output_tokens), now_ms)?;
    tx.execute(
        "INSERT INTO call_costs (call_id, input_micros, output_micros, reserved_micros, reserved_at_ms) \
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![call_id, price.input, price.output, cost, now_ms],
    )?;
    Ok(())
}

/// Mengganti cadangan dengan biaya dari pemakaian yang dilaporkan. Panggilan lokal tidak punya biaya.
pub(crate) fn settle_cost(tx: &Connection, call_id: &str, usage: &Usage) -> Result<(), StoreError> {
    let price = tx
        .query_row(
            "SELECT input_micros, output_micros FROM call_costs WHERE call_id = ?1",
            [call_id],
            price_at,
        )
        .optional()?;
    if let Some(price) = price {
        tx.execute(
            "UPDATE call_costs SET actual_micros = ?2 WHERE call_id = ?1",
            params![call_id, price.of(usage.input, usage.output)],
        )?;
    }
    Ok(())
}

fn quote(
    conn: &Connection,
    profile_id: &str,
    (input_tokens, output_tokens): (i64, i64),
    now_ms: i64,
) -> Result<(Price, i64), StoreError> {
    let price = "SELECT input_micros, output_micros FROM model_prices WHERE profile_id = ?1";
    let price = conn.query_row(price, [profile_id], price_at).optional()?.ok_or(EgressRefusal::NoPrice)?;
    let cost = price.of(input_tokens, output_tokens);
    match costs(conn, now_ms)?.refusal(cost) {
        Some(refusal) => Err(refusal.into()),
        None => Ok((price, cost)),
    }
}

fn price_at(row: &Row<'_>) -> rusqlite::Result<Price> {
    Ok(Price { input: row.get(0)?, output: row.get(1)? })
}

/// Hari dan bulannya menurut zona waktu perangkat ini, seperti yang dilihat orangnya.
fn costs(conn: &Connection, now_ms: i64) -> Result<Costs, StoreError> {
    let limits = conn
        .query_row("SELECT daily_micros, monthly_micros FROM cost_limits", [], |row| {
            Ok(CostLimits { daily: row.get(0)?, monthly: row.get(1)? })
        })
        .optional()?
        .unwrap_or_default();
    let (month, today) = conn.query_row(
        "WITH now AS (SELECT date(?1 / 1000, 'unixepoch', 'localtime') AS day), \
         spent AS (SELECT coalesce(actual_micros, reserved_micros) AS cost, \
           date(reserved_at_ms / 1000, 'unixepoch', 'localtime') AS day FROM call_costs \
           WHERE reserved_at_ms > ?1 - 2764800000) \
         SELECT coalesce(sum(cost), 0), coalesce(sum(cost) FILTER (WHERE spent.day = now.day), 0) \
         FROM spent, now WHERE substr(spent.day, 1, 7) = substr(now.day, 1, 7)",
        [now_ms],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(Costs { today, month, limits })
}
