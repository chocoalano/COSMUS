//! Alur satu tugas dari chat: perencana menerima dan membaginya, pelaksana mengerjakannya, pemeriksa memeriksanya, lalu
//! orangnya memutuskan. Pembagiannya memakai aturan, jadi tidak ada model yang dipanggil untuk itu. Aturannya di
//! `docs/06-security.md` bagian "Alur tim".

use cosmus_domain::{
    crew::{CHECKER, PLANNER, Verdict, role_for, verdict},
    errand::wants_reply,
    work::{RunStatus, TaskStatus},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::json;

use crate::{
    Actor, FoundTask, StoreError, Workspace,
    telegram::{live_chat, own_chat},
    work::{move_task, stored_task},
};

/// Berapa kali pelaksananya memperbaiki sendiri sesudah pemeriksaan, sebelum orangnya yang memutuskan.
const FIXES: i64 = 1;

/// Peran yang tidak dipilih perencana untuk mengerjakan tugas.
const NOT_WORKERS: [&str; 4] = [PLANNER, CHECKER, "reviewer", "conductor"];

/// Tahap berikutnya sebuah tugas yang belum menjadi hasil.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Stage {
    /// Hasil run ini menunggu diperiksa.
    Check { work: String },
    /// Hasil run `work` harus diperbaiki menurut pemeriksaan `check`.
    Fix { work: String, check: String },
}

struct Member {
    id: String,
    role: String,
}

/// Agen yang sedang bekerja, yang paling lama bergabung lebih dulu.
fn members(tx: &Connection) -> Result<Vec<Member>, StoreError> {
    let active = "SELECT id, role_key FROM agents WHERE active = 1 AND archived_at_ms IS NULL ORDER BY rowid";
    let mut statement = tx.prepare_cached(active)?;
    let rows = statement.query_map([], |row| Ok(Member { id: row.get(0)?, role: row.get(1)? }))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Menyerahkan tugas ini kepada perencana, yang memilih pelaksana dan pemeriksanya. `told` adalah agen yang disebut
/// perintahnya. Tanpa perencana, pemeriksa, atau pelaksana yang lain, tugasnya tetap milik agen itu sendiri.
pub(crate) fn staff(tx: &Connection, by: &Actor<'_>, task_id: &str, told: &str) -> Result<(), StoreError> {
    if !live_chat(tx)?.is_some_and(|chat| chat.is_in_charge) {
        return Ok(());
    }
    let task = stored_task(tx, task_id, None)?;
    let members = members(tx)?;
    let Some(told) = members.iter().find(|member| member.id == told) else { return Ok(()) };
    let first = |role: &str| members.iter().find(|member| member.role == role);
    let planner = if told.role == PLANNER { Some(told) } else { first(PLANNER) };
    let checker = if told.role == CHECKER { Some(told) } else { first(CHECKER) };
    let (Some(planner), Some(checker)) = (planner, checker) else { return Ok(()) };
    let worker = if matches!(told.role.as_str(), PLANNER | CHECKER) {
        let text = format!("{}\n{}", task.title, task.instructions);
        first(role_for(&text, wants_reply(&text)))
            .or_else(|| members.iter().find(|member| !NOT_WORKERS.contains(&member.role.as_str())))
            // Tim yang sangat kecil: perencananya sendiri yang mengerjakan, dan tetap diperiksa agen lain.
            .unwrap_or(planner)
    } else {
        told
    };
    tx.execute("UPDATE tasks SET agent_id = ?2 WHERE id = ?1", [task_id, &worker.id])?;
    tx.execute(
        "INSERT INTO crew_tasks (task_id, planner_id, checker_id, told_id, planned_at_ms) VALUES (?1, ?2, ?3, ?4, ?5)",
        params![task_id, planner.id, checker.id, (told.id != planner.id).then_some(&told.id), by.now_ms],
    )?;
    Ok(())
}

/// Hasil kerja terakhir yang belum ditinjau orangnya.
fn unreviewed_work(tx: &Connection, task_id: &str) -> Result<Option<String>, StoreError> {
    let last = "SELECT w.id FROM work_results w JOIN crew_tasks k ON k.task_id = w.task_id WHERE w.task_id = ?1 \
                AND NOT EXISTS (SELECT 1 FROM task_reviews v WHERE v.run_id = w.id) \
                ORDER BY w.queued_at_ms DESC, w.id DESC LIMIT 1";
    Ok(tx.prepare_cached(last)?.query_row([task_id], |row| row.get(0)).optional()?)
}

/// Yang harus dikerjakan berikutnya sebelum hasilnya sampai ke orangnya. Kosong untuk pekerjaan yang baru dimulai.
pub(crate) fn stage(tx: &Connection, task_id: &str, status: TaskStatus) -> Result<Option<Stage>, StoreError> {
    if status != TaskStatus::Ready {
        return Ok(None);
    }
    let Some(work) = unreviewed_work(tx, task_id)? else { return Ok(None) };
    let returned = "SELECT run_id FROM check_runs WHERE work_run_id = ?1 AND outcome = 'fix'";
    let check = tx.prepare_cached(returned)?.query_row([&work], |row| row.get(0)).optional()?;
    Ok(Some(match check {
        Some(check) => Stage::Fix { work, check },
        None => Stage::Check { work },
    }))
}

/// Pemeriksa untuk hasil run ini: yang dipilih perencananya, atau pemeriksa lain bila ia sudah tidak bekerja. Tidak
/// pernah agen yang mengerjakannya.
pub(crate) fn checker_of(tx: &Connection, work_run_id: &str) -> Result<Option<String>, StoreError> {
    let best = "SELECT a.id FROM task_runs w JOIN crew_tasks k ON k.task_id = w.task_id JOIN agents a \
                ON a.active = 1 AND a.archived_at_ms IS NULL AND a.id <> w.agent_id \
                AND (a.id = k.checker_id OR a.role_key = ?2) WHERE w.id = ?1 \
                ORDER BY a.id = k.checker_id DESC, a.rowid LIMIT 1";
    Ok(tx.prepare_cached(best)?.query_row([work_run_id, CHECKER], |row| row.get(0)).optional()?)
}

/// Status dan alasan sesudah sebuah run berakhir. `text` adalah hasilnya bila berhasil. Kosong bila tugasnya tidak punya
/// alur tim, atau runnya tidak mengubah tahapnya.
pub(crate) fn next_after(
    tx: &Connection,
    (task_id, run_id): (&str, &str),
    to: RunStatus,
    text: Option<&str>,
) -> Result<Option<(TaskStatus, &'static str)>, StoreError> {
    let checked: Option<String> = tx
        .prepare_cached("SELECT work_run_id FROM check_runs WHERE run_id = ?1")?
        .query_row([run_id], |row| row.get(0))
        .optional()?;
    let Some(work) = checked else {
        let Some(text) = text else {
            // Perbaikan yang gagal tidak membuang hasil yang sudah ada.
            let has_work = unreviewed_work(tx, task_id)?.is_some();
            return Ok(has_work.then_some((TaskStatus::Review, "check.kept")));
        };
        let is_planned =
            tx.prepare_cached("SELECT 1 FROM crew_tasks WHERE task_id = ?1")?.exists([task_id])?;
        // Yang belum bisa dikerjakan tidak punya hasil untuk diperiksa. Orangnya yang ditanya.
        if !is_planned || cosmus_domain::crew::stuck(text).is_some() || checker_of(tx, run_id)?.is_none() {
            return Ok(None);
        }
        return Ok(Some((TaskStatus::Ready, "work.handed")));
    };
    let Some(text) = text else {
        let reason = if to == RunStatus::Cancelled { "check.skipped" } else { "check.failed" };
        return Ok(Some((TaskStatus::Review, reason)));
    };
    let (outcome, reason) = match verdict(text) {
        Verdict::Good => ("good", "check.passed"),
        Verdict::Fix(_) => ("fix", "check.noted"),
        Verdict::Unclear(_) => ("unclear", "check.noted"),
    };
    tx.execute("UPDATE check_runs SET outcome = ?2 WHERE run_id = ?1", [run_id, outcome])?;
    // Dihitung sejak tinjauan terakhir orangnya, karena catatannya memulai putaran baru.
    let returned: i64 = tx.query_row(
        "SELECT count(*) FROM check_runs c JOIN task_runs r ON r.id = c.run_id WHERE r.task_id = ?1 \
         AND c.outcome = 'fix' AND r.queued_at_ms >= coalesce((SELECT max(decided_at_ms) FROM task_reviews \
           WHERE task_id = ?1), 0)",
        [task_id],
        |row| row.get(0),
    )?;
    let is_back = outcome == "fix" && returned <= FIXES && {
        let worker = "SELECT 1 FROM task_runs w JOIN agents a ON a.id = w.agent_id AND a.active = 1 \
                      AND a.archived_at_ms IS NULL WHERE w.id = ?1";
        tx.prepare_cached(worker)?.exists([&work])?
    };
    Ok(Some(if is_back { (TaskStatus::Ready, "check.returned") } else { (TaskStatus::Review, reason) }))
}

/// Yang dikatakan pemeriksa tentang sebuah hasil kerja.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Checked {
    /// Nama pemeriksanya. Kosong bila hasilnya tidak sempat diperiksa.
    pub by: Option<String>,
    pub is_good: bool,
    /// Yang masih harus diperbaiki, atau catatannya bila putusannya tidak jelas.
    pub notes: String,
}

/// Kosong untuk tugas tanpa alur tim.
pub(crate) fn checked(tx: &Connection, work_run_id: &str) -> Result<Option<Checked>, StoreError> {
    let is_planned = "SELECT 1 FROM task_runs w JOIN crew_tasks k ON k.task_id = w.task_id WHERE w.id = ?1";
    if !tx.prepare_cached(is_planned)?.exists([work_run_id])? {
        return Ok(None);
    }
    let found: Option<(String, String)> = tx
        .prepare_cached(
            "SELECT a.display_name, s.result_text FROM check_runs c JOIN task_runs r ON r.id = c.run_id \
             JOIN agents a ON a.id = r.agent_id JOIN task_results s ON s.run_id = r.id \
             WHERE c.work_run_id = ?1 AND c.outcome IS NOT NULL ORDER BY r.queued_at_ms DESC, r.id DESC LIMIT 1",
        )?
        .query_row([work_run_id], |row| Ok((row.get(0)?, row.get(1)?)))
        .optional()?;
    Ok(Some(match found {
        None => Checked { by: None, is_good: false, notes: String::new() },
        Some((by, text)) => {
            let (is_good, notes) = match verdict(&text) {
                Verdict::Good => (true, ""),
                Verdict::Fix(notes) | Verdict::Unclear(notes) => (false, notes),
            };
            Checked { by: Some(by), is_good, notes: notes.to_owned() }
        }
    }))
}

impl Workspace {
    /// Menyerahkan tugas yang baru dibuat dari chat kepada perencana. Memanggilnya lagi tidak mengubah apa pun.
    pub fn staff_task(&self, by: &Actor<'_>, task_id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        if tx.prepare_cached("SELECT 1 FROM crew_tasks WHERE task_id = ?1")?.exists([task_id])? {
            return Ok(());
        }
        let Some(told) = stored_task(&tx, task_id, None)?.agent_id else { return Ok(()) };
        staff(&tx, by, task_id, &told)?;
        let details = json!({ "told": told });
        self.allowed(&tx, by, "task.staff", ("task", task_id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Yang dikatakan pemeriksa tentang hasil run ini.
    pub fn checked(&self, work_run_id: &str) -> Result<Option<Checked>, StoreError> {
        checked(&self.conn, work_run_id)
    }

    /// Tugas orang ini yang hasil kerjanya masih harus diperiksa atau diperbaiki, sejak chat ini mengelola tim.
    pub fn between_stages(&self, by: &Actor<'_>) -> Result<Vec<FoundTask>, StoreError> {
        let Some(chat) = own_chat(&self.conn, by).ok().filter(|chat| chat.is_in_charge) else {
            return Ok(Vec::new());
        };
        let filter = format!(
            "{BETWEEN} AND t.updated_at_ms >= (SELECT since_ms FROM chat_managers WHERE pairing_id = ?2)"
        );
        self.find_tasks(&filter, &[&by.principal_id, &chat.id])
    }

    /// Pertanyaan pengiriman untuk tahap ini sudah lewat waktunya tanpa jawaban.
    pub fn is_offer_over(&self, by: &Actor<'_>, task: &FoundTask, life_ms: i64) -> Result<bool, StoreError> {
        let chat = own_chat(&self.conn, by)?;
        let over =
            "SELECT 1 FROM telegram_outbox WHERE pairing_id = ?1 AND dedupe_key = ?2 AND created_at_ms <= ?3";
        let key = format!("offer:{}:{}", task.id, task.version);
        Ok(self.conn.prepare_cached(over)?.exists(params![chat.id, key, by.now_ms - life_ms])?)
    }

    /// Meneruskan hasil yang tidak jadi diperiksa kepada orangnya, dengan keterangan itu. Tugas yang tidak sedang di
    /// antara dua tahap tidak berubah.
    pub fn skip_check(&self, by: &Actor<'_>, task_id: &str) -> Result<bool, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let status = stored_task(&tx, task_id, None)?.status;
        if stage(&tx, task_id, status)?.is_none() {
            return Ok(false);
        }
        move_task(&tx, task_id, status, TaskStatus::Review, "check.skipped", by.now_ms)?;
        self.allowed(&tx, by, "task.skip_check", ("task", task_id), json!({}))?;
        tx.commit()?;
        Ok(true)
    }
}

/// Tugas `t` dengan hasil kerja dari permintaan orang `?1` yang belum sampai kepadanya.
pub(crate) const BETWEEN: &str = "t.status = 'ready' AND EXISTS (SELECT 1 FROM crew_tasks k WHERE k.task_id = t.id) \
     AND EXISTS (SELECT 1 FROM work_results w WHERE w.task_id = t.id AND w.requested_by = ?1 \
       AND NOT EXISTS (SELECT 1 FROM task_reviews v WHERE v.run_id = w.id))";
