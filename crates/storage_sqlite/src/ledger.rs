//! Panggilan model dan pemakaiannya. Jumlah hanya berasal dari laporan, tidak pernah dari perkiraan.

use cosmus_domain::{
    new_id,
    work::{Route, UsageState},
};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, ToSql, params};
use serde_json::json;

use crate::{Outcome, StoreError, Workspace, audit::Entry, costs::settle_cost, word, work::journal};

const ROWS: usize = 100;

/// Angka dari provider atau penghitung runtime. Cache dan penalaran sudah termasuk di dalam `input` dan `output`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Usage {
    pub input: i64,
    pub output: i64,
    pub cache_read: Option<i64>,
    pub cache_write: Option<i64>,
    pub reasoning: Option<i64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallEnd {
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recorded {
    New,
    /// Laporan yang sama datang lagi.
    Same,
    /// Laporan lain untuk panggilan yang sama. Yang pertama dipertahankan dan perbedaannya diaudit.
    Conflict,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub id: String,
    pub provider_key: String,
    pub scope: String,
    pub model_ref: String,
    pub usage_state: UsageState,
    pub input: Option<i64>,
    pub output: Option<i64>,
    /// Sepersejuta dolar. Selama pemakaiannya belum dilaporkan, ini cadangannya. `None` bila tidak ada harganya.
    pub cost: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerFilter {
    pub from_ms: Option<i64>,
    pub to_ms: Option<i64>,
    pub project_id: Option<String>,
    pub task_id: Option<String>,
    pub route: Option<Route>,
    pub model_ref: Option<String>,
    pub limit: usize,
}

impl Default for LedgerFilter {
    fn default() -> Self {
        Self {
            from_ms: None,
            to_ms: None,
            project_id: None,
            task_id: None,
            route: None,
            model_ref: None,
            limit: ROWS,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Ledger {
    pub input: i64,
    pub output: i64,
    pub total: i64,
    pub reported: i64,
    pub unknown: i64,
    /// Sepersejuta dolar, termasuk cadangan panggilan yang pemakaiannya belum dilaporkan.
    pub cost: i64,
    /// Run aturan lokal. Tidak memakai token.
    pub local_runs: i64,
    pub entries: Vec<LedgerEntry>,
    pub has_more: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LedgerEntry {
    pub run_id: String,
    pub task_id: String,
    pub task_title: String,
    pub agent_name: String,
    pub at_ms: i64,
    /// `None` untuk run aturan lokal.
    pub call: Option<Call>,
}

pub(crate) const CALL_COLUMNS: &str = "c.id, c.provider_key, c.provider_scope, c.model_ref, c.usage_state, u.input_tokens, u.output_tokens, \
     (SELECT coalesce(actual_micros, reserved_micros) FROM call_costs WHERE call_id = c.id)";

pub(crate) fn call_at(row: &Row<'_>, first: usize) -> rusqlite::Result<Call> {
    Ok(Call {
        id: row.get(first)?,
        provider_key: row.get(first + 1)?,
        scope: row.get(first + 2)?,
        model_ref: row.get(first + 3)?,
        usage_state: word(row, first + 4, UsageState::parse)?,
        input: row.get(first + 5)?,
        output: row.get(first + 6)?,
        cost: row.get(first + 7)?,
    })
}

/// Mencatat panggilan berikutnya dari run yang berjalan. Tanpa `scope`, region atau alamat koneksinya yang dicatat.
pub(crate) fn call_row(
    tx: &Connection,
    run_id: &str,
    scope: Option<&str>,
    now_ms: i64,
) -> Result<String, StoreError> {
    let id = new_id();
    let added = tx.execute(
        "INSERT INTO model_calls (id, run_id, ordinal, provider_key, provider_scope, model_ref, status, \
         usage_state, prepared_at_ms) \
         SELECT ?1, r.id, (SELECT count(*) + 1 FROM model_calls WHERE run_id = r.id), \
         iif(p.base_url IS NULL, p.provider_key, 'openai_compatible'), \
         coalesce(?3, p.region_key, p.base_url, 'default'), r.model_ref, 'prepared', 'pending', ?4 \
         FROM task_runs r JOIN model_profiles p ON p.id = r.model_profile_id WHERE r.id = ?2 AND r.status = 'running'",
        params![id, run_id, scope, now_ms],
    )?;
    if added == 1 { Ok(id) } else { Err(StoreError::InvalidState) }
}

/// Isi yang ditolak skema, bukan kegagalan disk atau kunci database.
pub(crate) fn is_constraint(error: &rusqlite::Error) -> bool {
    error.sqlite_error_code() == Some(ErrorCode::ConstraintViolation)
}

impl Workspace {
    /// Mencatat panggilan sebelum dikirim. Batas jumlahnya dijaga trigger. `scope` menyebut asal modelnya.
    pub fn prepare_call(&self, run_id: &str, scope: &str, now_ms: i64) -> Result<String, StoreError> {
        call_row(&self.conn, run_id, Some(scope), now_ms)
    }

    /// Dicatat sebelum isinya dikirim, sehingga pengiriman yang terputus tetap terlihat.
    pub fn dispatch_call(&self, call_id: &str, now_ms: i64) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE model_calls SET status = 'dispatched', dispatched_at_ms = ?2 WHERE id = ?1 AND status = 'prepared'",
            params![call_id, now_ms],
        )?;
        if changed == 1 { Ok(()) } else { Err(StoreError::InvalidState) }
    }

    /// Menutup panggilan. Tanpa laporan pemakaian, statusnya `unknown`.
    pub fn settle_call(
        &self,
        call_id: &str,
        end: CallEnd,
        usage: Option<&Usage>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        self.settle(call_id, end, usage, None, now_ms)
    }

    pub(crate) fn settle(
        &self,
        call_id: &str,
        end: CallEnd,
        usage: Option<&Usage>,
        response_id: Option<&str>,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let status = match end {
            CallEnd::Completed => "completed",
            CallEnd::Failed => "failed",
            CallEnd::Cancelled => "cancelled",
        };
        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE model_calls SET status = ?2, settled_at_ms = ?3, provider_response_id = ?4, \
             usage_state = CASE usage_state WHEN 'pending' THEN 'unknown' ELSE usage_state END \
             WHERE id = ?1 AND status = 'dispatched'",
            params![call_id, status, now_ms, response_id],
        )?;
        if changed == 0 {
            return Err(StoreError::InvalidState);
        }
        if let Some(usage) = usage {
            self.write_usage(&tx, call_id, usage, now_ms)?;
        }
        tx.commit()?;
        Ok(())
    }

    /// Laporan pemakaian, juga yang datang terlambat. Aman diulang.
    pub fn record_usage(&self, call_id: &str, usage: &Usage, now_ms: i64) -> Result<Recorded, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let recorded = self.write_usage(&tx, call_id, usage, now_ms)?;
        tx.commit()?;
        Ok(recorded)
    }

    fn write_usage(
        &self,
        tx: &Connection,
        call_id: &str,
        usage: &Usage,
        now_ms: i64,
    ) -> Result<Recorded, StoreError> {
        let known = tx
            .query_row(
                "SELECT input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, reasoning_tokens \
                 FROM usage_receipts WHERE call_id = ?1",
                [call_id],
                |row| {
                    Ok(Usage {
                        input: row.get(0)?,
                        output: row.get(1)?,
                        cache_read: row.get(2)?,
                        cache_write: row.get(3)?,
                        reasoning: row.get(4)?,
                    })
                },
            )
            .optional()?;
        if let Some(known) = known {
            if known == *usage {
                return Ok(Recorded::Same);
            }
            let entry = Entry {
                action: "usage.conflict",
                subject: ("model_call", Some(call_id)),
                outcome: Outcome::Failed,
                details: json!({}),
            };
            self.audit(tx, None, now_ms, entry)?;
            return Ok(Recorded::Conflict);
        }
        let raw = json!({
            "input_tokens": usage.input, "output_tokens": usage.output, "cache_read_tokens": usage.cache_read,
            "cache_write_tokens": usage.cache_write, "reasoning_tokens": usage.reasoning,
        });
        tx.execute(
            "INSERT INTO usage_receipts (call_id, source, input_tokens, output_tokens, cache_read_tokens, \
             cache_write_tokens, reasoning_tokens, raw_usage_json, recorded_at_ms) \
             SELECT c.id, CASE r.route WHEN 'cloud' THEN 'provider_reported' ELSE 'runtime_counted' END, \
             ?2, ?3, ?4, ?5, ?6, ?7, ?8 FROM model_calls c JOIN task_runs r ON r.id = c.run_id WHERE c.id = ?1",
            params![
                call_id,
                usage.input,
                usage.output,
                usage.cache_read,
                usage.cache_write,
                usage.reasoning,
                raw.to_string(),
                now_ms
            ],
        )?;
        let run_id: String = tx
            .query_row(
                "UPDATE model_calls SET usage_state = 'reported' WHERE id = ?1 RETURNING run_id",
                [call_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::Missing)?;
        settle_cost(tx, call_id, usage)?;
        let payload =
            json!({ "call_id": call_id, "input_tokens": usage.input, "output_tokens": usage.output });
        journal(tx, ("run", &run_id), "usage.receipt_committed", &payload, now_ms)?;
        Ok(Recorded::New)
    }

    /// Token kerja seluruh workspace, sama dengan jumlah tanpa saringan.
    pub fn work_tokens(&self) -> Result<i64, StoreError> {
        let sum = "SELECT coalesce(sum(total_tokens), 0) FROM usage_receipts";
        Ok(self.conn.query_row(sum, [], |row| row.get(0))?)
    }

    pub fn usage(&self, filter: &LedgerFilter) -> Result<Ledger, StoreError> {
        const AT: &str = "coalesce(c.dispatched_at_ms, r.started_at_ms)";
        let route = filter.route.map(Route::as_str);
        // Hanya syarat yang diisi yang ikut, supaya SQLite memakai indeks yang sesuai.
        let given: [(String, &dyn ToSql, bool); 6] = [
            ("r.project_id =".into(), &filter.project_id, filter.project_id.is_some()),
            ("r.task_id =".into(), &filter.task_id, filter.task_id.is_some()),
            ("r.route =".into(), &route, route.is_some()),
            ("c.model_ref =".into(), &filter.model_ref, filter.model_ref.is_some()),
            (format!("{AT} >="), &filter.from_ms, filter.from_ms.is_some()),
            (format!("{AT} <"), &filter.to_ms, filter.to_ms.is_some()),
        ];
        let mut conditions =
            vec!["(r.route = 'rules' AND r.started_at_ms IS NOT NULL OR c.id IS NOT NULL)".to_owned()];
        let mut values: Vec<&dyn ToSql> = Vec::new();
        for (test, value, _) in given.iter().filter(|(_, _, is_given)| *is_given) {
            values.push(*value);
            conditions.push(format!("{test} ?{}", values.len()));
        }
        let from = format!(
            "FROM task_runs r LEFT JOIN model_calls c ON c.run_id = r.id AND c.dispatched_at_ms IS NOT NULL \
             LEFT JOIN usage_receipts u ON u.call_id = c.id LEFT JOIN call_costs k ON k.call_id = c.id WHERE {}",
            conditions.join(" AND ")
        );
        let mut ledger = self.conn.query_row(
            &format!(
                "SELECT coalesce(sum(u.input_tokens), 0), coalesce(sum(u.output_tokens), 0), \
                 coalesce(sum(u.total_tokens), 0), count(u.call_id), count(c.id) - count(u.call_id), \
                 count(*) - count(c.id), coalesce(sum(coalesce(k.actual_micros, k.reserved_micros)), 0) {from}"
            ),
            &*values,
            |row| {
                Ok(Ledger {
                    input: row.get(0)?,
                    output: row.get(1)?,
                    total: row.get(2)?,
                    reported: row.get(3)?,
                    unknown: row.get(4)?,
                    local_runs: row.get(5)?,
                    cost: row.get(6)?,
                    ..Ledger::default()
                })
            },
        )?;
        // Yang ditampilkan dipilih dulu, baru nama tugas dan agennya dibaca.
        let mut statement = self.conn.prepare(&format!(
            "WITH shown AS MATERIALIZED ( \
               SELECT r.id AS run, c.id AS call, {AT} AS at {from} ORDER BY {AT} DESC, r.id DESC, c.ordinal DESC LIMIT {}) \
             SELECT r.id, t.id, t.title, a.display_name, shown.at, {CALL_COLUMNS} FROM shown \
             JOIN task_runs r ON r.id = shown.run JOIN tasks t ON t.id = r.task_id JOIN agents a ON a.id = r.agent_id \
             LEFT JOIN model_calls c ON c.id = shown.call LEFT JOIN usage_receipts u ON u.call_id = c.id \
             ORDER BY shown.at DESC, r.id DESC, c.ordinal DESC",
            filter.limit + 1
        ))?;
        let rows = statement.query_map(&*values, |row| {
            let is_call = row.get::<_, Option<String>>(5)?.is_some();
            Ok(LedgerEntry {
                run_id: row.get(0)?,
                task_id: row.get(1)?,
                task_title: row.get(2)?,
                agent_name: row.get(3)?,
                at_ms: row.get(4)?,
                call: if is_call { Some(call_at(row, 5)?) } else { None },
            })
        })?;
        ledger.entries = rows.collect::<Result<_, _>>()?;
        ledger.has_more = ledger.entries.len() > filter.limit;
        ledger.entries.truncate(filter.limit);
        Ok(ledger)
    }
}
