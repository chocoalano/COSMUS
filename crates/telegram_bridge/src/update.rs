//! Jawaban Bot API. Semuanya berasal dari luar, jadi hanya bentuk yang dikenal yang diteruskan.

use cosmus_domain::plain;
use serde::Deserialize;
use serde_json::Value;

use crate::is_username;

const NAME_CHARS: usize = 64;
/// Bila Telegram tidak menyebut lamanya.
const BUSY_S: u64 = 30;
const BUSY_MAX_S: u64 = 3600;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    pub id: i64,
    pub event: Event,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// Diketik sendiri oleh orangnya, di chat privatnya dengan bot.
    Message {
        from: Sender,
        text: String,
        at_ms: i64,
        /// Nomor pesan yang dibalasnya di chat itu.
        reply_to: Option<i64>,
    },
    /// Tombol di pesan bot, juga di chat privat.
    Press { id: String, from: Sender, data: String },
    /// Selain itu. Dilewati tanpa dibaca.
    Other,
}

/// Di chat privat, ID chat dan ID orangnya sama.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sender {
    pub user_id: i64,
    /// Ditulis orangnya sendiri, jadi bukan bukti siapa dia.
    pub name: String,
    pub username: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bot {
    pub id: i64,
    /// Nama pengguna bot, tanpa `@`.
    pub name: String,
}

/// Mengapa Telegram tidak memberi hasil.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum Refusal {
    #[error("Telegram menolak tokennya")]
    Token,
    #[error("bot ini sedang dibaca proses lain")]
    Conflict,
    #[error("Telegram meminta menunggu {after_s} detik")]
    Busy { after_s: u64 },
    #[error("Telegram menolak permintaannya")]
    Rejected,
    #[error("jawaban Telegram tidak dikenal")]
    Broken,
}

/// Isi `result`, atau alasan penolakannya.
pub fn answer(status: u16, body: &[u8]) -> Result<Value, Refusal> {
    let mut body: Value = serde_json::from_slice(body).unwrap_or_default();
    if status == 200 && body["ok"] == true {
        return Ok(body["result"].take());
    }
    let code = if status == 200 { body["error_code"].as_u64() } else { Some(status.into()) };
    Err(match code {
        // Token yang sudah dihapus dijawab seperti alamat yang tidak ada.
        Some(401 | 404) => Refusal::Token,
        Some(409) => Refusal::Conflict,
        Some(429) => {
            let after_s = body["parameters"]["retry_after"].as_u64().unwrap_or(BUSY_S);
            Refusal::Busy { after_s: after_s.clamp(1, BUSY_MAX_S) }
        }
        Some(400 | 403) => Refusal::Rejected,
        _ => Refusal::Broken,
    })
}

/// Hasil `getMe`.
pub fn read_bot(result: &Value) -> Option<Bot> {
    let name = result["username"].as_str().filter(|name| is_username(name))?;
    let id = result["id"].as_i64().filter(|id| *id > 0)?;
    (result["is_bot"] == true).then(|| Bot { id, name: name.into() })
}

/// ID pesan dari hasil `sendMessage`, bila memang untuk chat ini.
pub fn read_sent(result: &Value, chat_id: i64) -> Option<i64> {
    result["message_id"].as_i64().filter(|_| result["chat"]["id"].as_i64() == Some(chat_id))
}

/// Hasil `getUpdates` menurut urutannya. `None` bila ada nomor yang tidak terbaca, karena sesudahnya tidak jelas mana
/// yang sudah diproses.
pub fn read_updates(result: &Value) -> Option<Vec<Update>> {
    let read = |update: &Value| {
        let id = update["update_id"].as_i64().filter(|id| *id >= 0)?;
        Some(Update { id, event: read_event(update).unwrap_or(Event::Other) })
    };
    let mut updates = result.as_array()?.iter().map(read).collect::<Option<Vec<_>>>()?;
    updates.sort_by_key(|update| update.id);
    Some(updates)
}

fn read_event(update: &Value) -> Option<Event> {
    if let Some(message) = update.get("message") {
        let message = Message::deserialize(message).ok()?;
        let from = message.from.as_ref()?.in_private(&message.chat)?;
        let at_ms = message.date.checked_mul(1000)?;
        let reply_to = message.reply_to_message.as_ref().and_then(|replied| replied["message_id"].as_i64());
        return message.is_typed().then_some(Event::Message { from, text: message.text?, at_ms, reply_to });
    }
    let press = Press::deserialize(update.get("callback_query")?).ok()?;
    let from = press.from.in_private(&press.message?.chat)?;
    Some(Event::Press { id: press.id, from, data: press.data? })
}

#[derive(Deserialize)]
struct Message {
    date: i64,
    from: Option<User>,
    chat: Chat,
    text: Option<String>,
    reply_to_message: Option<Value>,
    forward_origin: Option<Value>,
    via_bot: Option<Value>,
    sender_chat: Option<Value>,
    business_connection_id: Option<Value>,
    is_from_offline: Option<Value>,
}

impl Message {
    /// Bukan terusan, bukan lewat bot lain, dan bukan pesan otomatis.
    fn is_typed(&self) -> bool {
        [
            &self.forward_origin,
            &self.via_bot,
            &self.sender_chat,
            &self.business_connection_id,
            &self.is_from_offline,
        ]
        .iter()
        .all(|mark| mark.is_none())
    }
}

#[derive(Deserialize)]
struct Press {
    id: String,
    from: User,
    message: Option<Pressed>,
    data: Option<String>,
}

#[derive(Deserialize)]
struct Pressed {
    chat: Chat,
}

#[derive(Deserialize)]
struct Chat {
    id: i64,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct User {
    id: i64,
    is_bot: bool,
    first_name: String,
    username: Option<String>,
}

impl User {
    fn in_private(&self, chat: &Chat) -> Option<Sender> {
        let is_own = chat.kind == "private" && chat.id == self.id && self.id > 0 && !self.is_bot;
        is_own.then(|| Sender {
            user_id: self.id,
            name: plain(&self.first_name).chars().take(NAME_CHARS).collect(),
            username: self.username.clone().filter(|name| is_username(name)),
        })
    }
}
