//! Jalur ke server connector lewat Model Context Protocol. Alat hanya dipanggil bersama [`CallPermit`], dan isinya
//! disusun dari izin itu. Permintaan lain tidak membawa isi pekerjaan.

use std::{
    fmt,
    sync::atomic::{AtomicI64, Ordering},
    time::Duration,
};

use cosmus_approval::CallPermit;
use cosmus_domain::address::BaseUrl;
use http::{
    HeaderMap, HeaderName, HeaderValue, Method,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, WWW_AUTHENTICATE},
};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use url::{Host, Url, form_urlencoded};

use crate::{
    Answer, EgressError, Limits,
    provider::{Lookup, client, refused},
};

const LIMITS: Limits =
    Limits { connect: Duration::from_secs(10), total: Duration::from_secs(30), body: 4 * 1024 * 1024 };
/// Beberapa alat bekerja lama sebelum menjawab.
const CALL: Duration = Duration::from_mins(2);
const MODERN: &str = "2026-07-28";
/// Versi terbaru yang masih memakai `initialize`.
const NEWEST_LEGACY: &str = "2025-11-25";
const SESSION: HeaderName = HeaderName::from_static("mcp-session-id");
const VERSION: HeaderName = HeaderName::from_static("mcp-protocol-version");
const URL_BYTES: usize = 2_000;

/// Alamat `https` di internet publik yang ditunjuk sebuah server, misalnya halaman masuknya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PublicUrl(Url);

impl PublicUrl {
    pub fn parse(text: &str) -> Result<Self, EgressError> {
        let url = Url::parse(text).map_err(|_| EgressError::NotAllowed)?;
        let has_credentials = !url.username().is_empty() || url.password().is_some();
        let Some(Host::Domain(name)) = url.host() else { return Err(EgressError::NotAllowed) };
        let port = url.port().map(|port| format!(":{port}")).unwrap_or_default();
        let is_public = BaseUrl::parse(&format!("https://{name}{port}")).is_ok();
        if url.scheme() != "https" || has_credentials || url.fragment().is_some() || !is_public {
            return Err(EgressError::NotAllowed);
        }
        if text.len() > URL_BYTES { Err(EgressError::NotAllowed) } else { Ok(Self(url)) }
    }

    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }

    pub fn host(&self) -> &str {
        self.0.host_str().unwrap_or_default()
    }
}

/// Cara servernya diajak bicara, sesudah diketahui versinya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Era {
    /// Tiap permintaan berdiri sendiri.
    Modern,
    /// Versi yang dipilih servernya di `initialize`, dan sesinya bila ada.
    Legacy { version: &'static str, session: Option<String> },
}

/// Permintaan yang tidak menjalankan alat, jadi tidak memerlukan izin per panggilan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hail<'a> {
    Discover,
    /// Hanya untuk server yang belum mengenal [`Hail::Discover`].
    Initialize,
    Initialized,
    Tools {
        cursor: Option<&'a str>,
    },
}

/// Jawaban yang belum dipercaya. Untuk aliran kejadian, `body` hanya pesan yang menjawab permintaannya.
#[derive(Clone, PartialEq, Eq)]
pub struct Reply {
    pub status: u16,
    pub session: Option<String>,
    /// `WWW-Authenticate`, bila servernya meminta orangnya masuk.
    pub challenge: Option<String>,
    pub body: Vec<u8>,
}

/// Isinya bisa memuat token atau pekerjaan orangnya, jadi tidak pernah ditulis ke log.
impl fmt::Debug for Reply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Reply({}, {} byte)", self.status, self.body.len())
    }
}

pub struct ConnectorEgress {
    client: reqwest::Client,
    is_offline: bool,
    limits: Limits,
    last_id: AtomicI64,
    #[cfg(feature = "test-support")]
    base: Option<Url>,
}

impl ConnectorEgress {
    pub fn new(is_offline: bool) -> Result<Self, EgressError> {
        Self::with(is_offline, LIMITS, Lookup::System)
    }

    /// Semua server diarahkan ke satu server palsu, yang menerima nama tujuan aslinya di header `x-tujuan`.
    #[cfg(feature = "test-support")]
    pub fn reaching(base: Url, is_offline: bool, limits: Limits) -> Result<Self, EgressError> {
        Ok(Self { base: Some(base), ..Self::with(is_offline, limits, Lookup::System)? })
    }

    /// DNS selalu menjawab `addresses`. Pemeriksaan alamatnya tetap berjalan.
    #[cfg(feature = "test-support")]
    pub fn resolving(addresses: Vec<std::net::SocketAddr>, limits: Limits) -> Result<Self, EgressError> {
        Self::with(false, limits, Lookup::Fixed(addresses))
    }

    fn with(is_offline: bool, limits: Limits, lookup: Lookup) -> Result<Self, EgressError> {
        let client = client(limits.connect, lookup).build().map_err(|_| EgressError::Setup)?;
        Ok(Self {
            client,
            is_offline,
            limits,
            last_id: AtomicI64::new(0),
            #[cfg(feature = "test-support")]
            base: None,
        })
    }

    /// Menanyakan versi atau daftar alatnya. `token` hanya dikirim ke `address`.
    pub async fn hail(
        &self,
        address: &BaseUrl,
        era: &Era,
        token: Option<&SecretString>,
        hail: Hail<'_>,
    ) -> Result<Reply, EgressError> {
        let (method, params) = match hail {
            Hail::Discover => ("server/discover", json!({})),
            Hail::Initialize => {
                let about = json!({
                    "protocolVersion": NEWEST_LEGACY, "capabilities": {}, "clientInfo": who(),
                });
                ("initialize", about)
            }
            Hail::Initialized => ("notifications/initialized", json!({})),
            Hail::Tools { cursor: None } => ("tools/list", json!({})),
            Hail::Tools { cursor: Some(cursor) } => ("tools/list", json!({ "cursor": cursor })),
        };
        let era = if hail == Hail::Discover { &Era::Modern } else { era };
        let is_answered = hail != Hail::Initialized;
        self.post(address, era, token, Message { method, params, name: None, is_answered }, self.limits.total)
            .await
    }

    /// Memanggil alat yang diizinkan, satu kali. Izinnya habis di sini.
    pub async fn call(
        &self,
        permit: CallPermit,
        era: &Era,
        token: Option<&SecretString>,
    ) -> Result<Reply, EgressError> {
        let scope = permit.scope();
        let address = BaseUrl::parse(&format!("https://{}{}", scope.door.host, scope.door.path));
        let address = address.map_err(|_| EgressError::NotAllowed)?;
        let params = json!({ "name": scope.tool, "arguments": scope.arguments });
        let message =
            Message { method: "tools/call", params, name: Some(scope.tool.as_str()), is_answered: true };
        self.post(&address, era, token, message, self.limits.total.max(CALL)).await
    }

    /// Membaca satu dokumen keterangan masuk. Tanpa token.
    pub async fn document(&self, url: &PublicUrl) -> Result<Reply, EgressError> {
        self.fetch(Method::GET, url, None).await
    }

    /// Mendaftarkan COSMUS di penerbit token.
    pub async fn register(&self, url: &PublicUrl, body: &Value) -> Result<Reply, EgressError> {
        self.fetch(Method::POST, url, Some(("application/json", body.to_string()))).await
    }

    /// Menukar kode atau refresh token. Tidak pernah diulang di sini.
    pub async fn exchange(&self, url: &PublicUrl, form: &[(&str, String)]) -> Result<Reply, EgressError> {
        let body = form_urlencoded::Serializer::new(String::new()).extend_pairs(form).finish();
        self.fetch(Method::POST, url, Some(("application/x-www-form-urlencoded", body))).await
    }

    async fn fetch(
        &self,
        method: Method,
        url: &PublicUrl,
        body: Option<(&'static str, String)>,
    ) -> Result<Reply, EgressError> {
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("application/json"));
        let mut text = String::new();
        if let Some((kind, body)) = body {
            headers.insert(CONTENT_TYPE, HeaderValue::from_static(kind));
            text = body;
        }
        self.send(method, url.0.clone(), headers, text, None, self.limits.total).await
    }

    async fn post(
        &self,
        address: &BaseUrl,
        era: &Era,
        token: Option<&SecretString>,
        message: Message<'_>,
        patience: Duration,
    ) -> Result<Reply, EgressError> {
        let Message { method, mut params, name, is_answered } = message;
        let mut headers = HeaderMap::new();
        headers.insert(ACCEPT, HeaderValue::from_static("application/json, text/event-stream"));
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        match era {
            Era::Modern => {
                headers.insert(VERSION, HeaderValue::from_static(MODERN));
                headers.insert("mcp-method", HeaderValue::from_static(method));
                if let Some(name) = name {
                    headers.insert("mcp-name", value(name)?);
                }
                params["_meta"] = json!({
                    "io.modelcontextprotocol/protocolVersion": MODERN,
                    "io.modelcontextprotocol/clientCapabilities": {},
                    "io.modelcontextprotocol/clientInfo": who(),
                });
            }
            Era::Legacy { version, session } => {
                if method != "initialize" {
                    headers.insert(VERSION, HeaderValue::from_static(version));
                }
                if let Some(session) = session {
                    headers.insert(SESSION, value(session)?);
                }
            }
        }
        if let Some(token) = token {
            headers.insert(AUTHORIZATION, bearer(token)?);
        }
        let mut body = json!({ "jsonrpc": "2.0", "method": method, "params": params });
        let id = is_answered.then(|| self.last_id.fetch_add(1, Ordering::Relaxed) + 1);
        if let Some(id) = id {
            body["id"] = id.into();
        }
        let url = Url::parse(&address.to_string()).map_err(|_| EgressError::NotAllowed)?;
        self.send(Method::POST, url, headers, body.to_string(), id, patience).await
    }

    async fn send(
        &self,
        method: Method,
        url: Url,
        #[allow(unused_mut, reason = "hanya diubah di tes")] mut headers: HeaderMap,
        body: String,
        id: Option<i64>,
        patience: Duration,
    ) -> Result<Reply, EgressError> {
        if self.is_offline {
            return Err(EgressError::Offline);
        }
        #[cfg(feature = "test-support")]
        let url = if let Some(base) = &self.base {
            headers.insert("x-tujuan", value(url.host_str().unwrap_or_default())?);
            let mut own = base.clone();
            own.set_path(url.path());
            own.set_query(url.query());
            own
        } else {
            url
        };
        let request = self.client.request(method, url).headers(headers).timeout(patience).body(body);
        let answer = request.send().await.map_err(|error| refused(&error))?;
        let mut answer = Answer::limited(answer, self.limits.body);
        let kept = |name: &HeaderName| answer.header(name.as_str()).map(str::to_owned);
        let (session, challenge) = (kept(&SESSION), kept(&WWW_AUTHENTICATE));
        let is_stream =
            kept(&CONTENT_TYPE).is_some_and(|kind| kind.trim_start().starts_with("text/event-stream"));
        let status = answer.status();
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await? {
            let Some(id) = id.filter(|_| is_stream) else {
                body.extend(chunk);
                continue;
            };
            body.extend(chunk.into_iter().filter(|byte| *byte != b'\r'));
            while let Some(end) = body.windows(2).position(|pair| pair == b"\n\n") {
                let event: Vec<_> = body.drain(..end + 2).collect();
                // Alirannya boleh tetap terbuka sesudah jawabannya, jadi tidak ditunggu sampai tutup.
                if let Some(message) = answer_in(&event, id) {
                    return Ok(Reply { status, session, challenge, body: message });
                }
            }
        }
        // Aliran yang tertutup tanpa jawaban: permintaannya sudah diterima, dan akhirnya tidak diketahui.
        if is_stream && id.is_some() {
            Err(EgressError::Uncertain)
        } else {
            Ok(Reply { status, session, challenge, body })
        }
    }
}

struct Message<'a> {
    method: &'static str,
    params: Value,
    name: Option<&'a str>,
    is_answered: bool,
}

fn who() -> Value {
    json!({ "name": "COSMUS", "version": env!("CARGO_PKG_VERSION") })
}

/// Ditandai rahasia, sehingga tidak pernah ikut tertulis bersama header lainnya.
fn bearer(token: &SecretString) -> Result<HeaderValue, EgressError> {
    let mut bearer = value(&format!("Bearer {}", token.expose_secret()))?;
    bearer.set_sensitive(true);
    Ok(bearer)
}

fn value(text: &str) -> Result<HeaderValue, EgressError> {
    HeaderValue::from_str(text).map_err(|_| EgressError::NotAllowed)
}

/// Pesan di sebuah kejadian, bila menjawab permintaan bernomor `id`.
fn answer_in(event: &[u8], id: i64) -> Option<Vec<u8>> {
    let event = String::from_utf8_lossy(event);
    let lines = event.lines().filter_map(|line| line.strip_prefix("data:"));
    let data = lines.map(|line| line.strip_prefix(' ').unwrap_or(line)).collect::<Vec<_>>().join("\n");
    let message: Value = serde_json::from_str(&data).ok()?;
    let is_answer = message.get("id").and_then(Value::as_i64) == Some(id)
        && (message.get("result").is_some() || message.get("error").is_some());
    is_answer.then(|| data.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::{SecretString, bearer};

    /// T149
    #[test]
    fn a_token_is_never_written_with_its_header() {
        let header = bearer(&SecretString::from("token-rahasia")).unwrap();
        assert_eq!(header.to_str().unwrap(), "Bearer token-rahasia");
        assert!(!format!("{header:?}").contains("rahasia"));
    }
}
