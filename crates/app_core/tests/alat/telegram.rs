//! Bot API tiruan di loopback. `getUpdates` menunggu seperti yang asli, sebuah update hilang hanya setelah dilewati
//! `offset`, dan setiap permintaan tercatat.

use std::{
    collections::{HashMap, VecDeque},
    io::{BufRead, BufReader, Read, Write},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::{Duration, Instant},
};

use serde_json::{Value, json};

pub const BOT: i64 = 123_456_789;
pub const BOT_NAME: &str = "contoh_bot";
pub const TOKEN: &str = "123456789:AAFcontohTokenUntukTes-_0123456789";
/// Akun Telegram pemilik ruang kerja di tes.
pub const OWNER: i64 = 5_550_001;

#[derive(Debug, Clone)]
pub enum Fault {
    Status(u16, Value),
    /// Permintaannya diterima, lalu koneksinya putus tanpa jawaban.
    Cut,
    /// Permintaannya diterima, lalu tidak pernah dijawab.
    Hold,
    /// Dijawab seperti biasa, tetapi baru setelah [`FakeTelegram::let_through`].
    Late,
}

#[derive(Default)]
pub struct Book {
    updates: Vec<Value>,
    last_update: i64,
    /// Isi setiap `sendMessage`, juga yang gagal dijawab.
    pub sent: Vec<Value>,
    pub acknowledged: Vec<String>,
    /// Isi setiap `getUpdates`.
    pub polls: Vec<Value>,
    /// `getUpdates` yang koneksinya masih terbuka.
    pub open_polls: usize,
    /// Path setiap permintaan.
    pub paths: Vec<String>,
    faults: HashMap<&'static str, VecDeque<Fault>>,
    pub account: Option<Value>,
    is_let_through: bool,
}

#[derive(Clone)]
pub struct FakeTelegram {
    pub addr: SocketAddr,
    book: Arc<Mutex<Book>>,
}

impl FakeTelegram {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let own = Self { addr: listener.local_addr().unwrap(), book: Arc::default() };
        own.book().last_update = 700;
        let server = own.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (own, stream) = (server.clone(), stream.unwrap());
                thread::spawn(move || own.answer(&stream));
            }
        });
        own
    }

    pub fn base(&self) -> url::Url {
        url::Url::parse(&format!("http://{}", self.addr)).unwrap()
    }

    pub fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap()
    }

    /// Teks semua pesan yang pernah dikirim ke chat ini.
    pub fn texts(&self, chat: i64) -> Vec<String> {
        let book = self.book();
        let own = book.sent.iter().filter(|message| message["chat_id"] == chat);
        own.map(|message| message["text"].as_str().unwrap().to_owned()).collect()
    }

    /// Isi tombol pertama dan kedua pada pesan terakhir yang punya tombol.
    pub fn buttons(&self) -> Option<(String, String)> {
        let book = self.book();
        let row = |message: &Value| message["reply_markup"]["inline_keyboard"][0].as_array().cloned();
        let row = book.sent.iter().rev().find_map(row)?;
        let data = |button: &Value| button["callback_data"].as_str().unwrap().to_owned();
        Some((data(&row[0]), data(&row[1])))
    }

    /// Tulisan dan isi semua tombol pada pesan terakhir yang memuat `text`.
    pub fn keys(&self, text: &str) -> Vec<(String, String)> {
        let book = self.book();
        let is_meant = |message: &&Value| message["text"].as_str().unwrap().contains(text);
        let Some(message) = book.sent.iter().rev().find(is_meant) else { return Vec::new() };
        let row = message["reply_markup"]["inline_keyboard"][0].as_array().cloned().unwrap_or_default();
        let part = |button: &Value, name: &str| button[name].as_str().unwrap().to_owned();
        row.iter().map(|button| (part(button, "text"), part(button, "callback_data"))).collect()
    }

    /// Permintaan berikutnya ke `method` dijawab dengan ini.
    pub fn fault(&self, method: &'static str, fault: Fault) {
        self.book().faults.entry(method).or_default().push_back(fault);
    }

    pub fn let_through(&self) {
        self.book().is_let_through = true;
    }

    /// Menaruh sebuah update dan mengembalikan nomornya.
    pub fn push(&self, kind: &str, content: Value) -> i64 {
        let mut book = self.book();
        book.last_update += 1;
        let id = book.last_update;
        book.updates.push(json!({ "update_id": id, kind: content }));
        id
    }

    /// Telegram mengirim update lama sekali lagi, dengan nomor yang sama.
    pub fn repeat(&self, id: i64, kind: &str, content: Value) {
        self.book().updates.push(json!({ "update_id": id, kind: content }));
    }

    pub fn say(&self, from: i64, text: &str, at_ms: i64) -> i64 {
        self.push("message", typed(from, text, at_ms))
    }

    pub fn press(&self, from: i64, data: &str) -> i64 {
        let message = json!({ "message_id": 5, "date": 0, "chat": chat(from) });
        let press =
            json!({ "id": format!("tekan-{data}"), "from": user(from), "message": message, "data": data });
        self.push("callback_query", press)
    }

    fn answer(&self, stream: &TcpStream) -> Option<()> {
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let path = line.split_whitespace().nth(1)?.to_owned();
        let mut length = 0;
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).ok()?;
            let Some((name, value)) = line.trim_end().split_once(':') else { break };
            if name.eq_ignore_ascii_case("content-length") {
                length = value.trim().parse().ok()?;
            }
        }
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        let body: Value = serde_json::from_slice(&body).ok()?;
        let method = path.rsplit('/').next()?.to_owned();
        let fault = {
            let mut book = self.book();
            book.paths.push(path);
            match method.as_str() {
                "getUpdates" => book.polls.push(body.clone()),
                "sendMessage" => book.sent.push(body.clone()),
                "answerCallbackQuery" => {
                    book.acknowledged.push(body["callback_query_id"].as_str()?.to_owned());
                }
                _ => {}
            }
            book.faults.get_mut(method.as_str()).and_then(VecDeque::pop_front)
        };
        while matches!(fault, Some(Fault::Late)) && !std::mem::take(&mut self.book().is_let_through) {
            thread::sleep(Duration::from_millis(5));
        }
        let (status, answer) = match fault {
            Some(Fault::Cut) => return None,
            Some(Fault::Hold) => {
                while !matches!(stream.peek(&mut [0]), Ok(0)) {}
                return None;
            }
            Some(Fault::Status(status, body)) => (status, body),
            Some(Fault::Late) | None => {
                (200, json!({ "ok": true, "result": self.result(&method, &body, stream)? }))
            }
        };
        let answer = answer.to_string();
        let mut stream = stream;
        write!(
            stream,
            "HTTP/1.1 {status} X\r\nconnection: close\r\ncontent-type: application/json\r\ncontent-length: {}\r\n\r\n{answer}",
            answer.len()
        )
        .ok()
    }

    fn result(&self, method: &str, body: &Value, stream: &TcpStream) -> Option<Value> {
        match method {
            "getMe" => {
                let own = json!({ "id": BOT, "is_bot": true, "first_name": "Contoh", "username": BOT_NAME });
                Some(self.book().account.clone().unwrap_or(own))
            }
            "getUpdates" => {
                self.book().open_polls += 1;
                let updates = self.wait(body, stream);
                self.book().open_polls -= 1;
                updates
            }
            "sendMessage" => {
                let id = 40 + self.book().sent.len();
                let chat = chat(body["chat_id"].as_i64()?);
                Some(json!({ "message_id": id, "date": 0, "chat": chat, "text": body["text"] }))
            }
            "answerCallbackQuery" => Some(json!(true)),
            _ => None,
        }
    }

    /// `None` bila peminta menutup koneksinya selagi menunggu.
    fn wait(&self, body: &Value, stream: &TcpStream) -> Option<Value> {
        stream.set_read_timeout(Some(Duration::from_millis(5))).ok()?;
        let until = Instant::now() + Duration::from_secs(body["timeout"].as_u64()?);
        loop {
            {
                let mut book = self.book();
                if let Some(after) = body["offset"].as_i64() {
                    book.updates.retain(|update| update["update_id"].as_i64().unwrap() >= after);
                }
                if !book.updates.is_empty() || Instant::now() >= until {
                    let limit = usize::try_from(body["limit"].as_u64()?).ok()?;
                    return Some(book.updates.iter().take(limit).cloned().collect());
                }
            }
            if matches!(stream.peek(&mut [0]), Ok(0)) {
                return None;
            }
        }
    }
}

pub fn user(id: i64) -> Value {
    json!({ "id": id, "is_bot": false, "first_name": format!("Orang {id}"), "username": format!("orang{id}") })
}

pub fn chat(id: i64) -> Value {
    json!({ "id": id, "type": "private", "first_name": format!("Orang {id}") })
}

/// Pesan yang diketik sendiri di chat privat.
pub fn typed(from: i64, text: &str, at_ms: i64) -> Value {
    json!({ "message_id": 1, "date": at_ms / 1000, "from": user(from), "chat": chat(from), "text": text })
}
