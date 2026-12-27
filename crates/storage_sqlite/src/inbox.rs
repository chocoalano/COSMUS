//! Sumber notifikasi, inbox, dan aturan triase. Aturannya di `docs/06-security.md` bagian "Notifikasi dan Telegram".
//!
//! Aturan dinilai dari sumber, kategori, dan waktu. Teks notifikasi tidak pernah dibaca sesudah disimpan, dan akibat
//! terjauhnya adalah draf tugas, usulan, atau kabar ke Telegram.

use cosmus_approval::{Denied, Plan};
use cosmus_domain::{
    inbox::{
        COOLDOWN_MAX_MS, Category, Effect, MatchEnd, NoticeState, Priority, RECEIVED_PER_DAY,
        RECEIVED_PER_READ, RULES_MAX, SourceKey, SourceState,
    },
    new_id,
    work::Template,
};
use cosmus_notifications::{Captured, Filter, Notice, Policy, admit, pace};
use cosmus_telegram_bridge::Report;
use rusqlite::{Connection, OptionalExtension, Row, params, types::Type};
use serde_json::{Value, json};

use crate::{
    Actor, StoreError, TaskDraft, Terms, Workspace,
    automation::Asker,
    telegram::can_relay,
    word,
    work::{insert_task, journal, open_project, title},
};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Tertahan karena COSMUS terkunci atau baru dibuka. Sisanya sudah menunggu sebagai usulan sendiri.
const HELD: &str = "'paused','restarted'";
/// Alasan berakhir yang bukan kegagalan. Yang ketiga karena orangnya sendiri yang menghentikan.
pub(crate) const NOT_A_FAILURE: &str = "'paused','restarted','stopped'";
/// Workflow run `r` masih punya tahap sesudah rencana ini.
pub(crate) const HAS_LATER: &str = "coalesce(json_extract(r.plan_json, '$.part.from') - 1 \
     + json_array_length(r.plan_json, '$.steps') + coalesce(json_array_length(r.plan_json, '$.part.skipped'), 0) \
     < json_extract(r.plan_json, '$.part.total'), 0)";
/// Orang yang menyalakan aturan harus masih berhak setiap kali aturannya dinilai.
const OWNER_IS_FINE: &str = "EXISTS (SELECT 1 FROM workspace_members m WHERE m.principal_id = r.approved_by \
                             AND m.active = 1 AND m.role IN ('owner','admin'))";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NotificationSource {
    pub key: SourceKey,
    pub state: SourceState,
    pub policy: Policy,
    /// Kejadian sebelum ini tidak masuk: saat sumbernya dinyalakan atau terakhir dikosongkan.
    pub since_ms: i64,
    /// Notifikasi dari sumber ini yang masih tersimpan.
    pub kept: usize,
}

/// Hasil satu pembacaan sumber.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Received {
    pub added: usize,
    /// Dibuang karena memuat kode, kata sandi, atau tautan masuk. Isinya tidak disimpan di mana pun.
    pub sensitive: usize,
    pub over_limit: usize,
}

/// Tugas, run, atau pantauan di ruang kerja ini yang masih bisa dibuka.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Task { project_id: String, id: String },
    Flow { id: String },
    Vigil { id: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Notification {
    pub id: String,
    pub source: SourceKey,
    pub app: String,
    pub category: Category,
    /// Teks dari luar COSMUS. Data, bukan perintah.
    pub summary: Option<String>,
    /// Yang dimaksud notifikasinya.
    pub subject: Option<Place>,
    pub priority: Priority,
    pub state: NoticeState,
    pub received_at_ms: i64,
    pub expires_at_ms: i64,
    pub matches: Vec<RuleMatch>,
}

/// Mengapa sebuah aturan bekerja, seperti keadaannya saat itu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleMatch {
    pub rule_id: String,
    pub rule_version: i64,
    pub title: String,
    pub filter: Filter,
    pub end: MatchEnd,
    /// Draf tugas, atau run yang diajukan seseorang dari usulannya.
    pub made: Option<Place>,
    /// Judul workflow yang diusulkan.
    pub proposal: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleAction {
    Mark(Priority),
    DraftTask {
        project_id: String,
    },
    Propose {
        version_id: String,
    },
    /// Mengabari chat Telegram yang dipasangkan: hanya sumber dan kategorinya.
    Report,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    pub version: i64,
    pub source: SourceKey,
    /// Juga menjadi judul draf tugasnya.
    pub title: String,
    pub filter: Filter,
    pub action: RuleAction,
    pub cooldown_ms: i64,
    pub is_enabled: bool,
    /// Menyala, dan orang yang menyalakannya masih berhak.
    pub works: bool,
    pub approved_by: Option<String>,
}

#[derive(Debug, Clone, Copy)]
pub struct RuleDraft<'a> {
    pub source: SourceKey,
    pub title: &'a str,
    pub filter: &'a Filter,
    pub action: &'a RuleAction,
    pub cooldown_ms: i64,
}

impl RuleAction {
    const fn effect(&self) -> Effect {
        match self {
            Self::Mark(_) => Effect::Triage,
            Self::DraftTask { .. } => Effect::DraftTask,
            Self::Propose { .. } => Effect::ProposeWorkflow,
            Self::Report => Effect::ReportMetadata,
        }
    }

    fn project(&self) -> Option<&str> {
        if let Self::DraftTask { project_id } = self { Some(project_id) } else { None }
    }

    fn version(&self) -> Option<&str> {
        if let Self::Propose { version_id } = self { Some(version_id) } else { None }
    }

    const fn priority(&self) -> Option<&'static str> {
        if let Self::Mark(priority) = self { Some(priority.as_str()) } else { None }
    }
}

struct Source {
    id: String,
    state: SourceState,
    policy: Policy,
    cursor: i64,
    since_ms: i64,
}

// Sumber

impl Workspace {
    /// Mendaftarkan sumber yang dikenal, dalam keadaan mati. Yang tidak didukung perangkat ini tidak bisa dinyalakan.
    pub fn ensure_sources(&self, supported: &[SourceKey], now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        for key in SourceKey::ALL {
            let is_supported = supported.contains(key);
            let state = if is_supported { SourceState::Disabled } else { SourceState::Unsupported };
            tx.execute(
                "INSERT INTO notification_sources (id, source_kind, source_key, state, policy_json, updated_at_ms) \
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT (source_kind, source_key) DO UPDATE \
                 SET state = excluded.state, updated_at_ms = excluded.updated_at_ms \
                 WHERE (state = 'unsupported') <> (excluded.state = 'unsupported')",
                params![
                    new_id(),
                    key.kind().as_str(),
                    key.as_str(),
                    state.as_str(),
                    Policy::of(*key).to_json(),
                    now_ms
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn sources(&self) -> Result<Vec<NotificationSource>, StoreError> {
        let mut sources = Vec::new();
        for key in SourceKey::ALL {
            let Some(source) = source(&self.conn, *key)? else { continue };
            let kept = self.conn.query_row(
                "SELECT count(*) FROM inbox_notifications WHERE source_id = ?1",
                [&source.id],
                |row| row.get(0),
            )?;
            let Source { state, policy, since_ms, .. } = source;
            sources.push(NotificationSource { key: *key, state, policy, since_ms, kept });
        }
        Ok(sources)
    }

    /// Menyalakan atau mematikan sumber. Yang terjadi sebelum dinyalakan tidak ikut masuk.
    pub fn configure_source(
        &self,
        by: &Actor<'_>,
        key: SourceKey,
        on: bool,
        policy: &Policy,
    ) -> Result<(), StoreError> {
        policy.check(key)?;
        let tx = self.conn.unchecked_transaction()?;
        let source = source(&tx, key)?.ok_or(StoreError::Missing)?;
        if source.state == SourceState::Unsupported {
            return Err(StoreError::InvalidState);
        }
        let state = if on { SourceState::Active } else { SourceState::Disabled };
        tx.execute(
            "UPDATE notification_sources SET state = ?2, policy_json = ?3, updated_at_ms = ?4, \
             since_ms = CASE WHEN state = 'active' THEN since_ms ELSE ?4 END, \
             journal_cursor = CASE WHEN state = 'active' THEN journal_cursor \
               ELSE (SELECT coalesce(max(sequence), 0) FROM event_journal) END WHERE id = ?1",
            params![source.id, state.as_str(), policy.to_json(), by.now_ms],
        )?;
        let details = json!({
            "source": key.as_str(), "categories": words(&policy.categories),
            "retention_days": policy.retention_days, "keeps_summary": policy.keeps_summary,
        });
        let action = if on { "source.enable" } else { "source.disable" };
        self.note(&tx, Some(by), by.now_ms, action, ("source", &source.id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Menghentikan sumber yang izin OS-nya hilang. Hanya orang yang bisa menyalakannya lagi.
    pub fn suspend_source(&self, key: SourceKey, now_ms: i64) -> Result<bool, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let id: Option<String> = tx
            .query_row(
                "UPDATE notification_sources SET state = 'permission_required', updated_at_ms = ?2 \
                 WHERE source_key = ?1 AND state = 'active' RETURNING id",
                params![key.as_str(), now_ms],
                |row| row.get(0),
            )
            .optional()?;
        if let Some(id) = &id {
            let details = json!({ "source": key.as_str() });
            self.note(&tx, None, now_ms, "source.suspend", ("source", id), details)?;
        }
        tx.commit()?;
        Ok(id.is_some())
    }

    /// Menghapus semua notifikasi dari satu sumber. Draf dan run yang sudah dibuat tetap ada.
    pub fn clear_source(&self, by: &Actor<'_>, key: SourceKey) -> Result<usize, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let source = source(&tx, key)?.ok_or(StoreError::Missing)?;
        let removed = tx.execute("DELETE FROM inbox_notifications WHERE source_id = ?1", [&source.id])?;
        let since = "UPDATE notification_sources SET since_ms = ?2 WHERE id = ?1";
        tx.execute(since, params![source.id, by.now_ms])?;
        let details = json!({ "source": key.as_str(), "count": removed });
        self.note(&tx, Some(by), by.now_ms, "source.clear", ("source", &source.id), details)?;
        tx.commit()?;
        Ok(removed)
    }
}

/// Yang menunggu orang di ruang kerja ini. Hanya jumlah, sehingga boleh terlihat juga selama terkunci.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Waiting {
    /// Run yang menunggu persetujuan atau yang akibatnya harus dipastikan, dan langkah Kendali AI yang ditanyakan.
    pub decisions: usize,
    /// Hasil tugas yang belum ditinjau.
    pub results: usize,
}

/// Banyaknya kejadian baru yang perlu diketahui orangnya.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct News {
    pub decisions: u64,
    pub results: u64,
    /// Run yang selesai seluruhnya.
    pub finished: u64,
    pub failures: u64,
    /// Pantauan yang syaratnya terpenuhi, dan yang berakhir tanpa itu.
    pub sighted: u64,
    pub unsighted: u64,
}

impl std::ops::AddAssign for News {
    fn add_assign(&mut self, more: Self) {
        self.decisions += more.decisions;
        self.results += more.results;
        self.finished += more.finished;
        self.failures += more.failures;
        self.sighted += more.sighted;
        self.unsighted += more.unsighted;
    }
}

// Perhatian

impl Workspace {
    pub fn waiting(&self) -> Result<Waiting, StoreError> {
        let sql = "SELECT (SELECT count(*) FROM workflow_runs r JOIN workflow_versions v ON v.id = r.workflow_version_id \
                     JOIN automation_workflows w ON w.id = v.workflow_id \
                     JOIN projects p ON p.id = w.project_id AND p.status = 'active' \
                     WHERE r.status IN ('pending_approval','needs_confirmation')) \
                     + (SELECT count(*) FROM control_steps s JOIN task_runs r ON r.id = s.run_id \
                     AND r.status = 'running' WHERE s.status = 'waiting') \
                     + (SELECT count(*) FROM connector_calls s JOIN task_runs r ON r.id = s.run_id \
                     AND r.status = 'running' WHERE s.status = 'waiting'), \
                   (SELECT count(*) FROM tasks t JOIN projects p ON p.id = t.project_id AND p.status = 'active' \
                     WHERE t.status = 'review')";
        Ok(self
            .conn
            .query_row(sql, [], |row| Ok(Waiting { decisions: row.get(0)?, results: row.get(1)? }))?)
    }

    /// Letak kejadian terakhir di jurnal.
    pub fn journal_end(&self) -> Result<i64, StoreError> {
        let last = "SELECT coalesce(max(sequence), 0) FROM event_journal";
        Ok(self.conn.query_row(last, [], |row| row.get(0))?)
    }

    /// Kejadian sesudah `after`, dan letak baca berikutnya. Tidak bergantung pada sumber Inbox yang menyala.
    pub fn news(&self, after: i64) -> Result<(News, i64), StoreError> {
        let end = self.journal_end()?;
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT CASE WHEN e.event_type IN ('control.choose','connector.choose') AND e.payload_json ->> 'status' = 'waiting' \
             THEN 'flow.approval_waiting' ELSE {} END AS category, count(*) FROM event_journal e \
             LEFT JOIN workflow_runs r ON e.subject_type = 'flow' AND r.id = e.subject_id \
             WHERE e.sequence > ?1 AND e.sequence <= ?2 GROUP BY category HAVING category IS NOT NULL",
            category_of_event()
        ))?;
        let mut news = News::default();
        let mut rows = statement.query([after, end])?;
        while let Some(row) = rows.next()? {
            let count: u64 = row.get(1)?;
            match word(row, 0, Category::parse)? {
                Category::ApprovalWaiting | Category::ConfirmationNeeded => news.decisions += count,
                Category::ReviewReady => news.results += count,
                Category::FlowDone => news.finished += count,
                Category::TaskFailed | Category::FlowStopped => news.failures += count,
                Category::VigilMet => news.sighted += count,
                Category::VigilEnded => news.unsighted += count,
                Category::EventSoon | Category::ReminderDue => {}
            }
        }
        Ok((news, end))
    }
}

// Penerimaan

impl Workspace {
    /// Menyaring, menyimpan, dan menilai notifikasi dari satu sumber. `hour` menurut jam perangkat.
    pub fn receive(
        &self,
        key: SourceKey,
        captured: &[Captured],
        hour: u8,
        now_ms: i64,
    ) -> Result<Received, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let source = source(&tx, key)?.filter(|source| source.state == SourceState::Active);
        let Some(source) = source else { return Ok(Received::default()) };
        let captured: Vec<_> =
            captured.iter().filter(|captured| captured.at_ms >= source.since_ms).cloned().collect();
        let received = self.take_in(&tx, key, &source, &captured, (hour, now_ms))?;
        tx.commit()?;
        Ok(received)
    }

    /// Kejadian di ruang kerja ini sejak pembacaan terakhir. Letak bacanya disimpan bersama notifikasinya, sehingga
    /// proses yang mati tidak menggandakan atau melewatkannya.
    pub fn receive_own(&self, hour: u8, now_ms: i64) -> Result<Received, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let source = source(&tx, SourceKey::Cosmus)?.filter(|source| source.state == SourceState::Active);
        let Some(source) = source else { return Ok(Received::default()) };
        let newest: i64 =
            tx.query_row("SELECT coalesce(max(sequence), 0) FROM event_journal", [], |row| row.get(0))?;
        if newest <= source.cursor {
            return Ok(Received::default());
        }
        let (captured, last) = own_events(&tx, source.cursor)?;
        let cursor = if captured.len() < RECEIVED_PER_READ { newest } else { last };
        let received = self.take_in(&tx, SourceKey::Cosmus, &source, &captured, (hour, now_ms))?;
        tx.execute(
            "UPDATE notification_sources SET journal_cursor = ?2 WHERE id = ?1",
            params![source.id, cursor],
        )?;
        tx.commit()?;
        Ok(received)
    }

    fn take_in(
        &self,
        tx: &Connection,
        key: SourceKey,
        source: &Source,
        captured: &[Captured],
        (hour, now_ms): (u8, i64),
    ) -> Result<Received, StoreError> {
        let mut received = Received::default();
        let mut today: usize = tx.query_row(
            "SELECT count(*) FROM inbox_notifications WHERE source_id = ?1 AND received_at_ms > ?2",
            params![source.id, now_ms - DAY_MS],
            |row| row.get(0),
        )?;
        for captured in captured.iter().filter(|captured| captured.source == key) {
            let notice = match admit(captured, &source.policy) {
                Ok(notice) => notice,
                Err(dropped) => {
                    received.sensitive += usize::from(dropped.is_sensitive());
                    continue;
                }
            };
            let known = "SELECT 1 FROM inbox_notifications WHERE source_id = ?1 AND dedupe_key = ?2";
            if tx.prepare_cached(known)?.exists([&source.id, &notice.dedupe_key])? {
                continue;
            }
            if today >= RECEIVED_PER_DAY || received.added >= RECEIVED_PER_READ {
                received.over_limit += 1;
                continue;
            }
            let id = new_id();
            let expires_at_ms = now_ms + i64::from(source.policy.retention_days) * DAY_MS;
            tx.execute(
                "INSERT INTO inbox_notifications (id, source_id, dedupe_key, source_app, category, summary_redacted, \
                 state, received_at_ms, expires_at_ms, subject_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'unread', ?7, ?8, ?9)",
                params![
                    id,
                    source.id,
                    notice.dedupe_key,
                    notice.app,
                    notice.category.as_str(),
                    notice.summary,
                    now_ms,
                    expires_at_ms,
                    notice.subject
                ],
            )?;
            let details = json!({ "source_id": source.id, "category": notice.category.as_str() });
            journal(tx, ("notification", &id), "notification.received", &details, now_ms)?;
            self.triage(tx, &id, &notice, (hour, now_ms))?;
            received.added += 1;
            today += 1;
        }
        Ok(received)
    }

    /// Menilai semua aturan yang menyala untuk satu notifikasi baru.
    fn triage(
        &self,
        tx: &Connection,
        id: &str,
        notice: &Notice,
        (hour, now_ms): (u8, i64),
    ) -> Result<(), StoreError> {
        let mut priority = Priority::Normal;
        for rule in rules(
            tx,
            &format!("s.source_key = ?1 AND r.enabled = 1 AND {OWNER_IS_FINE}"),
            [notice.source.as_str()],
        )? {
            if !rule.filter.admits(notice.category, hour) {
                continue;
            }
            let (end, made) = match &rule.action {
                RuleAction::Mark(wanted) => {
                    if priority != Priority::Important {
                        priority = *wanted;
                    }
                    (MatchEnd::Marked, None)
                }
                action => match held(tx, &rule, now_ms)? {
                    Some(held) => (held, None),
                    None if !is_possible(tx, action)? => (MatchEnd::Stale, None),
                    None => self.begin(tx, id, notice, &rule, now_ms)?,
                },
            };
            let reason = json!({ "title": rule.title, "filter": read_json(&rule.filter.to_json()) });
            let proposed = rule.action.version().filter(|_| end == MatchEnd::Proposed);
            tx.execute(
                "INSERT INTO notification_rule_matches (notification_id, rule_id, rule_version, outcome_ref, \
                 matched_at_ms, outcome, reason_json, proposed_version_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![id, rule.id, rule.version, made, now_ms, end.as_str(), reason.to_string(), proposed],
            )?;
        }
        if priority != Priority::Normal {
            tx.execute(
                "UPDATE inbox_notifications SET priority = ?2 WHERE id = ?1",
                [id, priority.as_str()],
            )?;
        }
        Ok(())
    }

    /// Draf hanya memuat judul yang ditulis pemilik aturan. Isi notifikasinya tidak ikut.
    fn begin(
        &self,
        tx: &Connection,
        notification: &str,
        notice: &Notice,
        rule: &Rule,
        now_ms: i64,
    ) -> Result<(MatchEnd, Option<String>), StoreError> {
        let cause =
            json!({ "rule_id": rule.id, "rule_version": rule.version, "notification_id": notification });
        if let Some(project_id) = rule.action.project() {
            let draft = TaskDraft {
                title: &rule.title,
                instructions: "",
                agent_id: None,
                template: Template::General,
                waits_for: &[],
                terms: Terms::default(),
            };
            // Aturannya yang membuat draf ini, bukan orang.
            let nobody = Actor { principal_id: "", session_id: "", now_ms };
            let task = insert_task(tx, project_id, &draft, "rule.drafted", &nobody)?;
            self.note(tx, None, now_ms, "rule.draft", ("task", &task), cause)?;
            return Ok((MatchEnd::Drafted, Some(task)));
        }
        if rule.action == RuleAction::Report {
            let report = Report::Notice { source: notice.source, category: notice.category };
            self.queue_notice(tx, (&rule.id, notification), &report, now_ms)?;
            self.note(tx, None, now_ms, "rule.relay", ("notification", notification), cause)?;
            return Ok((MatchEnd::Relayed, None));
        }
        self.note(tx, None, now_ms, "rule.propose", ("notification", notification), cause)?;
        Ok((MatchEnd::Proposed, None))
    }
}

// Inbox

impl Workspace {
    /// Yang penting dan yang terbaru lebih dulu. Yang sudah diabaikan paling akhir.
    pub fn notifications(&self, limit: usize) -> Result<Vec<Notification>, StoreError> {
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT n.id, s.source_key, n.source_app, n.category, n.summary_redacted, n.priority, n.state, \
             n.received_at_ms, n.expires_at_ms, {} FROM inbox_notifications n \
             JOIN notification_sources s ON s.id = n.source_id \
             ORDER BY n.state = 'dismissed', n.priority = 'quiet', n.priority <> 'important', n.received_at_ms DESC, \
             n.id DESC LIMIT ?1",
            place_of("n.subject_id")
        ))?;
        let rows = statement.query_map([limit], |row| {
            Ok(Notification {
                id: row.get(0)?,
                source: word(row, 1, SourceKey::parse)?,
                app: row.get(2)?,
                category: word(row, 3, Category::parse)?,
                summary: row.get(4)?,
                priority: word(row, 5, Priority::parse)?,
                state: word(row, 6, NoticeState::parse)?,
                received_at_ms: row.get(7)?,
                expires_at_ms: row.get(8)?,
                subject: place(row, 9)?,
                matches: Vec::new(),
            })
        })?;
        let mut notifications = rows.collect::<Result<Vec<_>, _>>()?;
        let mut statement = self.conn.prepare_cached(&format!(
            "SELECT m.rule_id, m.rule_version, m.reason_json, m.outcome, w.title, {} \
             FROM notification_rule_matches m LEFT JOIN workflow_versions v ON v.id = m.proposed_version_id \
             LEFT JOIN automation_workflows w ON w.id = v.workflow_id WHERE m.notification_id = ?1 ORDER BY m.rule_id",
            place_of("m.outcome_ref")
        ))?;
        for notification in &mut notifications {
            let rows = statement.query_map([&notification.id], |row| {
                let reason: String = row.get(2)?;
                let reason = read_json(&reason);
                Ok(RuleMatch {
                    rule_id: row.get(0)?,
                    rule_version: row.get(1)?,
                    title: reason["title"].as_str().unwrap_or_default().to_owned(),
                    filter: Filter::read(&reason["filter"].to_string()).map_err(|error| damaged(2, error))?,
                    end: word(row, 3, MatchEnd::parse)?,
                    proposal: row.get(4)?,
                    made: place(row, 5)?,
                })
            })?;
            notification.matches = rows.collect::<Result<_, _>>()?;
        }
        Ok(notifications)
    }

    pub fn unread_notifications(&self) -> Result<usize, StoreError> {
        let count = "SELECT count(*) FROM inbox_notifications WHERE state = 'unread'";
        Ok(self.conn.query_row(count, [], |row| row.get(0))?)
    }

    pub fn mark_notification(&self, by: &Actor<'_>, id: &str, state: NoticeState) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let changed =
            tx.execute("UPDATE inbox_notifications SET state = ?2 WHERE id = ?1", [id, state.as_str()])?;
        if changed == 0 {
            return Err(StoreError::Missing);
        }
        let details = json!({ "state": state.as_str() });
        journal(&tx, ("notification", id), "notification.state", &details, by.now_ms)?;
        tx.commit()?;
        Ok(())
    }

    /// Menghapus yang masa simpannya lewat.
    pub fn purge_inbox(&self, now_ms: i64) -> Result<usize, StoreError> {
        Ok(self.conn.execute("DELETE FROM inbox_notifications WHERE expires_at_ms <= ?1", [now_ms])?)
    }
}

// Aturan

impl Workspace {
    pub fn rules(&self) -> Result<Vec<Rule>, StoreError> {
        rules(&self.conn, "1", [])
    }

    /// Menyimpan aturan baru, atau versi berikutnya dari `known`. Keduanya dalam keadaan mati.
    pub fn save_rule(
        &self,
        by: &Actor<'_>,
        known: Option<(&str, i64)>,
        draft: &RuleDraft<'_>,
        request_key: &str,
    ) -> Result<String, StoreError> {
        let name = title(draft.title)?;
        draft.filter.check(draft.source)?;
        if !(0..=COOLDOWN_MAX_MS).contains(&draft.cooldown_ms)
            || matches!(draft.action, RuleAction::Mark(Priority::Normal))
        {
            return Err(StoreError::InvalidText);
        }
        let (filter, effect) = (draft.filter.to_json(), draft.action.effect().as_str());
        let (project, version, priority) =
            (draft.action.project(), draft.action.version(), draft.action.priority());
        let (cooldown, known_id) = (draft.cooldown_ms.to_string(), known.map_or("", |(id, _)| id));
        let known_version = known.map(|(_, version)| version.to_string()).unwrap_or_default();
        let payload = [
            known_id,
            &known_version,
            draft.source.as_str(),
            name,
            &filter,
            effect,
            project.or(version).or(priority).unwrap_or_default(),
            &cooldown,
        ];
        let tx = self.conn.unchecked_transaction()?;
        let id = self.once(&tx, by, "rule.save", request_key, &payload, || {
            if !is_possible(&tx, draft.action)? {
                return Err(StoreError::InvalidState);
            }
            let source = source(&tx, draft.source)?.ok_or(StoreError::Missing)?.id;
            let id = match known {
                Some((id, expected)) => {
                    expect_version(&tx, id, expected)?;
                    tx.execute(
                        "UPDATE notification_rules SET source_id = ?2, title = ?3, filter_json = ?4, effect = ?5, \
                         project_id = ?6, workflow_version_id = ?7, priority = ?8, cooldown_ms = ?9, enabled = 0, \
                         approved_by = NULL, rule_version = rule_version + 1 WHERE id = ?1",
                        params![id, source, name, filter, effect, project, version, priority, draft.cooldown_ms],
                    )?;
                    id.to_owned()
                }
                None => {
                    let count = "SELECT count(*) FROM notification_rules WHERE removed = 0";
                    if tx.query_row(count, [], |row| row.get::<_, usize>(0))? >= RULES_MAX {
                        return Err(StoreError::InvalidState);
                    }
                    let id = new_id();
                    tx.execute(
                        "INSERT INTO notification_rules (id, source_id, title, filter_json, effect, project_id, \
                         workflow_version_id, priority, cooldown_ms, rule_version, enabled) \
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, 1, 0)",
                        params![id, source, name, filter, effect, project, version, priority, draft.cooldown_ms],
                    )?;
                    id
                }
            };
            let details = json!({
                "source": draft.source.as_str(), "effect": effect, "categories": words(&draft.filter.categories),
                "hours": draft.filter.hours.as_str(), "cooldown_ms": draft.cooldown_ms,
            });
            self.note(&tx, Some(by), by.now_ms, "rule.save", ("rule", &id), details)?;
            Ok(id)
        })?;
        tx.commit()?;
        Ok(id)
    }

    /// Menyalakan versi yang sudah dibaca orangnya. Mematikan selalu boleh, juga dari tampilan yang sudah lama.
    pub fn enable_rule(
        &self,
        by: &Actor<'_>,
        id: &str,
        expected_version: i64,
        on: bool,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let rule = rules(&tx, "r.id = ?1", [id])?.pop().ok_or(StoreError::Missing)?;
        if on {
            expect_version(&tx, id, expected_version)?;
            if !is_possible(&tx, &rule.action)? {
                return Err(StoreError::InvalidState);
            }
        }
        tx.execute(
            "UPDATE notification_rules SET enabled = ?2, approved_by = CASE ?2 WHEN 1 THEN ?3 END WHERE id = ?1",
            params![id, on, by.principal_id],
        )?;
        let action = if on { "rule.enable" } else { "rule.disable" };
        self.note(&tx, Some(by), by.now_ms, action, ("rule", id), json!({ "rule_version": rule.version }))?;
        tx.commit()?;
        Ok(())
    }

    /// Alasan pada notifikasi lama tetap bisa dibaca.
    pub fn remove_rule(&self, by: &Actor<'_>, id: &str, expected_version: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        expect_version(&tx, id, expected_version)?;
        tx.execute("UPDATE notification_rules SET enabled = 0, removed = 1 WHERE id = ?1", [id])?;
        self.note(&tx, Some(by), by.now_ms, "rule.remove", ("rule", id), json!({}))?;
        tx.commit()?;
        Ok(())
    }
}

// Usulan

impl Workspace {
    /// Versi workflow yang pernah diusulkan sebuah notifikasi. Masih berlaku atau tidaknya diperiksa
    /// [`Self::accept_proposal`].
    pub fn proposed_version(&self, notification: &str, rule: &str) -> Result<String, StoreError> {
        let version = self.conn.query_row(
            "SELECT proposed_version_id FROM notification_rule_matches \
             WHERE notification_id = ?1 AND rule_id = ?2 AND outcome = 'proposed'",
            [notification, rule],
            |row| row.get(0),
        );
        version.optional()?.ok_or(StoreError::InvalidState)
    }

    /// Mengajukan run dari sebuah usulan. Orang yang menekannya menjadi pengajunya, dan run-nya tetap menunggu
    /// persetujuan.
    pub fn accept_proposal(
        &self,
        by: &Actor<'_>,
        notification: &str,
        rule: &str,
        plan: &Plan,
        epoch: i64,
        request_key: &str,
    ) -> Result<String, StoreError> {
        plan.check()?;
        let digest = plan.digest().to_string();
        let tx = self.conn.unchecked_transaction()?;
        let id = self.once(&tx, by, "proposal.accept", request_key, &[notification, rule, &digest], || {
            if open_proposal(&tx, notification, rule, by.now_ms)? != plan.version_id {
                return Err(Denied::PlanChanged.into());
            }
            let id = self.insert_flow(&tx, by, plan, epoch, Asker::Notification(notification))?;
            tx.execute(
                "UPDATE notification_rule_matches SET outcome_ref = ?3 WHERE notification_id = ?1 AND rule_id = ?2",
                [notification, rule, &id],
            )?;
            Ok(id)
        })?;
        tx.commit()?;
        Ok(id)
    }
}

/// Kolom untuk [`place`]: ID-nya, proyek tugasnya, dan jenis yang bukan tugas. Yang diarsipkan tidak bisa dibuka.
fn place_of(id: &str) -> String {
    format!(
        "{id}, (SELECT t.project_id FROM tasks t JOIN projects p ON p.id = t.project_id \
         WHERE t.id = {id} AND t.status <> 'archived' AND p.status = 'active'), \
         CASE WHEN EXISTS (SELECT 1 FROM workflow_runs r WHERE r.id = {id}) THEN 'flow' \
         WHEN EXISTS (SELECT 1 FROM vigils g WHERE g.id = {id}) THEN 'vigil' END"
    )
}

fn place(row: &Row<'_>, from: usize) -> rusqlite::Result<Option<Place>> {
    let (id, project_id, kind): (Option<String>, Option<String>, Option<String>) =
        (row.get(from)?, row.get(from + 1)?, row.get(from + 2)?);
    Ok(id.and_then(|id| match (project_id, kind.as_deref()) {
        (Some(project_id), _) => Some(Place::Task { project_id, id }),
        (None, Some("flow")) => Some(Place::Flow { id }),
        (None, Some(_)) => Some(Place::Vigil { id }),
        (None, None) => None,
    }))
}

/// Versi dari usulan yang belum diajukan, diabaikan, atau kedaluwarsa.
fn open_proposal(tx: &Connection, notification: &str, rule: &str, now_ms: i64) -> Result<String, StoreError> {
    tx.query_row(
        "SELECT m.proposed_version_id FROM notification_rule_matches m \
         JOIN inbox_notifications n ON n.id = m.notification_id WHERE m.notification_id = ?1 AND m.rule_id = ?2 \
         AND m.outcome = 'proposed' AND m.outcome_ref IS NULL AND n.state <> 'dismissed' AND n.expires_at_ms > ?3",
        params![notification, rule, now_ms],
        |row| row.get(0),
    )
    .optional()?
    .ok_or(StoreError::InvalidState)
}

fn source(conn: &Connection, key: SourceKey) -> Result<Option<Source>, StoreError> {
    let source = conn
        .query_row(
            "SELECT id, state, policy_json, journal_cursor, since_ms FROM notification_sources WHERE source_key = ?1",
            [key.as_str()],
            |row| {
                let policy: String = row.get(2)?;
                Ok(Source {
                    id: row.get(0)?,
                    state: word(row, 1, SourceState::parse)?,
                    policy: Policy::read(&policy).map_err(|error| damaged(2, error))?,
                    cursor: row.get(3)?,
                    since_ms: row.get(4)?,
                })
            },
        )
        .optional()?;
    Ok(source)
}

/// Kategori satu baris `event_journal e`, dengan `r` run-nya. `NULL` untuk yang tidak perlu dikabarkan.
fn category_of_event() -> String {
    format!(
        "CASE \
           WHEN e.event_type = 'task.status_changed' AND e.payload_json ->> 'status' = 'review' THEN 'task.review_ready' \
           WHEN e.event_type = 'task.status_changed' AND e.payload_json ->> 'reason' IN ('run.failed','run.interrupted') \
             THEN 'task.failed' \
           WHEN e.event_type = 'flow.request' THEN 'flow.approval_waiting' \
           WHEN e.event_type = 'flow.status' AND e.payload_json ->> 'status' = 'pending_approval' THEN 'flow.approval_waiting' \
           WHEN e.event_type = 'flow.end' AND e.payload_json ->> 'status' = 'needs_confirmation' THEN 'flow.confirmation_needed' \
           WHEN e.event_type = 'flow.end' AND e.payload_json ->> 'status' IN ('failed','blocked') \
             AND coalesce(e.payload_json ->> 'code', '') NOT IN ({HELD}) THEN 'flow.stopped' \
           WHEN e.event_type = 'flow.end' AND e.payload_json ->> 'status' = 'succeeded' AND NOT {HAS_LATER} \
             THEN 'flow.succeeded' \
           WHEN e.event_type = 'flow.stage' AND e.payload_json ->> 'status' = 'succeeded' THEN 'flow.succeeded' \
           WHEN e.event_type = 'flow.stage' THEN 'flow.stopped' \
           WHEN e.event_type = 'vigil.end' AND e.payload_json ->> 'status' = 'met' THEN 'vigil.met' \
           WHEN e.event_type = 'vigil.end' AND coalesce(e.payload_json ->> 'code', '') <> 'cancelled' \
             THEN 'vigil.ended' END"
    )
}

/// Kejadian yang membutuhkan orang. Kejadian lain dilewati, sehingga draf dari aturan tidak memicu aturan lagi.
fn own_events(tx: &Connection, cursor: i64) -> Result<(Vec<Captured>, i64), StoreError> {
    let mut statement = tx.prepare_cached(&format!(
        "SELECT * FROM (SELECT e.sequence, e.subject_id, e.created_at_ms, {} AS category, \
         coalesce(t.title, w.title, a.display_name, '') FROM event_journal e \
         LEFT JOIN tasks t ON e.subject_type = 'task' AND t.id = e.subject_id \
         LEFT JOIN workflow_runs r ON e.subject_type = 'flow' AND r.id = e.subject_id \
         LEFT JOIN workflow_versions v ON v.id = r.workflow_version_id \
         LEFT JOIN automation_workflows w ON w.id = v.workflow_id \
         LEFT JOIN vigils g ON e.subject_type = 'vigil' AND g.id = e.subject_id \
         LEFT JOIN automation_targets a ON a.id = g.target_id WHERE e.sequence > ?1) \
         WHERE category IS NOT NULL ORDER BY sequence LIMIT ?2",
        category_of_event()
    ))?;
    let rows = statement.query_map(params![cursor, RECEIVED_PER_READ], |row| {
        let sequence: i64 = row.get(0)?;
        let (category, text): (_, String) = (word(row, 3, Category::parse)?, row.get(4)?);
        let captured = Captured::new(SourceKey::Cosmus, category, &sequence.to_string(), row.get(2)?, &text);
        Ok((Captured { subject: row.get(1)?, ..captured }, sequence))
    })?;
    let (captured, sequences): (Vec<_>, Vec<_>) = rows.collect::<Result<Vec<_>, _>>()?.into_iter().unzip();
    Ok((captured, sequences.last().copied().unwrap_or(cursor)))
}

fn rules(conn: &Connection, filter: &str, values: impl rusqlite::Params) -> Result<Vec<Rule>, StoreError> {
    let mut statement = conn.prepare_cached(&format!(
        "SELECT r.id, r.rule_version, s.source_key, r.title, r.filter_json, r.effect, r.project_id, \
         r.workflow_version_id, r.priority, r.cooldown_ms, r.enabled, r.enabled = 1 AND {OWNER_IS_FINE}, p.display_name \
         FROM notification_rules r JOIN notification_sources s ON s.id = r.source_id \
         LEFT JOIN workspace_members p ON p.principal_id = r.approved_by \
         WHERE r.removed = 0 AND {filter} ORDER BY r.id"
    ))?;
    let rows = statement.query_map(values, |row| {
        let filter: String = row.get(4)?;
        Ok(Rule {
            id: row.get(0)?,
            version: row.get(1)?,
            source: word(row, 2, SourceKey::parse)?,
            title: row.get(3)?,
            filter: Filter::read(&filter).map_err(|error| damaged(4, error))?,
            action: action(row)?,
            cooldown_ms: row.get(9)?,
            is_enabled: row.get(10)?,
            works: row.get(11)?,
            approved_by: row.get(12)?,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

fn action(row: &Row<'_>) -> rusqlite::Result<RuleAction> {
    Ok(match word(row, 5, Effect::parse)? {
        Effect::Triage => RuleAction::Mark(word(row, 8, Priority::parse)?),
        Effect::DraftTask => RuleAction::DraftTask { project_id: row.get(6)? },
        Effect::ProposeWorkflow => RuleAction::Propose { version_id: row.get(7)? },
        Effect::ReportMetadata => RuleAction::Report,
    })
}

/// Proyek tujuannya masih terbuka, versi workflow-nya masih yang aktif, atau chat-nya masih menerima laporan.
fn is_possible(tx: &Connection, action: &RuleAction) -> Result<bool, StoreError> {
    match action {
        RuleAction::Mark(_) => Ok(true),
        RuleAction::Report => can_relay(tx),
        RuleAction::DraftTask { project_id } => match open_project(tx, project_id) {
            Ok(()) => Ok(true),
            Err(StoreError::Missing | StoreError::InvalidState) => Ok(false),
            Err(error) => Err(error),
        },
        RuleAction::Propose { version_id } => {
            let active =
                "SELECT 1 FROM automation_workflows WHERE state = 'active' AND active_version_id = ?1";
            Ok(tx.prepare_cached(active)?.exists([version_id])?)
        }
    }
}

/// Jeda dan kuota sebuah aturan, dihitung dari draf, usulan, dan kabar yang pernah dibuatnya.
fn held(tx: &Connection, rule: &Rule, now_ms: i64) -> Result<Option<MatchEnd>, StoreError> {
    let (last, today) = tx.query_row(
        "SELECT max(matched_at_ms), count(*) FILTER (WHERE matched_at_ms > ?2) FROM notification_rule_matches \
         WHERE rule_id = ?1 AND outcome IN ('drafted','proposed','relayed')",
        params![rule.id, now_ms - DAY_MS],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    Ok(pace(now_ms, last, today, rule.cooldown_ms))
}

fn expect_version(tx: &Connection, id: &str, expected: i64) -> Result<(), StoreError> {
    let version: Option<i64> = tx
        .query_row("SELECT rule_version FROM notification_rules WHERE id = ?1 AND removed = 0", [id], |row| {
            row.get(0)
        })
        .optional()?;
    match version {
        None => Err(StoreError::Missing),
        Some(version) if version == expected => Ok(()),
        Some(_) => Err(StoreError::VersionConflict),
    }
}

fn words(categories: &[Category]) -> Vec<&'static str> {
    categories.iter().map(|category| category.as_str()).collect()
}

fn read_json(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_default()
}

fn damaged(column: usize, error: impl std::error::Error + Send + Sync + 'static) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(column, Type::Text, Box::new(error))
}
