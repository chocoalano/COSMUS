//! Server connector palsu: MCP, keterangan masuk, pendaftaran, dan penerbit token, semuanya di satu loopback. Nama yang
//! dituju COSMUS datang di header `x-tujuan`.

use std::{
    collections::{HashMap, VecDeque},
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    sync::{Arc, Mutex, MutexGuard},
    thread,
    time::Duration,
};

use serde_json::{Value, json};
use url::{Url, form_urlencoded};

/// Jawaban untuk satu `tools/call`.
pub enum Answer {
    Text(String),
    /// Alatnya melaporkan kegagalan.
    Failed(String),
    Status(u16),
    /// Koneksinya diputus sesudah permintaannya diterima.
    Cut,
    Slow(Duration, String),
}

/// Satu permintaan yang diterima.
#[derive(Debug, Clone)]
pub struct Seen {
    pub to: String,
    pub path: String,
    /// Metode JSON-RPC, atau metode HTTP untuk yang bukan MCP.
    pub method: String,
    pub bearer: Option<String>,
    pub body: String,
}

#[derive(Default)]
pub struct State {
    pub tools: Vec<Value>,
    /// Token yang diterima. Kosong berarti siapa pun boleh memakainya.
    pub token: Option<String>,
    /// Sesi versi lama. Kosong berarti servernya memakai versi baru.
    pub session: Option<String>,
    pub answers: VecDeque<Answer>,
    /// Token yang diterbitkan berikutnya: akses, penyegar, dan umurnya dalam detik.
    pub grants: VecDeque<(&'static str, Option<&'static str>, i64)>,
    pub seen: Vec<Seen>,
    /// Mengganti isi sebuah dokumen keterangan, menurut path-nya.
    pub documents: HashMap<&'static str, Value>,
    pub refuses_registration: bool,
}

#[derive(Clone)]
pub struct Mcp {
    pub base: Url,
    state: Arc<Mutex<State>>,
}

/// Alat dengan satu isian teks `q`.
pub fn tool(name: &str, only_reads: bool) -> Value {
    json!({
        "name": name,
        "description": format!("Alat {name}"),
        "inputSchema": { "type": "object", "properties": { "q": { "type": "string" } }, "required": ["q"] },
        "annotations": { "readOnlyHint": only_reads },
    })
}

impl Mcp {
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = Url::parse(&format!("http://{}", listener.local_addr().unwrap())).unwrap();
        let tools = vec![tool("search_notes", true), tool("send_note", false), tool("delete_note", false)];
        let own = Self { base, state: Arc::new(Mutex::new(State { tools, ..State::default() })) };
        let served = own.clone();
        thread::spawn(move || {
            for stream in listener.incoming() {
                let (own, stream) = (served.clone(), stream.unwrap());
                thread::spawn(move || own.serve(stream));
            }
        });
        own
    }

    pub fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    pub fn says(&self, answers: impl IntoIterator<Item = Answer>) {
        self.state().answers = answers.into_iter().collect();
    }

    /// Permintaan dengan metode ini, menurut urutan datangnya.
    pub fn asked(&self, method: &str) -> Vec<Seen> {
        self.state().seen.iter().filter(|seen| seen.method == method).cloned().collect()
    }

    /// Alat dan isian yang dipanggil.
    pub fn calls(&self) -> Vec<(String, Value)> {
        let params = |seen: Seen| serde_json::from_str::<Value>(&seen.body).unwrap()["params"].clone();
        let calls = self.asked("tools/call").into_iter().map(params);
        calls.map(|call| (call["name"].as_str().unwrap().to_owned(), call["arguments"].clone())).collect()
    }

    /// Formulir yang dikirim ke penerbit tokennya.
    pub fn forms(&self) -> Vec<HashMap<String, String>> {
        let state = self.state();
        let sent = state.seen.iter().filter(|seen| seen.path == "/token");
        sent.map(|seen| form_urlencoded::parse(seen.body.as_bytes()).into_owned().collect()).collect()
    }

    fn serve(&self, mut stream: TcpStream) -> Option<()> {
        let mut reader = BufReader::new(stream.try_clone().ok()?);
        let mut line = String::new();
        reader.read_line(&mut line).ok()?;
        let mut words = line.split_whitespace();
        let (verb, path) = (words.next()?.to_owned(), words.next()?.to_owned());
        let mut headers = HashMap::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).ok()?;
            let Some((name, value)) = line.trim_end().split_once(':') else { break };
            headers.insert(name.to_ascii_lowercase(), value.trim().to_owned());
        }
        let length = headers.get("content-length").and_then(|length| length.parse().ok()).unwrap_or(0);
        let mut body = vec![0; length];
        reader.read_exact(&mut body).ok()?;
        let body = String::from_utf8(body).ok()?;
        let message: Value = serde_json::from_str(&body).unwrap_or_default();
        let method = message["method"].as_str().map_or_else(|| verb.clone(), str::to_owned);
        let bearer = headers.get("authorization").and_then(|text| text.strip_prefix("Bearer "));
        let seen = Seen {
            to: headers.get("x-tujuan").cloned().unwrap_or_default(),
            path: path.clone(),
            method: method.clone(),
            bearer: bearer.map(str::to_owned),
            body,
        };
        self.state().seen.push(seen.clone());
        let (status, extra, body) = if path.starts_with("/mcp") {
            self.speak(&seen, &message, headers.get("mcp-session-id"))?
        } else {
            let (status, body) = self.sign_in(&seen, &path);
            (status, String::new(), body)
        };
        let body = if body.is_null() { String::new() } else { body.to_string() };
        write!(
            stream,
            "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\n{extra}\
             connection: close\r\n\r\n{body}",
            body.len()
        )
        .ok()
    }

    /// `None` berarti koneksinya diputus tanpa jawaban.
    fn speak(&self, seen: &Seen, message: &Value, session: Option<&String>) -> Option<(u16, String, Value)> {
        let id = &message["id"];
        let ok = |result: Value| {
            Some((200, String::new(), json!({ "jsonrpc": "2.0", "id": id, "result": result })))
        };
        let bare = |status: u16| Some((status, String::new(), Value::Null));
        let mut state = self.state();
        if state.token.is_some() && state.token != seen.bearer {
            let to = &seen.to;
            let challenge = format!(
                "www-authenticate: Bearer resource_metadata=\"https://{to}/.well-known/oauth-protected-resource/mcp\", \
                 scope=\"notes\"\r\n"
            );
            return Some((401, challenge, Value::Null));
        }
        let own_session = state.session.clone();
        match (seen.method.as_str(), &own_session) {
            ("server/discover", None) => ok(json!({ "supportedVersions": ["2026-07-28"] })),
            ("server/discover", Some(_)) => bare(400),
            ("initialize", Some(own)) => {
                let result = json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "serverInfo": {} });
                let body = json!({ "jsonrpc": "2.0", "id": id, "result": result });
                Some((200, format!("mcp-session-id: {own}\r\n"), body))
            }
            (_, Some(own)) if session != Some(own) => bare(404),
            ("notifications/initialized", Some(_)) => bare(202),
            ("tools/list", _) => ok(json!({ "tools": state.tools })),
            ("tools/call", _) => {
                let answer = state.answers.pop_front().unwrap_or_else(|| Answer::Text("Selesai".into()));
                drop(state);
                let text = |text: String, is_error: bool| {
                    ok(json!({ "content": [{ "type": "text", "text": text }], "isError": is_error }))
                };
                match answer {
                    Answer::Text(said) => text(said, false),
                    Answer::Failed(said) => text(said, true),
                    Answer::Status(status) => bare(status),
                    Answer::Cut => None,
                    Answer::Slow(time, said) => {
                        thread::sleep(time);
                        text(said, false)
                    }
                }
            }
            _ => bare(400),
        }
    }

    fn sign_in(&self, seen: &Seen, path: &str) -> (u16, Value) {
        let mut state = self.state();
        if let Some(document) = state.documents.get(path) {
            return (200, document.clone());
        }
        match path {
            "/.well-known/oauth-protected-resource/mcp" => {
                let to = &seen.to;
                let document = json!({
                    "resource": format!("https://{to}/mcp"),
                    "authorization_servers": ["https://login.contoh.example"],
                });
                (200, document)
            }
            "/.well-known/oauth-authorization-server" => {
                let document = json!({
                    "issuer": "https://login.contoh.example",
                    "authorization_endpoint": "https://login.contoh.example/masuk",
                    "token_endpoint": "https://login.contoh.example/token",
                    "registration_endpoint": "https://login.contoh.example/daftar",
                    "code_challenge_methods_supported": ["S256"],
                    "authorization_response_iss_parameter_supported": true,
                });
                (200, document)
            }
            "/daftar" if state.refuses_registration => (403, Value::Null),
            "/daftar" => (201, json!({ "client_id": "klien-1" })),
            "/token" => match state.grants.pop_front() {
                Some((access, refresh, lasts)) => {
                    state.token = Some(access.into());
                    let mut grant =
                        json!({ "access_token": access, "token_type": "Bearer", "expires_in": lasts });
                    if let Some(refresh) = refresh {
                        grant["refresh_token"] = refresh.into();
                    }
                    (200, grant)
                }
                None => (400, json!({ "error": "invalid_grant" })),
            },
            _ => (404, Value::Null),
        }
    }
}
