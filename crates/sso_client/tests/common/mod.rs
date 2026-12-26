//! ESAS palsu di dalam proses tes, dan pemeran browser. Bentuk jawabannya mengikuti SSO-AUTH.
#![allow(dead_code, reason = "tiap berkas tes memakai sebagian")]

pub mod perangkat;

use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as B64};
use cosmus_egress::{Build, Egress, Issuer, Limits};
use cosmus_sso_client::{Options, SsoClient};
use openidconnect::{
    JsonWebKeyId, PrivateSigningKey,
    core::{CoreJwsSigningAlgorithm, CoreRsaPrivateSigningKey},
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use url::Url;

pub const CLIENT: &str = "client-cosmus";

pub fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs().try_into().unwrap()
}

/// Jawaban yang bisa diubah tiap tes sebelum login diselesaikan.
pub struct Answers {
    pub header: Value,
    pub claims: Value,
    pub userinfo: Value,
    pub userinfo_status: u16,
    pub token_error: Option<(u16, &'static str)>,
    /// Token diproses seperti biasa, lalu koneksi ditutup tanpa jawaban.
    pub hang_up_on_token: bool,
    pub garbled_token_answer: bool,
    pub token_delay: Duration,
    pub userinfo_delay: Duration,
    pub retry_after: Option<u32>,
    pub issued: u32,
    /// Refresh token yang masih berlaku, dan yang sudah terpakai.
    pub refresh: Option<String>,
    pub used: HashSet<String>,
    pub access: HashSet<String>,
    /// ESAS melihat token yang sama dua kali dan mencabut semua perangkat akun itu.
    pub reuse_seen: bool,
    pub userinfo_requests: u32,
    pub published_kid: &'static str,
    pub break_signature: bool,
    pub token_requests: Vec<HashMap<String, String>>,
    pub revoked: Vec<HashMap<String, String>>,
    pub userinfo_bearer: Option<String>,
}

pub struct Esas {
    pub addr: SocketAddr,
    answers: Arc<Mutex<Answers>>,
}

impl Answers {
    /// Menerbitkan pasangan token seperti ESAS. Yang pertama memakai nama tetap agar mudah dicari di tes.
    pub fn issue(&mut self) -> (String, String) {
        self.issued += 1;
        let suffix = if self.issued == 1 { String::new() } else { format!("-{}", self.issued) };
        let (access, refresh) = (format!("akses-rahasia{suffix}"), format!("segar-rahasia{suffix}"));
        self.access.insert(access.clone());
        self.refresh = Some(refresh.clone());
        (access, refresh)
    }

    /// Logout di aplikasi lain, ganti password, atau akun ditangguhkan.
    pub fn log_out(&mut self) {
        self.access.clear();
        self.refresh = None;
    }

    fn token(&mut self, form: &HashMap<String, String>) -> (u16, Value) {
        if let Some((status, code)) = self.token_error {
            return (status, json!({ "error": code }));
        }
        if form["grant_type"] == "refresh_token" {
            let token = &form["refresh_token"];
            if self.used.contains(token) {
                self.reuse_seen = true;
                self.log_out();
            }
            if self.refresh.as_ref() != Some(token) {
                return (400, json!({ "error": "invalid_grant" }));
            }
            self.used.insert(token.clone());
        }
        let (access, refresh) = self.issue();
        let answer = json!({
            "access_token": access, "refresh_token": refresh, "token_type": "Bearer",
            "expires_in": 900, "scope": "openid profile email", "id_token": id_token(self),
        });
        (200, answer)
    }
}

impl Esas {
    pub async fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let issuer = format!("http://{addr}");
        let answers = Arc::new(Mutex::new(Answers {
            header: json!({ "alg": "RS256", "typ": "JWT", "kid": "k1" }),
            claims: json!({
                "iss": issuer, "aud": CLIENT, "sub": "akun-1",
                "iat": now(), "exp": now() + 900, "auth_time": now(),
            }),
            userinfo: json!({
                "sub": "akun-1", "aud": CLIENT, "name": "Ani", "email": "ani@contoh.id", "email_verified": true,
                "tenants": [{
                    "id": "t-1", "slug": "satu", "name": "Satu", "role": "owner",
                    "app_role": "user", "permissions": ["cosmus.access"],
                }],
            }),
            userinfo_status: 200,
            token_error: None,
            hang_up_on_token: false,
            garbled_token_answer: false,
            token_delay: Duration::ZERO,
            userinfo_delay: Duration::ZERO,
            retry_after: None,
            issued: 0,
            refresh: None,
            used: HashSet::new(),
            access: HashSet::new(),
            reuse_seen: false,
            userinfo_requests: 0,
            published_kid: "k1",
            break_signature: false,
            token_requests: Vec::new(),
            revoked: Vec::new(),
            userinfo_bearer: None,
        }));
        let shared = answers.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(answer(stream, shared.clone()));
            }
        });
        Self { addr, answers }
    }

    /// Alamat yang tidak dijawab siapa pun.
    pub async fn start_closed() -> Self {
        let mut esas = Self::start().await;
        esas.addr.set_port(1);
        esas
    }

    pub fn issuer(&self) -> String {
        format!("http://{}", self.addr)
    }

    pub fn answers(&self) -> MutexGuard<'_, Answers> {
        self.answers.lock().unwrap()
    }

    /// Klien dengan port callback bebas, sehingga tes bisa berjalan bersamaan.
    pub fn client(&self) -> SsoClient {
        self.client_with(Options { ports: vec![0], wait: Duration::from_secs(5) })
    }

    pub fn client_with(&self, options: Options) -> SsoClient {
        let issuer = Issuer::parse(&self.issuer(), Build::Development).unwrap();
        let limits =
            Limits { connect: Duration::from_secs(2), total: Duration::from_secs(2), body: 64 * 1024 };
        SsoClient::new(Egress::new(issuer, false, limits).unwrap(), CLIENT.into(), options)
    }
}

fn signing_key() -> CoreRsaPrivateSigningKey {
    CoreRsaPrivateSigningKey::from_pem(include_str!("../kunci_uji.pem"), Some(JsonWebKeyId::new("k1".into())))
        .unwrap()
}

fn id_token(answers: &Answers) -> String {
    let encode = |value: &Value| B64.encode(value.to_string());
    let message = format!("{}.{}", encode(&answers.header), encode(&answers.claims));
    // Tanda tangan RS512 dibuat sah, sehingga yang diuji adalah daftar algoritma, bukan tanda tangan yang salah.
    let alg = match answers.header["alg"].as_str() {
        Some("RS512") => CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha512,
        _ => CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256,
    };
    let mut signature = signing_key().sign(&alg, message.as_bytes()).unwrap();
    if answers.break_signature {
        signature[0] ^= 1;
    }
    if answers.header["alg"] == "none" {
        signature.clear();
    }
    format!("{message}.{}", B64.encode(signature))
}

async fn answer(mut stream: TcpStream, answers: Arc<Mutex<Answers>>) {
    let (head, body) = read_request(&mut stream).await;
    let path = head.split(' ').nth(1).unwrap_or_default().to_owned();
    let form: HashMap<String, String> = url::form_urlencoded::parse(body.as_bytes()).into_owned().collect();
    let delay = match path.as_str() {
        "/api/oauth/token" => answers.lock().unwrap().token_delay,
        "/api/oauth/userinfo" => answers.lock().unwrap().userinfo_delay,
        _ => Duration::ZERO,
    };
    tokio::time::sleep(delay).await;
    let (status, value) = {
        let mut a = answers.lock().unwrap();
        match path.as_str() {
            "/.well-known/jwks.json" => {
                let mut key = serde_json::to_value(signing_key().as_verification_key()).unwrap();
                key["kid"] = json!(a.published_kid);
                (200, json!({ "keys": [key] }))
            }
            "/api/oauth/token" => {
                let answer = a.token(&form);
                a.token_requests.push(form);
                if a.hang_up_on_token {
                    return;
                }
                if a.garbled_token_answer { (200, json!("bukan token")) } else { answer }
            }
            "/api/oauth/userinfo" => {
                let bearer = head.lines().find_map(|line| {
                    let (name, value) = line.split_once(": ")?;
                    name.eq_ignore_ascii_case("authorization").then(|| value.to_owned())
                });
                a.userinfo_requests += 1;
                let token = bearer.as_deref().and_then(|value| value.strip_prefix("Bearer "));
                let known = token.is_some_and(|token| a.access.contains(token));
                a.userinfo_bearer = bearer;
                match a.userinfo_status {
                    200 if !known => (401, json!({ "error": "invalid_token" })),
                    status => (status, a.userinfo.clone()),
                }
            }
            "/api/oauth/revoke" => {
                if a.refresh.as_ref() == form.get("token") {
                    a.log_out();
                }
                a.revoked.push(form);
                (200, json!({}))
            }
            _ => (404, json!({})),
        }
    };
    let body = value.to_string();
    let retry_after = answers.lock().unwrap().retry_after.map(|s| format!("Retry-After: {s}\r\n"));
    let head = format!(
        "HTTP/1.1 {status} X\r\n{}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        retry_after.unwrap_or_default(),
        body.len()
    );
    let _ = stream.write_all((head + &body).as_bytes()).await;
}

async fn read_request(stream: &mut TcpStream) -> (String, String) {
    let mut bytes = Vec::new();
    loop {
        let mut chunk = [0; 4096];
        let n = stream.read(&mut chunk).await.unwrap_or(0);
        bytes.extend_from_slice(&chunk[..n]);
        let text = String::from_utf8_lossy(&bytes);
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head.lines().find_map(|line| {
                let (name, value) = line.split_once(": ")?;
                name.eq_ignore_ascii_case("content-length").then(|| value.parse::<usize>().ok())?
            });
            if body.len() >= length.unwrap_or(0) || n == 0 {
                return (head.to_owned(), body.to_owned());
            }
        } else if n == 0 {
            return (text.into_owned(), String::new());
        }
    }
}

/// Parameter yang dikirim COSMUS ke `/oauth/authorize`.
pub fn sent(url: &Url) -> HashMap<String, String> {
    url.query_pairs().into_owned().collect()
}

pub fn s256(verifier: &str) -> String {
    B64.encode(Sha256::digest(verifier))
}

/// Mengirim byte mentah ke listener callback dan mengembalikan jawabannya.
#[expect(clippy::disallowed_methods, reason = "tes berperan sebagai browser")]
pub async fn raw(redirect_uri: &str, request: &[u8]) -> String {
    let address = Url::parse(redirect_uri).unwrap();
    let address = (address.host_str().unwrap(), address.port().unwrap());
    // Listener bisa sudah tertutup, misalnya karena percobaannya ditolak sebelum menunggu browser.
    let Ok(mut stream) = TcpStream::connect(address).await else { return String::new() };
    let _ = stream.write_all(request).await;
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer).await;
    String::from_utf8(answer).unwrap()
}

pub fn callback_request(redirect_uri: &str, query: &[(&str, &str)]) -> String {
    let address = Url::parse(redirect_uri).unwrap();
    let query = url::form_urlencoded::Serializer::new(String::new()).extend_pairs(query).finish();
    format!("GET /callback?{query} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n\r\n", address.port().unwrap())
}

pub async fn browse(redirect_uri: &str, query: &[(&str, &str)]) -> String {
    raw(redirect_uri, callback_request(redirect_uri, query).as_bytes()).await
}
