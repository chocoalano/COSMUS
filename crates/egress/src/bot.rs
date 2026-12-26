//! Jalur ke Telegram. Hanya empat metode Bot API yang ada, dan pesan hanya keluar bersama [`RelayPermit`] yang
//! digest-nya cocok.

use std::{fmt, time::Duration};

use cosmus_approval::RelayPermit;
use http::{HeaderValue, header::CONTENT_TYPE};
use secrecy::{ExposeSecret, SecretString};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use url::Url;

use crate::{
    Answer, EgressError, Limits,
    provider::{Lookup, client, refused},
};

pub const BOT_HOST: &str = "https://api.telegram.org";
const LIMITS: Limits =
    Limits { connect: Duration::from_secs(10), total: Duration::from_secs(15), body: 4 * 1024 * 1024 };
/// Telegram tidak mengumumkan panjangnya, jadi diberi ruang di sekitar 35 karakter yang umum.
const SECRET_BYTES: std::ops::RangeInclusive<usize> = 30..=64;

/// Token dari BotFather yang bentuknya sudah diperiksa, karena menjadi bagian dari alamat permintaan.
pub struct BotToken {
    id: i64,
    text: SecretString,
}

impl BotToken {
    pub fn parse(text: &str) -> Option<Self> {
        let (id, secret) = text.split_once(':')?;
        let is_id = !id.is_empty() && !id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit());
        let is_secret = SECRET_BYTES.contains(&secret.len())
            && secret.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'));
        let id = id.parse().ok().filter(|_| is_id && is_secret)?;
        Some(Self { id, text: SecretString::from(text) })
    }

    /// ID akun botnya.
    pub fn id(&self) -> i64 {
        self.id
    }
}

impl fmt::Debug for BotToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BotToken({})", self.id)
    }
}

/// Permintaan yang tidak membawa isi pekerjaan, jadi tidak memerlukan izin per pesan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask<'a> {
    Me,
    /// Menunggu update paling lama `wait`. `after` adalah nomor pertama yang diminta.
    Updates {
        after: Option<i64>,
        count: u8,
        wait: Duration,
    },
    /// Menghentikan tanda tunggu di tombol yang ditekan, tanpa teks.
    Acknowledge {
        press_id: &'a str,
    },
}

impl Ask<'_> {
    fn method(&self) -> &'static str {
        match self {
            Self::Me => "getMe",
            Self::Updates { .. } => "getUpdates",
            Self::Acknowledge { .. } => "answerCallbackQuery",
        }
    }

    fn body(&self) -> Value {
        match self {
            Self::Me => json!({}),
            Self::Updates { after, count, wait } => {
                let mut body = json!({
                    "limit": count, "timeout": wait.as_secs(), "allowed_updates": ["message", "callback_query"],
                });
                if let Some(after) = after {
                    body["offset"] = json!(after);
                }
                body
            }
            Self::Acknowledge { press_id } => json!({ "callback_query_id": press_id }),
        }
    }

    fn wait(&self) -> Duration {
        if let Self::Updates { wait, .. } = self { *wait } else { Duration::ZERO }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct Button {
    pub label: &'static str,
    /// ID acak yang dikembalikan Telegram saat tombolnya ditekan.
    pub data: String,
}

/// Satu pesan, persis seperti yang akan dikirim.
#[derive(Clone, PartialEq, Eq)]
pub struct Letter {
    pub chat_id: i64,
    pub text: String,
    pub buttons: Vec<Button>,
}

impl Letter {
    /// Panjang tiap bagian ikut dihitung, sehingga batasnya tidak bisa digeser.
    pub fn digest(&self) -> [u8; 32] {
        let mut digest = Sha256::new_with_prefix(b"cosmus-relay/1");
        let mut add = |part: &str| {
            digest.update((part.len() as u64).to_be_bytes());
            digest.update(part.as_bytes());
        };
        add(&self.chat_id.to_string());
        add(&self.text);
        for Button { label, data } in &self.buttons {
            add(label);
            add(data);
        }
        digest.finalize().into()
    }

    fn body(&self) -> Value {
        // Tanpa `parse_mode`, supaya isi pesan tidak pernah dibaca sebagai format.
        let mut body = json!({
            "chat_id": self.chat_id, "text": self.text, "link_preview_options": { "is_disabled": true },
        });
        if !self.buttons.is_empty() {
            let button = |Button { label, data }: &Button| json!({ "text": label, "callback_data": data });
            let row: Vec<_> = self.buttons.iter().map(button).collect();
            body["reply_markup"] = json!({ "inline_keyboard": [row] });
        }
        body
    }
}

/// Isinya bisa memuat judul pekerjaan, jadi tidak pernah ditulis ke log.
impl fmt::Debug for Letter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Letter({} byte, {} tombol)", self.text.len(), self.buttons.len())
    }
}

/// Jawaban lengkap yang belum dipercaya.
pub struct BotAnswer {
    pub status: u16,
    pub body: Vec<u8>,
}

impl fmt::Debug for BotAnswer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "BotAnswer({}, {} byte)", self.status, self.body.len())
    }
}

pub struct BotEgress {
    client: reqwest::Client,
    is_offline: bool,
    limits: Limits,
    base: Url,
}

impl BotEgress {
    pub fn new(is_offline: bool) -> Result<Self, EgressError> {
        let base = Url::parse(BOT_HOST).map_err(|_| EgressError::Setup)?;
        Self::with(base, is_offline, LIMITS, Lookup::System)
    }

    /// Server palsu menggantikan `api.telegram.org`.
    #[cfg(feature = "test-support")]
    pub fn reaching(base: Url, is_offline: bool, limits: Limits) -> Result<Self, EgressError> {
        Self::with(base, is_offline, limits, Lookup::System)
    }

    /// DNS selalu menjawab `addresses`. Pemeriksaan alamatnya tetap berjalan.
    #[cfg(feature = "test-support")]
    pub fn resolving(addresses: Vec<std::net::SocketAddr>, limits: Limits) -> Result<Self, EgressError> {
        let base = Url::parse(BOT_HOST).map_err(|_| EgressError::Setup)?;
        Self::with(base, false, limits, Lookup::Fixed(addresses))
    }

    fn with(base: Url, is_offline: bool, limits: Limits, lookup: Lookup) -> Result<Self, EgressError> {
        let client = client(limits.connect, lookup).build().map_err(|_| EgressError::Setup)?;
        Ok(Self { client, is_offline, limits, base })
    }

    pub async fn ask(&self, token: &BotToken, ask: &Ask<'_>) -> Result<BotAnswer, EgressError> {
        self.call(token, ask.method(), ask.body(), ask.wait()).await
    }

    /// Mengirim pesan yang diizinkan, satu kali. Izinnya habis di sini.
    pub async fn send(
        &self,
        permit: RelayPermit,
        token: &BotToken,
        letter: &Letter,
    ) -> Result<BotAnswer, EgressError> {
        if *permit.digest() != letter.digest() {
            return Err(EgressError::NotApproved);
        }
        self.call(token, "sendMessage", letter.body(), Duration::ZERO).await
    }

    async fn call(
        &self,
        token: &BotToken,
        method: &'static str,
        body: Value,
        wait: Duration,
    ) -> Result<BotAnswer, EgressError> {
        if self.is_offline {
            return Err(EgressError::Offline);
        }
        // Telegram hanya menerima token di path. Alamat ini tidak pernah ikut ke error atau log.
        let mut url = self.base.clone();
        url.set_path(&format!("/bot{}/{method}", token.text.expose_secret()));
        let request = self
            .client
            .post(url)
            .header(CONTENT_TYPE, HeaderValue::from_static("application/json"))
            .timeout(self.limits.total + wait)
            .body(body.to_string());
        let answer = request.send().await.map_err(|error| refused(&error))?;
        let mut answer = Answer::limited(answer, self.limits.body);
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await? {
            body.extend(chunk);
        }
        Ok(BotAnswer { status: answer.status(), body })
    }
}
