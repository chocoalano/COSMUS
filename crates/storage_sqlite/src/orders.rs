//! Perintah membaca dari chat yang mengelola tim. Perintahnya terikat pada satu tugas dan disimpan sampai bisa
//! dikerjakan. Untuk aplikasi yang boleh langsung dibaca, perintah itu juga persetujuannya. Aturannya di
//! `docs/06-security.md` bagian "Langsung baca".

use cosmus_approval::{Denied, Plan};
use cosmus_domain::{automation::Channel, errand::wants_reply};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::{
    Actor, Lack, StoreError, Verdict, Workspace, automation::Asker, chat::managing, reports::lack_of,
    work::stored_task,
};

/// Sesudah ini perintahnya harus diberikan lagi. Database memeriksanya juga.
const ORDER_MS: i64 = 24 * 60 * 60 * 1000;
/// Berapa kali satu perintah dicoba, termasuk yang pertama.
const TRIES: i64 = 3;
/// Alasan berhenti yang bisa hilang sendiri. Yang dihentikan atau ditolak orangnya tidak dicoba lagi.
const PASSING: &str = "('target_moved','target_covered','target_missing','target_changed','target_disabled', \
                       'element_missing','element_ambiguous','device_locked','permission_missing','screen_permission_missing', \
                       'session_not_fresh','unanswered','withdrawn','restarted','paused')";

/// Perintah yang belum punya bacaan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Order {
    pub task_id: String,
    pub ordered_at_ms: i64,
    /// Judul dan instruksi tugasnya.
    pub text: String,
    /// Kosong bila tidak ada aplikasi yang dikenal di tugasnya.
    pub lack: Option<Lack>,
    /// Ditulis orangnya sendiri, bukan lahir dari hasil agen.
    pub is_own: bool,
    /// Percakapan yang harus dibalas sudah dicari, dan ini sebabnya tidak dibuka. Mencarinya lagi tidak menolong sebelum
    /// orangnya menjawab.
    pub unfound: Option<Unfound>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unfound {
    Missing,
    Several,
}

impl Unfound {
    fn parse(code: &str) -> Option<Self> {
        match code {
            "element_missing" => Some(Self::Missing),
            "element_ambiguous" => Some(Self::Several),
            _ => None,
        }
    }
}

impl Workspace {
    /// Mencatat bahwa orangnya meminta tugas ini dikerjakan dengan isi aplikasinya.
    pub fn order_reading(&self, by: &Actor<'_>, task_id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let chat = managing(&tx, by)?;
        tx.execute("DELETE FROM chat_orders WHERE task_id = ?1", [task_id])?;
        tx.execute(
            "INSERT INTO chat_orders (task_id, pairing_id, proof_id, ordered_at_ms) \
             SELECT ?1, pairing_id, proof_id, ?3 FROM chat_managers WHERE pairing_id = ?2",
            params![task_id, chat, by.now_ms],
        )?;
        self.allowed(&tx, by, "telegram.order", ("task", task_id), json!({}))?;
        tx.commit()?;
        Ok(())
    }

    /// Tugasnya ternyata tidak menunggu aplikasi apa pun, jadi mulai sendiri seperti tugas lain dari chat.
    pub fn drop_order(&self, by: &Actor<'_>, task_id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM chat_orders WHERE task_id = ?1", [task_id])?;
        tx.execute("UPDATE tasks SET starts_for = ?2 WHERE id = ?1", params![task_id, by.principal_id])?;
        tx.commit()?;
        Ok(())
    }

    /// Perintah orang ini yang masih harus dikerjakan, yang paling lama menunggu lebih dulu. Pembacaan yang berhenti
    /// karena sebab yang bisa hilang sendiri ikut lagi.
    pub fn waiting_orders(&self, by: &Actor<'_>) -> Result<Vec<Order>, StoreError> {
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT o.task_id, o.ordered_at_ms, \
             EXISTS (SELECT 1 FROM delegations d WHERE d.task_id = o.task_id), \
             t.status = 'ready' AND NOT EXISTS (SELECT 1 FROM task_runs u WHERE u.task_id = t.id) \
               AND NOT EXISTS (SELECT 1 FROM flow_reports f WHERE f.task_id = t.id), \
             CASE WHEN r.status IN ('failed','blocked') THEN r.error_code END \
             FROM chat_orders o JOIN tasks t ON t.id = o.task_id AND t.deleted_at_ms IS NULL \
             JOIN projects j ON j.id = t.project_id AND j.status = 'active' \
             JOIN chat_managers g ON g.pairing_id = o.pairing_id AND g.proof_id = o.proof_id \
             JOIN telegram_pairings p ON p.id = o.pairing_id AND p.principal_id = ?1 \
             LEFT JOIN workflow_runs r ON r.id = o.run_id \
             WHERE o.ordered_at_ms > ?2 AND (o.run_id IS NULL \
               OR (r.status = 'needs_confirmation' OR r.status IN ('failed','blocked') AND r.error_code IN {PASSING}) \
                 AND (SELECT count(*) FROM workflow_runs n JOIN workflow_versions v ON v.id = n.workflow_version_id \
                   WHERE n.created_at_ms >= o.ordered_at_ms \
                   AND v.definition_json ->> '$.report.task_id' = o.task_id) < {TRIES}) \
             ORDER BY o.ordered_at_ms, o.task_id"
        ))?;
        let rows = statement.query_map(params![by.principal_id, by.now_ms - ORDER_MS], |row| {
            let id: (String, i64) = (row.get(0)?, row.get(1)?);
            Ok((id, row.get::<_, bool>(2)?, row.get::<_, bool>(3)?, row.get::<_, Option<String>>(4)?))
        })?;
        let mut orders = Vec::new();
        for row in rows {
            let ((task_id, ordered_at_ms), is_handed, is_untouched, code) = row?;
            let lack = lack_of(&self.conn, &task_id)?;
            // Bahannya sudah ada, sudah dikerjakan tanpa itu, atau pembacaannya sedang menunggu jawaban.
            if lack.as_ref().map_or(!is_untouched, |lack| lack.run_id.is_some()) {
                continue;
            }
            let task = stored_task(&self.conn, &task_id, None)?;
            let text = format!("{}\n{}", task.title, task.instructions);
            let unfound = code.as_deref().and_then(Unfound::parse).filter(|_| wants_reply(&text));
            orders.push(Order { task_id, ordered_at_ms, text, lack, is_own: !is_handed, unfound });
        }
        Ok(orders)
    }

    /// Mengajukan pembacaan untuk sebuah perintah. Tiap perintah hanya punya satu run yang belum berakhir.
    pub fn request_ordered(
        &self,
        by: &Actor<'_>,
        order: &Order,
        plan: &Plan,
        epoch: i64,
    ) -> Result<String, StoreError> {
        plan.check()?;
        let tx = self.conn.unchecked_transaction()?;
        managing(&tx, by)?;
        let is_same = "SELECT o.proof_id, o.pairing_id FROM chat_orders o LEFT JOIN workflow_runs r ON r.id = o.run_id \
                       WHERE o.task_id = ?1 AND o.ordered_at_ms = ?2 \
                       AND (o.run_id IS NULL OR r.status IN ('failed','blocked','needs_confirmation'))";
        let (proof, chat): (String, String) =
            tx.query_row(is_same, params![order.task_id, order.ordered_at_ms], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?;
        // Percobaan ulang memakai perintah yang sama, dengan waktu yang sama.
        tx.execute("DELETE FROM chat_orders WHERE task_id = ?1", [&order.task_id])?;
        tx.execute(
            "INSERT INTO chat_orders (task_id, pairing_id, proof_id, ordered_at_ms) VALUES (?1, ?2, ?3, ?4)",
            params![order.task_id, chat, proof, order.ordered_at_ms],
        )?;
        let run_id = self.insert_flow(&tx, by, plan, epoch, Asker::Chat)?;
        tx.execute("UPDATE chat_orders SET run_id = ?2 WHERE task_id = ?1", [&order.task_id, &run_id])?;
        tx.commit()?;
        Ok(run_id)
    }

    /// Run atas perintah langsung yang menunggu persetujuan, untuk rencananya atau langkah berikutnya.
    pub fn ordered_flows(&self) -> Result<Vec<String>, StoreError> {
        let waiting = "SELECT r.id FROM workflow_runs r WHERE r.status = 'pending_approval' \
                       AND r.id IN (SELECT run_id FROM ordered_runs) ORDER BY r.created_at_ms, r.id";
        let mut statement = self.conn.prepare_cached(waiting)?;
        let rows = statement.query_map([], |row| row.get(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Mencatat perintahnya sebagai persetujuan untuk yang sedang ditunggu run ini. Jurnalnya sama dengan jawaban
    /// lewat tombol, dan gerbangnya memeriksa semuanya lagi.
    pub fn go_ahead(&self, by: &Actor<'_>, run_id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        if !is_ordered(&tx, run_id)? {
            return Err(Denied::ApprovalRequired.into());
        }
        let ask = self.ask(&tx, by, run_id, Channel::Telegram)?;
        let details = json!({ "approval_id": ask.id, "ordinal": ask.ordinal });
        self.allowed(&tx, by, "approval.by_order", ("flow", run_id), details)?;
        let verdict = Verdict {
            approval_id: &ask.id,
            plan_digest: ask.plan_digest,
            scope_digest: ask.scope_digest,
            approve: true,
        };
        self.decide_in(tx, by, &verdict, None, Channel::Telegram)
    }

    /// Run ini membaca atau membalas atas perintah orangnya, dan semua syaratnya masih berlaku.
    pub fn is_ordered(&self, run_id: &str) -> Result<bool, StoreError> {
        is_ordered(&self.conn, run_id)
    }
}

/// Run itu mencari percakapan yang harus dibalas dan tidak bisa membukanya. Yang dikabarkan pertanyaannya, bukan
/// berhentinya.
pub(crate) fn is_asked_instead(conn: &Connection, run_id: &str, code: &str) -> Result<bool, StoreError> {
    if Unfound::parse(code).is_none() {
        return Ok(false);
    }
    let task: Option<String> = conn
        .prepare_cached("SELECT task_id FROM chat_orders WHERE run_id = ?1")?
        .query_row([run_id], |row| row.get(0))
        .optional()?;
    let Some(id) = task else { return Ok(false) };
    let task = stored_task(conn, &id, None)?;
    Ok(wants_reply(&format!("{}\n{}", task.title, task.instructions)))
}

pub(crate) fn is_ordered(conn: &Connection, run_id: &str) -> Result<bool, StoreError> {
    Ok(conn.prepare_cached("SELECT 1 FROM ordered_runs WHERE run_id = ?1")?.exists([run_id])?)
}
