//! Bot Telegram ruang kerja ini: chat yang dipasangkan, update yang sudah ditangani, pesan yang keluar, dan keputusan
//! dari tombolnya. Aturannya di `docs/06-security.md` bagian "Notifikasi dan Telegram".
//!
//! Semua yang keluar adalah [`Report`]. Yang hanya untuk chat yang mengelola tim ada di `chat.rs`.

use cosmus_approval::{Denied, Digest, Plan};
use cosmus_domain::{
    automation::{Channel, Purpose},
    new_id,
    telegram::{
        BlockReason, ConnectionState, Delivery, HISTORY_MS, MESSAGE_ATTEMPTS, MESSAGE_LIFE_MS,
        OFFSET_LIFE_MS, UpdateEnd, WAITING_MAX,
    },
    work::TaskStatus,
};
use cosmus_telegram_bridge::{Bot, Counts, Report, Sender, TaskLine, Team, reference, safe_title};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use serde_json::json;

use crate::{
    Actor, Ask, NewProof, Registry, StoreError, Verdict, Workspace,
    automation::{Asker, NOTHING_LEFT, asked, write_proof},
    chat::{Does, composed, end_managing, question, write_buttons},
    hex_digest,
    inbox::{HAS_LATER, NOT_A_FAILURE},
    word,
    work::journal,
};

const DAY_MS: i64 = 24 * 60 * 60 * 1000;
/// Chat yang boleh dilayani: bot dan pairing-nya aktif, dan orangnya masih berhak mengatur ruang kerja ini.
const LIVE: &str = "p.state = 'active' AND c.state = 'active' AND EXISTS (SELECT 1 FROM workspace_members m \
                    WHERE m.principal_id = p.principal_id AND m.active = 1 AND m.role IN ('owner','admin'))";

/// Apa yang boleh dikirim tanpa diminta, dan apakah judul tugas ikut disebut. Semuanya mati pada bot baru.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ReportPolicy {
    pub automatic: bool,
    pub titles: bool,
    /// Jam perangkat untuk ringkasan harian.
    pub daily_hour: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BotLink {
    pub id: String,
    pub account_id: i64,
    pub name: String,
    /// Nama tokennya di vault OS, bukan tokennya.
    pub secret_ref: String,
    pub state: ConnectionState,
    pub blocked: Option<BlockReason>,
    pub policy: ReportPolicy,
    pub last_update_at_ms: Option<i64>,
    pub chat: Option<ChatPairing>,
    next_update: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatPairing {
    pub id: String,
    pub principal_id: String,
    /// Nama anggotanya di COSMUS.
    pub member: String,
    /// Nama di Telegram saat dipasangkan. Ditulis orangnya sendiri.
    pub person: String,
    pub user_id: i64,
    /// Boleh menjawab run baca-saja dari chat.
    pub can_approve: bool,
    /// Boleh mengelola tim: menerima semua hasil, memberi tugas, dan menjawab semua persetujuan.
    pub manages_team: bool,
    /// Orangnya masih owner atau admin aktif. Bila tidak, chat-nya tidak dilayani.
    pub is_entitled: bool,
    pub paired_at_ms: i64,
}

/// Akhir satu update dari chat yang dipasangkan.
#[derive(Debug, Clone, Copy)]
pub struct Handled<'a> {
    pub connection_id: &'a str,
    pub update_id: i64,
    pub end: UpdateEnd,
    pub digest: &'a str,
    /// Run yang dimaksud perintahnya.
    pub result_ref: Option<&'a str>,
    pub replies: &'a [Report],
}

/// Pesan yang siap dikirim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Outgoing {
    pub id: String,
    pub chat_id: i64,
    pub report: Report,
    pub attempts: u32,
    /// Teksnya, disusun dari isi database sekarang.
    pub text: String,
    /// Tombol di bawahnya.
    pub keys: Vec<Does>,
}

/// Isi acak sebuah tombol dan artinya. Yang disimpan hanya digest-nya.
#[derive(Debug, Clone, Copy)]
pub struct Button<'a> {
    pub data: &'a str,
    pub does: Does,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SendEnd {
    Sent {
        message_id: i64,
    },
    /// Pasti belum terkirim, jadi boleh dicoba lagi.
    Later {
        at_ms: i64,
    },
    Failed,
    /// Mungkin sudah sampai.
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChatMessage {
    pub id: String,
    pub report: Report,
    pub status: Delivery,
    pub created_at_ms: i64,
}

impl ReportPolicy {
    fn read(text: &str) -> Option<Self> {
        serde_json::from_str(text).ok()
    }
}

impl BotLink {
    /// Update pertama yang belum dibaca. `None` bila letaknya terlalu lama untuk dipercaya.
    pub fn offset(&self, now_ms: i64) -> Option<i64> {
        self.last_update_at_ms.filter(|last| now_ms - last < OFFSET_LIFE_MS).map(|_| self.next_update)
    }
}

impl ChatMessage {
    /// Hanya pesan yang hasilnya tidak pasti atau gagal. Pertanyaan persetujuan diminta lagi, bukan dikirim ulang.
    pub fn can_resend(&self) -> bool {
        matches!(self.status, Delivery::Unknown | Delivery::Failed) && self.report.approval().is_none()
    }
}

/// Chat yang sedang dilayani.
pub(crate) struct LiveChat {
    pub(crate) id: String,
    connection_id: String,
    principal_id: String,
    user_id: i64,
    can_approve: bool,
    /// Boleh mengelola tim.
    pub(crate) is_in_charge: bool,
    policy: ReportPolicy,
}

// Bot dan chat

impl Workspace {
    /// Bot yang terhubung, atau yang ikut pulih dari cadangan dan masih menunggu tokennya.
    pub fn bot(&self) -> Result<Option<BotLink>, StoreError> {
        let link = self
            .conn
            .query_row(
                "SELECT id, bot_account_id, bot_name, secret_ref, state, blocked_code, report_policy_json, \
                 last_update_at_ms, next_update_offset FROM telegram_connections WHERE state <> 'revoked' \
                 ORDER BY state = 'disabled', updated_at_ms DESC, id LIMIT 1",
                [],
                |row| {
                    let blocked: Option<String> = row.get(5)?;
                    Ok(BotLink {
                        id: row.get(0)?,
                        account_id: number(row, 1)?,
                        name: row.get(2)?,
                        secret_ref: row.get(3)?,
                        state: word(row, 4, ConnectionState::parse)?,
                        blocked: blocked.as_deref().and_then(BlockReason::parse),
                        policy: word(row, 6, ReportPolicy::read)?,
                        last_update_at_ms: row.get(7)?,
                        chat: None,
                        next_update: row.get(8)?,
                    })
                },
            )
            .optional()?;
        let Some(mut link) = link else { return Ok(None) };
        link.chat = self
            .conn
            .query_row(
                "SELECT p.id, p.principal_id, m.display_name, p.person_name, p.telegram_user_id, p.grant_read_approval, \
                 m.active = 1 AND m.role IN ('owner','admin'), p.paired_at_ms, \
                 EXISTS (SELECT 1 FROM chat_managers g WHERE g.pairing_id = p.id) FROM telegram_pairings p \
                 JOIN workspace_members m ON m.principal_id = p.principal_id \
                 WHERE p.connection_id = ?1 AND p.state = 'active'",
                [&link.id],
                |row| {
                    Ok(ChatPairing {
                        id: row.get(0)?,
                        principal_id: row.get(1)?,
                        member: row.get(2)?,
                        person: row.get(3)?,
                        user_id: number(row, 4)?,
                        can_approve: row.get(5)?,
                        is_entitled: row.get(6)?,
                        paired_at_ms: row.get(7)?,
                        manages_team: row.get(8)?,
                    })
                },
            )
            .optional()?;
        Ok(Some(link))
    }

    /// ID koneksi untuk bot ini bila pernah terhubung di ruang kerja ini.
    pub fn known_bot(&self, account_id: i64) -> Result<Option<String>, StoreError> {
        let known = "SELECT id FROM telegram_connections WHERE bot_account_id = ?1";
        Ok(self.conn.query_row(known, [account_id.to_string()], |row| row.get(0)).optional()?)
    }

    /// Mencatat bot yang tokennya sudah dibenarkan Telegram dan sudah tersimpan di vault. Hasilnya nama token lama
    /// yang tidak dipakai lagi. `id` dipakai bila bot ini belum pernah terhubung.
    pub fn connect_bot(
        &self,
        by: &Actor<'_>,
        id: &str,
        bot: &Bot,
        secret_ref: &str,
    ) -> Result<Option<String>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let account = bot.id.to_string();
        let other = "SELECT 1 FROM telegram_connections WHERE state IN ('pairing','active','blocked') \
                     AND bot_account_id <> ?1";
        if tx.prepare(other)?.exists([&account])? {
            return Err(StoreError::AlreadyConnected);
        }
        let known: Option<(String, String)> = tx
            .query_row(
                "SELECT id, secret_ref FROM telegram_connections WHERE bot_account_id = ?1",
                [&account],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let id = known.as_ref().map_or(id, |(id, _)| id);
        if known.is_some() {
            tx.execute(
                "UPDATE telegram_connections SET secret_ref = ?2, bot_name = ?3, blocked_code = NULL, \
                 updated_at_ms = ?4, state = CASE WHEN EXISTS (SELECT 1 FROM telegram_pairings \
                 WHERE connection_id = ?1 AND state = 'active') THEN 'active' ELSE 'pairing' END WHERE id = ?1",
                params![id, secret_ref, bot.name, by.now_ms],
            )?;
        } else {
            tx.execute(
                "INSERT INTO telegram_connections (id, bot_account_id, secret_ref, report_policy_json, state, \
                 updated_at_ms, bot_name) VALUES (?1, ?2, ?3, ?4, 'pairing', ?5, ?6)",
                params![id, account, secret_ref, policy_json(&ReportPolicy::default()), by.now_ms, bot.name],
            )?;
        }
        self.note(&tx, Some(by), by.now_ms, "telegram.connect", ("telegram", id), json!({}))?;
        tx.commit()?;
        Ok(known.map(|(_, secret)| secret))
    }

    pub fn disconnect_bot(&self, by: &Actor<'_>, id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        move_bot(&tx, id, ConnectionState::Revoked, "('disabled','pairing','active','blocked')", by.now_ms)?;
        let policy = "UPDATE telegram_connections SET report_policy_json = ?2 WHERE id = ?1";
        tx.execute(policy, [id, &policy_json(&ReportPolicy::default())])?;
        end_chats(&tx, id)?;
        self.note(&tx, Some(by), by.now_ms, "telegram.disconnect", ("telegram", id), json!({}))?;
        tx.commit()?;
        Ok(())
    }

    /// Memasangkan chat yang identitasnya sudah dilihat orangnya di desktop. Chat sebelumnya berakhir, dan izin
    /// menyetujui tidak pernah ikut.
    pub fn pair_chat(
        &self,
        by: &Actor<'_>,
        connection_id: &str,
        person: &Sender,
        proof: &NewProof<'_>,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let proof_id = write_proof(&tx, by, proof, Purpose::PairTelegram, connection_id)?;
        end_chats(&tx, connection_id)?;
        let user = person.user_id.to_string();
        let name = match &person.username {
            Some(username) => format!("{} (@{username})", person.name),
            None => person.name.clone(),
        };
        let known = "SELECT id FROM telegram_pairings WHERE connection_id = ?1 AND telegram_user_id = ?2";
        let known: Option<String> =
            tx.query_row(known, [connection_id, &user], |row| row.get(0)).optional()?;
        let id = known.clone().unwrap_or_else(new_id);
        if known.is_some() {
            tx.execute(
                "UPDATE telegram_pairings SET principal_id = ?2, person_name = ?3, grant_read_approval = 0, \
                 paired_proof_id = ?4, state = 'active', paired_at_ms = ?5 WHERE id = ?1",
                params![id, by.principal_id, name, proof_id, by.now_ms],
            )?;
        } else {
            tx.execute(
                "INSERT INTO telegram_pairings (id, connection_id, principal_id, chat_id, telegram_user_id, \
                 paired_proof_id, state, paired_at_ms, person_name) VALUES (?1, ?2, ?3, ?4, ?4, ?5, 'active', ?6, ?7)",
                params![id, connection_id, by.principal_id, user, proof_id, by.now_ms, name],
            )?;
        }
        move_bot(&tx, connection_id, ConnectionState::Active, "('pairing','active')", by.now_ms)?;
        queue(&tx, &id, &format!("paired:{proof_id}"), &Report::Paired, by.now_ms)?;
        let details = json!({ "pairing_id": id, "method": proof.method });
        self.note(&tx, Some(by), by.now_ms, "telegram.pair", ("telegram", connection_id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Mencabut chat-nya. Bot-nya tetap terhubung dan menunggu chat lain.
    pub fn revoke_chat(&self, by: &Actor<'_>, pairing_id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let connection_id = connection_of(&tx, pairing_id)?;
        end_chats(&tx, &connection_id)?;
        tx.execute(
            "UPDATE telegram_connections SET state = 'pairing', updated_at_ms = ?2 WHERE id = ?1 AND state = 'active'",
            params![connection_id, by.now_ms],
        )?;
        let details = json!({ "pairing_id": pairing_id });
        self.note(&tx, Some(by), by.now_ms, "telegram.unpair", ("telegram", &connection_id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Mengizinkan chat itu menjawab run baca-saja, dengan bukti kehadiran untuk pairing itu sendiri.
    pub fn allow_chat_approval(
        &self,
        by: &Actor<'_>,
        pairing_id: &str,
        proof: &NewProof<'_>,
    ) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let connection_id = connection_of(&tx, pairing_id)?;
        let proof_id = write_proof(&tx, by, proof, Purpose::PairTelegram, pairing_id)?;
        tx.execute(
            "UPDATE telegram_pairings SET grant_read_approval = 1, approval_proof_id = ?2 WHERE id = ?1",
            [pairing_id, &proof_id],
        )?;
        let details = json!({ "pairing_id": pairing_id, "method": proof.method });
        self.note(
            &tx,
            Some(by),
            by.now_ms,
            "telegram.allow_approval",
            ("telegram", &connection_id),
            details,
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn forbid_chat_approval(&self, by: &Actor<'_>, pairing_id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let connection_id = connection_of(&tx, pairing_id)?;
        tx.execute("UPDATE telegram_pairings SET grant_read_approval = 0 WHERE id = ?1", [pairing_id])?;
        tx.execute("DELETE FROM telegram_callback_grants WHERE pairing_id = ?1", [pairing_id])?;
        let details = json!({ "pairing_id": pairing_id });
        self.note(
            &tx,
            Some(by),
            by.now_ms,
            "telegram.forbid_approval",
            ("telegram", &connection_id),
            details,
        )?;
        tx.commit()?;
        Ok(())
    }

    pub fn set_report_policy(
        &self,
        by: &Actor<'_>,
        connection_id: &str,
        policy: &ReportPolicy,
    ) -> Result<(), StoreError> {
        if policy.daily_hour.is_some_and(|hour| hour > 23) {
            return Err(StoreError::InvalidSetting);
        }
        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE telegram_connections SET report_policy_json = ?2, updated_at_ms = ?3 \
             WHERE id = ?1 AND state IN ('pairing','active','blocked')",
            params![connection_id, policy_json(policy), by.now_ms],
        )?;
        if changed == 0 {
            return Err(StoreError::InvalidState);
        }
        let details = json!({
            "automatic": policy.automatic, "titles": policy.titles, "daily_hour": policy.daily_hour,
        });
        self.note(&tx, Some(by), by.now_ms, "telegram.policy", ("telegram", connection_id), details)?;
        tx.commit()?;
        Ok(())
    }

    /// Menghentikan integrasinya karena jawaban Telegram. Hanya orang yang bisa menyalakannya lagi.
    pub fn block_bot(&self, id: &str, reason: BlockReason, now_ms: i64) -> Result<bool, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute(
            "UPDATE telegram_connections SET state = 'blocked', blocked_code = ?2, updated_at_ms = ?3 \
             WHERE id = ?1 AND state IN ('pairing','active')",
            params![id, reason.as_str(), now_ms],
        )?;
        if changed == 1 {
            let details = json!({ "reason": reason.as_str() });
            self.note(&tx, None, now_ms, "telegram.block", ("telegram", id), details)?;
        }
        tx.commit()?;
        Ok(changed == 1)
    }

    pub fn unblock_bot(&self, by: &Actor<'_>, id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let paired = "SELECT 1 FROM telegram_pairings WHERE connection_id = ?1 AND state = 'active'";
        let state = if tx.prepare(paired)?.exists([id])? {
            ConnectionState::Active
        } else {
            ConnectionState::Pairing
        };
        move_bot(&tx, id, state, "('blocked')", by.now_ms)?;
        self.note(&tx, Some(by), by.now_ms, "telegram.unblock", ("telegram", id), json!({}))?;
        tx.commit()?;
        Ok(())
    }
}

// Update

impl Workspace {
    pub fn knows_update(&self, connection_id: &str, update_id: i64) -> Result<bool, StoreError> {
        let known = "SELECT 1 FROM telegram_updates WHERE connection_id = ?1 AND update_id = ?2";
        Ok(self.conn.prepare_cached(known)?.exists(params![connection_id, update_id])?)
    }

    /// Mencatat hasil sebuah update, mengantrekan jawabannya, dan memajukan letak baca dalam satu transaksi.
    pub fn finish_update(&self, handled: &Handled<'_>, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let chat = live_chat(&tx)?.filter(|chat| chat.connection_id == handled.connection_id);
        let chat = chat.ok_or(StoreError::InvalidState)?;
        tx.execute(
            "INSERT INTO telegram_updates (connection_id, update_id, pairing_id, status, request_digest, result_ref, \
             handled_at_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                handled.connection_id,
                handled.update_id,
                chat.id,
                handled.end.as_str(),
                handled.digest,
                handled.result_ref,
                now_ms
            ],
        )?;
        for (index, reply) in handled.replies.iter().enumerate() {
            queue(&tx, &chat.id, &format!("update:{}:{index}", handled.update_id), reply, now_ms)?;
        }
        advance_offset(&tx, handled.connection_id, handled.update_id, now_ms)?;
        tx.commit()?;
        Ok(())
    }

    /// Melewati update sampai `last` tanpa mencatatnya, misalnya dari orang asing.
    pub fn skip_updates(&self, connection_id: &str, last: i64, now_ms: i64) -> Result<(), StoreError> {
        advance_offset(&self.conn, connection_id, last, now_ms)
    }
}

// Pesan

impl Workspace {
    pub fn queue_test(&self, by: &Actor<'_>) -> Result<String, StoreError> {
        let chat = live_chat(&self.conn)?.ok_or(StoreError::InvalidState)?;
        let id = queue(&self.conn, &chat.id, &format!("test:{}", new_id()), &Report::Test, by.now_ms)?;
        id.ok_or(StoreError::InvalidState)
    }

    /// Mengantrekan ringkasan untuk satu tanggal. `false` bila sudah pernah, atau laporan otomatisnya mati.
    pub fn queue_daily(&self, date: &str, report: &Report, now_ms: i64) -> Result<bool, StoreError> {
        let Some(chat) = live_chat(&self.conn)?.filter(|chat| chat.policy.automatic) else {
            return Ok(false);
        };
        Ok(queue(&self.conn, &chat.id, &format!("daily:{date}"), report, now_ms)?.is_some())
    }

    /// Relay sebuah aturan: hanya sumber dan kategorinya.
    pub(crate) fn queue_notice(
        &self,
        tx: &Connection,
        (rule, notification): (&str, &str),
        report: &Report,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let chat = live_chat(tx)?.ok_or(StoreError::InvalidState)?;
        queue(tx, &chat.id, &format!("rule:{rule}:{notification}"), report, now_ms)?;
        Ok(())
    }

    /// Pesan berikutnya yang sudah waktunya. Yang terlalu lama atau tidak berguna lagi dibatalkan di sini.
    pub fn next_message(&self, now_ms: i64) -> Result<Option<Outgoing>, StoreError> {
        self.conn.execute(
            "UPDATE telegram_outbox SET status = 'cancelled' WHERE status = 'queued' AND created_at_ms <= \
             CASE WHEN report_redacted_json ->> '$.about.kind' IN ('result','held') THEN ?2 ELSE ?1 END",
            [now_ms - MESSAGE_LIFE_MS, now_ms - DAY_MS],
        )?;
        let Some(chat) = live_chat(&self.conn)? else { return Ok(None) };
        let next = "SELECT id, report_redacted_json, attempts FROM telegram_outbox WHERE pairing_id = ?1 \
                    AND status = 'queued' AND next_attempt_at_ms <= ?2 ORDER BY created_at_ms, rowid LIMIT 1";
        loop {
            let found: Option<(String, String, u32)> = self
                .conn
                .query_row(next, params![chat.id, now_ms], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
                .optional()?;
            let Some((id, text, attempts)) = found else { return Ok(None) };
            let mut end = Delivery::Failed;
            if let Some(report) = Report::read(&text) {
                end = Delivery::Cancelled;
                if is_wanted(&self.conn, &chat, &report, now_ms)?
                    && let Some(whole) = composed(&self.conn, &report, now_ms)?
                {
                    let (text, keys) = (whole.text, whole.keys);
                    return Ok(Some(Outgoing { id, chat_id: chat.user_id, report, attempts, text, keys }));
                }
            }
            self.conn.execute("UPDATE telegram_outbox SET status = ?2 WHERE id = ?1", [&id, end.as_str()])?;
        }
    }

    /// Menandai pesannya sedang dikirim dan menerbitkan tombolnya dalam satu transaksi. Pesannya baru boleh keluar
    /// sesudah ini berhasil. Yang isinya berubah sejak disusun ditolak, dan disusun lagi pada putaran berikutnya.
    pub fn dispatch_message(
        &self,
        message: &Outgoing,
        buttons: &[Button<'_>],
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let id = message.id.as_str();
        let tx = self.conn.unchecked_transaction()?;
        let chat = live_chat(&tx)?.ok_or(StoreError::InvalidState)?;
        let text: String = tx
            .query_row(
                "UPDATE telegram_outbox SET status = 'sending', attempts = attempts + 1 \
                 WHERE id = ?1 AND pairing_id = ?2 AND status = 'queued' RETURNING report_redacted_json",
                [id, &chat.id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::InvalidState)?;
        let report = Report::read(&text).ok_or(StoreError::DamagedRow)?;
        let whole = composed(&tx, &report, now_ms)?.ok_or(StoreError::InvalidState)?;
        let is_same =
            whole.text == message.text && buttons.iter().map(|button| button.does).eq(whole.keys.clone());
        if !is_same || !is_wanted(&tx, &chat, &report, now_ms)? {
            return Err(StoreError::InvalidState);
        }
        if let Some(approval_id) = report.approval() {
            tx.execute("DELETE FROM telegram_callback_grants WHERE approval_id = ?1", [approval_id])?;
            for button in buttons {
                let decision = if button.does == Does::Approve { "approve" } else { "reject" };
                tx.execute(
                    "INSERT INTO telegram_callback_grants (opaque_id_digest, pairing_id, approval_id, decision, \
                     expires_at_ms) SELECT ?1, ?2, id, ?4, expires_at_ms FROM approval_requests WHERE id = ?3",
                    [hex_digest(button.data).as_str(), &chat.id, approval_id, decision],
                )?;
            }
        } else {
            write_buttons(&tx, (&chat.id, id), &whole, buttons, now_ms)?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn settle_message(&self, id: &str, end: SendEnd, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let attempts: u32 = tx
            .query_row(
                "SELECT attempts FROM telegram_outbox WHERE id = ?1 AND status = 'sending'",
                [id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(StoreError::InvalidState)?;
        let (status, message_id, next) = match end {
            SendEnd::Sent { message_id } => (Delivery::Sent, Some(message_id.to_string()), now_ms),
            SendEnd::Later { at_ms } if attempts < MESSAGE_ATTEMPTS => (Delivery::Queued, None, at_ms),
            SendEnd::Later { .. } | SendEnd::Failed => (Delivery::Failed, None, now_ms),
            SendEnd::Unknown => (Delivery::Unknown, None, now_ms),
        };
        tx.execute(
            "UPDATE telegram_outbox SET status = ?2, telegram_message_id = ?3, next_attempt_at_ms = ?4 WHERE id = ?1",
            params![id, status.as_str(), message_id, next],
        )?;
        let payload = json!({ "outbox_id": id, "status": status.as_str() });
        journal(&tx, ("message", id), "telegram.delivery_changed", &payload, now_ms)?;
        tx.commit()?;
        Ok(())
    }

    /// Pesan yang prosesnya mati di tengah pengiriman mungkin sudah sampai.
    pub fn recover_messages(&self, now_ms: i64) -> Result<usize, StoreError> {
        let update =
            "UPDATE telegram_outbox SET status = 'unknown', next_attempt_at_ms = ?1 WHERE status = 'sending'";
        Ok(self.conn.execute(update, [now_ms])?)
    }

    /// Seseorang meminta pesan itu dikirim lagi, walaupun mungkin sampai dua kali.
    pub fn resend_message(&self, by: &Actor<'_>, id: &str) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let message = messages(&tx, "id = ?1", params![id, 1])?.pop().ok_or(StoreError::Missing)?;
        let chat = live_chat(&tx)?.ok_or(StoreError::InvalidState)?;
        let changed = tx.execute(
            "UPDATE telegram_outbox SET status = 'queued', attempts = 0, next_attempt_at_ms = ?3, created_at_ms = ?3 \
             WHERE id = ?1 AND pairing_id = ?2 AND ?4",
            params![id, chat.id, by.now_ms, message.can_resend()],
        )?;
        if changed == 0 {
            return Err(StoreError::InvalidState);
        }
        self.note(&tx, Some(by), by.now_ms, "telegram.resend", ("message", id), json!({}))?;
        tx.commit()?;
        Ok(())
    }

    /// Yang terbaru lebih dulu.
    pub fn messages(&self, limit: usize) -> Result<Vec<ChatMessage>, StoreError> {
        messages(&self.conn, "?1 IS NULL", params![None::<&str>, limit])
    }

    pub fn purge_telegram(&self, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let before = now_ms - HISTORY_MS;
        tx.execute("DELETE FROM telegram_updates WHERE handled_at_ms < ?1", [before])?;
        // Tombol yang dipakai adalah persetujuan sebuah pengiriman, yang berlaku paling lama 30 menit.
        tx.execute("DELETE FROM chat_buttons WHERE expires_at_ms < ?1", [now_ms - DAY_MS])?;
        tx.execute(
            "DELETE FROM telegram_outbox WHERE created_at_ms < ?1 AND status NOT IN ('queued','sending')",
            [before],
        )?;
        tx.execute("DELETE FROM telegram_callback_grants WHERE expires_at_ms <= ?1", [now_ms])?;
        tx.commit()?;
        Ok(())
    }
}

// Run dan keputusan dari chat

impl Workspace {
    /// Menulis run yang menunggu persetujuan. Update yang sama selalu menghasilkan run yang sama.
    pub fn request_from_chat(
        &self,
        by: &Actor<'_>,
        plan: &Plan,
        epoch: i64,
        update_id: i64,
    ) -> Result<String, StoreError> {
        plan.check()?;
        let tx = self.conn.unchecked_transaction()?;
        let chat = own_chat(&tx, by)?;
        let key = format!("telegram:{}:{update_id}", chat.connection_id);
        let id = self.once(&tx, by, "flow.request", &key, &[&plan.digest().to_string()], || {
            let waiting = "SELECT count(*) FROM workflow_runs WHERE origin = 'telegram' AND status = 'pending_approval'";
            if tx.query_row(waiting, [], |row| row.get::<_, usize>(0))? >= WAITING_MAX {
                return Err(StoreError::QueueFull);
            }
            self.insert_flow(&tx, by, plan, epoch, Asker::Chat)
        })?;
        tx.commit()?;
        Ok(id)
    }

    /// Menanyakan yang ditunggu sebuah run lewat chat. Pertanyaan yang sedang terbuka di desktop tidak diganggu. Chat
    /// yang mengelola tim ditanya semuanya dengan nilai lengkapnya. Yang lain hanya run baca-saja. `None` bila
    /// pertanyaannya tidak muat di satu pesan, sehingga hanya bisa dijawab di desktop.
    pub fn ask_in_chat(&self, by: &Actor<'_>, run_id: &str) -> Result<Option<Ask>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let chat = own_chat(&tx, by)?;
        if !chat.can_approve && !chat.is_in_charge {
            return Err(Denied::ApproverNotAllowed.into());
        }
        let at_desk = "SELECT 1 FROM approval_requests a WHERE a.workflow_run_id = ?1 AND a.state = 'pending' \
                       AND a.allow_telegram = 0 AND a.expires_at_ms > ?2 \
                       AND NOT EXISTS (SELECT 1 FROM chat_approvals q WHERE q.approval_id = a.id)";
        if tx.prepare(at_desk)?.exists(params![run_id, by.now_ms])? {
            return Err(StoreError::InvalidState);
        }
        let ask = self.ask(&tx, by, run_id, Channel::Telegram)?;
        if chat.is_in_charge {
            let about = Team::Consent { approval_id: ask.id.clone(), run_id: run_id.into() };
            let report = Report::Team { about };
            let is_short = composed(&tx, &report, by.now_ms)?.is_some();
            let key = format!("ask:{}", question(&tx, run_id)?);
            if !is_short {
                tx.rollback()?;
                let report = Report::Team { about: Team::AtDesk { run_id: run_id.into() } };
                queue(&self.conn, &chat.id, &key, &report, by.now_ms)?;
                return Ok(None);
            }
            // Pertanyaan pertama memakai kunci tetap, supaya COSMUS tidak menanyakannya sendiri dua kali.
            if queue(&tx, &chat.id, &key, &report, by.now_ms)?.is_none() {
                queue(&tx, &chat.id, &format!("ask:{}", new_id()), &report, by.now_ms)?;
            }
            tx.commit()?;
            return Ok(Some(ask));
        }
        let mut apps: Vec<String> = Vec::new();
        for step in &ask.plan.steps {
            let name = safe_title(&step.target.name);
            if !apps.contains(&name) {
                apps.push(name);
            }
        }
        let report = Report::ApprovalRequest {
            reference: reference(run_id).into(),
            title: safe_title(&ask.title),
            apps,
            steps: ask.plan.steps.len(),
            approval_id: ask.id.clone(),
        };
        queue(&tx, &chat.id, &format!("ask:{}", new_id()), &report, by.now_ms)?;
        tx.commit()?;
        Ok(Some(ask))
    }

    /// Memakai sebuah tombol satu kali dan mencatat keputusannya di jurnal yang sama dengan desktop. Hasilnya run-nya
    /// dan apakah disetujui.
    pub fn decide_from_chat(&self, by: &Actor<'_>, data: &str) -> Result<(String, bool), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let chat = own_chat(&tx, by)?;
        let button = hex_digest(data);
        let (approval_id, approve, expires_at_ms): (String, bool, i64) = tx
            .query_row(
                "SELECT approval_id, decision = 'approve', expires_at_ms FROM telegram_callback_grants \
                 WHERE opaque_id_digest = ?1 AND pairing_id = ?2 AND used_at_ms IS NULL",
                [&button, &chat.id],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?
            .ok_or(StoreError::Missing)?;
        if by.now_ms >= expires_at_ms {
            return Err(Denied::ApprovalExpired.into());
        }
        tx.execute(
            "UPDATE telegram_callback_grants SET used_at_ms = ?2 WHERE opaque_id_digest = ?1",
            params![button, by.now_ms],
        )?;
        let asked = asked(&tx, &approval_id)?;
        let digest = |text: &str| Digest::parse(text).ok_or(StoreError::DamagedRow);
        let verdict = Verdict {
            approval_id: &approval_id,
            plan_digest: digest(&asked.plan_digest)?,
            scope_digest: digest(&asked.scope_digest)?,
            approve,
        };
        self.decide_in(tx, by, &verdict, None, Channel::Telegram)?;
        Ok((asked.run_id, approve))
    }

    /// Run yang belum selesai dengan kode pendek itu. Kode yang cocok dengan dua run tidak dipakai.
    pub fn flow_by_reference(&self, code: &str) -> Result<Option<String>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT id FROM workflow_runs WHERE substr(id, -8) = ?1 \
             AND status IN ('draft','pending_approval','queued','running') LIMIT 2",
        )?;
        let mut found = statement.query_map([code], |row| row.get(0))?.collect::<Result<Vec<_>, _>>()?;
        Ok(if found.len() == 1 { found.pop() } else { None })
    }
}

// Isi laporan

impl Workspace {
    pub fn report_counts(&self, now_ms: i64) -> Result<Counts, StoreError> {
        let (waiting_tasks, in_progress, in_review) = self.conn.query_row(
            "SELECT count(*) FILTER (WHERE t.status IN ('draft','ready','queued','revision_requested')), \
             count(*) FILTER (WHERE t.status = 'running'), count(*) FILTER (WHERE t.status = 'review') \
             FROM tasks t JOIN projects p ON p.id = t.project_id AND p.status = 'active'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )?;
        let (waiting_runs, running, unsure_runs, finished_runs, failed_runs) = self.conn.query_row(
            &format!(
                "SELECT count(*) FILTER (WHERE r.status = 'pending_approval'), \
                 count(*) FILTER (WHERE r.status IN ('queued','running')), \
                 count(*) FILTER (WHERE r.status = 'needs_confirmation'), \
                 count(*) FILTER (WHERE r.status = 'succeeded' AND r.finished_at_ms > ?1 \
                   AND (NOT {HAS_LATER} OR r.follow_code = '{NOTHING_LEFT}')), \
                 count(*) FILTER (WHERE r.finished_at_ms > ?1 AND (r.status IN ('failed','blocked') \
                     AND coalesce(r.error_code, '') NOT IN ({NOT_A_FAILURE}) \
                   OR r.status = 'succeeded' AND r.follow_code NOT IN ('{NOTHING_LEFT}',{NOT_A_FAILURE}) \
                     AND NOT EXISTS (SELECT 1 FROM workflow_runs n WHERE n.resumed_from = r.id))) FROM workflow_runs r"
            ),
            [now_ms - DAY_MS],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
        )?;
        let tokens = self.conn.query_row(
            "SELECT coalesce(sum(total_tokens), 0) FROM usage_receipts WHERE recorded_at_ms > ?1",
            [now_ms - DAY_MS],
            |row| row.get(0),
        )?;
        Ok(Counts {
            waiting_tasks,
            in_progress,
            in_review,
            waiting_runs,
            unsure_runs,
            running,
            finished_runs,
            failed_runs,
            tokens,
        })
    }

    /// Tugas yang belum selesai, yang menunggu orang lebih dulu. Judulnya masih seperti yang ditulis.
    pub fn open_tasks(&self, limit: usize) -> Result<Vec<TaskLine>, StoreError> {
        let mut statement = self.conn.prepare(
            "SELECT t.status, t.title FROM tasks t JOIN projects p ON p.id = t.project_id AND p.status = 'active' \
             WHERE t.status NOT IN ('approved','archived') ORDER BY CASE t.status WHEN 'review' THEN 0 \
             WHEN 'running' THEN 1 WHEN 'queued' THEN 2 ELSE 3 END, t.created_at_ms, t.id LIMIT ?1",
        )?;
        let rows = statement.query_map([limit], |row| {
            Ok(TaskLine { status: word(row, 0, TaskStatus::parse)?, title: row.get(1)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

impl Registry {
    /// Mengikat bot ke satu ruang kerja di perangkat ini, sebelum ruang kerjanya mencatat botnya.
    pub fn bind_bot(
        &self,
        account_id: &str,
        workspace_id: &str,
        connection_id: &str,
        now_ms: i64,
    ) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "INSERT INTO telegram_bot_bindings (bot_account_id, workspace_id, connection_id, binding_state, \
             updated_at_ms) VALUES (?1, ?2, ?3, 'provisioning', ?4) ON CONFLICT (bot_account_id) DO UPDATE \
             SET connection_id = excluded.connection_id, updated_at_ms = excluded.updated_at_ms \
             WHERE workspace_id = excluded.workspace_id",
            params![account_id, workspace_id, connection_id, now_ms],
        )?;
        if changed == 1 { Ok(()) } else { Err(StoreError::BotTaken) }
    }

    /// Menyamakan ikatan dengan bot yang benar-benar terhubung di ruang kerja itu, juga setelah proses mati.
    pub fn settle_bots(&self, workspace_id: &str, live: Option<&str>, now_ms: i64) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "DELETE FROM telegram_bot_bindings WHERE workspace_id = ?1 AND bot_account_id IS NOT ?2",
            params![workspace_id, live],
        )?;
        tx.execute(
            "UPDATE telegram_bot_bindings SET binding_state = 'active', updated_at_ms = ?2 \
             WHERE workspace_id = ?1 AND binding_state <> 'active'",
            params![workspace_id, now_ms],
        )?;
        tx.commit()?;
        Ok(())
    }
}

/// Chat yang bisa menerima laporan otomatis.
pub(crate) fn can_relay(tx: &Connection) -> Result<bool, StoreError> {
    Ok(live_chat(tx)?.is_some_and(|chat| chat.policy.automatic))
}

pub(crate) fn live_chat(conn: &Connection) -> Result<Option<LiveChat>, StoreError> {
    let sql = format!(
        "SELECT p.id, c.id, p.principal_id, p.telegram_user_id, p.grant_read_approval, c.report_policy_json, \
         EXISTS (SELECT 1 FROM chat_managers g WHERE g.pairing_id = p.id) \
         FROM telegram_pairings p JOIN telegram_connections c ON c.id = p.connection_id WHERE {LIVE}"
    );
    let chat = conn.prepare_cached(&sql)?.query_row([], |row| {
        Ok(LiveChat {
            id: row.get(0)?,
            connection_id: row.get(1)?,
            principal_id: row.get(2)?,
            user_id: number(row, 3)?,
            can_approve: row.get(4)?,
            policy: word(row, 5, ReportPolicy::read)?,
            is_in_charge: row.get(6)?,
        })
    });
    Ok(chat.optional()?)
}

/// Chat milik orang yang sesinya sedang dipakai.
pub(crate) fn own_chat(tx: &Connection, by: &Actor<'_>) -> Result<LiveChat, StoreError> {
    live_chat(tx)?.filter(|chat| chat.principal_id == by.principal_id).ok_or(StoreError::Missing)
}

/// Laporan otomatis hanya selama dinyalakan, pertanyaan hanya selama masih bisa dijawab, dan kabar tim hanya selama chat
/// itu mengelolanya.
fn is_wanted(tx: &Connection, chat: &LiveChat, report: &Report, now_ms: i64) -> Result<bool, StoreError> {
    if report.team().is_some() && !chat.is_in_charge {
        return Ok(false);
    }
    if let Some(approval) = report.approval() {
        let open =
            "SELECT 1 FROM approval_requests WHERE id = ?1 AND state = 'pending' AND expires_at_ms > ?2";
        let may_answer = chat.can_approve || chat.is_in_charge;
        return Ok(may_answer && tx.prepare_cached(open)?.exists(params![approval, now_ms])?);
    }
    Ok(chat.policy.automatic || !report.is_automatic())
}

pub(crate) fn queue(
    tx: &Connection,
    pairing_id: &str,
    key: &str,
    report: &Report,
    now_ms: i64,
) -> Result<Option<String>, StoreError> {
    let id = new_id();
    let added = tx.execute(
        "INSERT INTO telegram_outbox (id, pairing_id, dedupe_key, report_redacted_json, status, next_attempt_at_ms, \
         created_at_ms) VALUES (?1, ?2, ?3, ?4, 'queued', ?5, ?5) ON CONFLICT (pairing_id, dedupe_key) DO NOTHING",
        params![id, pairing_id, key, report.to_json(), now_ms],
    )?;
    Ok((added == 1).then_some(id))
}

/// Pesan yang tidak terbaca versi ini dilewati: ia juga tidak pernah dikirim, dan satu pesan tidak boleh menahan seluruh
/// workspace.
fn messages(
    conn: &Connection,
    filter: &str,
    values: impl rusqlite::Params,
) -> Result<Vec<ChatMessage>, StoreError> {
    let mut statement = conn.prepare(&format!(
        "SELECT id, report_redacted_json, status, created_at_ms FROM telegram_outbox WHERE {filter} \
         ORDER BY created_at_ms DESC, rowid DESC LIMIT ?2"
    ))?;
    let rows = statement.query_map(values, |row| {
        let Some(report) = Report::read(&row.get::<_, String>(1)?) else { return Ok(None) };
        Ok(Some(ChatMessage {
            id: row.get(0)?,
            report,
            status: word(row, 2, Delivery::parse)?,
            created_at_ms: row.get(3)?,
        }))
    })?;
    Ok(rows.filter_map(Result::transpose).collect::<Result<_, _>>()?)
}

/// Letak baca hanya maju, kecuali yang lama sudah tidak dipakai lagi karena Telegram bisa mengacak nomornya.
fn advance_offset(tx: &Connection, connection_id: &str, last: i64, now_ms: i64) -> Result<(), StoreError> {
    tx.execute(
        "UPDATE telegram_connections SET last_update_at_ms = ?3, next_update_offset = CASE \
         WHEN last_update_at_ms > ?4 THEN max(next_update_offset, ?2) ELSE ?2 END WHERE id = ?1",
        params![connection_id, last.saturating_add(1), now_ms, now_ms - OFFSET_LIFE_MS],
    )?;
    Ok(())
}

fn move_bot(
    tx: &Connection,
    id: &str,
    to: ConnectionState,
    from: &str,
    now_ms: i64,
) -> Result<(), StoreError> {
    let changed = tx.execute(
        &format!(
            "UPDATE telegram_connections SET state = ?2, blocked_code = NULL, updated_at_ms = ?3 \
             WHERE id = ?1 AND state IN {from}"
        ),
        params![id, to.as_str(), now_ms],
    )?;
    if changed == 1 { Ok(()) } else { Err(StoreError::InvalidState) }
}

pub(crate) fn connection_of(tx: &Connection, pairing_id: &str) -> Result<String, StoreError> {
    let sql = "SELECT connection_id FROM telegram_pairings WHERE id = ?1 AND state = 'active'";
    tx.query_row(sql, [pairing_id], |row| row.get(0)).optional()?.ok_or(StoreError::Missing)
}

/// Mencabut chat bot ini beserta tombol dan pesannya yang belum terkirim.
fn end_chats(tx: &Connection, connection_id: &str) -> Result<(), StoreError> {
    const ITS: &str = "pairing_id IN (SELECT id FROM telegram_pairings WHERE connection_id = ?1)";
    end_managing(tx, ITS, connection_id)?;
    tx.execute(&format!("DELETE FROM telegram_callback_grants WHERE {ITS}"), [connection_id])?;
    tx.execute(
        &format!(
            "UPDATE telegram_outbox SET status = CASE status WHEN 'sending' THEN 'unknown' ELSE 'cancelled' END \
             WHERE {ITS} AND status IN ('queued','sending')"
        ),
        [connection_id],
    )?;
    tx.execute(
        "UPDATE telegram_pairings SET state = 'revoked', grant_read_approval = 0 WHERE connection_id = ?1",
        [connection_id],
    )?;
    Ok(())
}

fn policy_json(policy: &ReportPolicy) -> String {
    json!(policy).to_string()
}

/// ID Telegram disimpan sebagai teks bilangan desimal.
fn number(row: &Row<'_>, column: usize) -> rusqlite::Result<i64> {
    word(row, column, |text| text.parse().ok())
}
