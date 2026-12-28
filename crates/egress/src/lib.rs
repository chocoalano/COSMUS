//! Satu-satunya klien jaringan COSMUS dan daftar tujuannya.
//!
//! Tiap tujuan punya klien sendiri dengan syaratnya: [`Egress`] untuk issuer ESAS, [`ProviderEgress`] untuk provider
//! cloud, [`HubEgress`] untuk unduhan model, [`BotEgress`] untuk Telegram, [`ConnectorEgress`] untuk server connector,
//! dan [`RuntimeEgress`] untuk runtime GGUF di perangkat ini. Aturannya ada di `docs/06-security.md`.

mod bot;
mod connector;
mod hub;
mod provider;
mod runtime;

use std::time::Duration;

use http::{Request, Response};
use url::{Host, Url};

pub use bot::{Ask, BOT_HOST, BotAnswer, BotEgress, BotToken, Button, Letter};
pub use connector::{ConnectorEgress, Era, Hail, PublicUrl, Reply};
pub use hub::{Download, HubEgress, HubError, HubFile, is_hub};
pub use provider::{Answer, Credential, Destination, Parcel, ProviderEgress, is_public};
pub use runtime::RuntimeEgress;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum EgressError {
    #[error("alamat issuer tidak sah")]
    InvalidIssuer,
    #[error("tujuan tidak ada dalam daftar")]
    NotAllowed,
    #[error("aplikasi sedang dipaksa offline")]
    Offline,
    #[error("klien jaringan tidak bisa disiapkan")]
    Setup,
    /// Koneksi belum terbentuk. Permintaan pasti belum diterima dan boleh diulang.
    #[error("server tidak bisa dihubungi")]
    NotSent,
    /// Permintaan mungkin sudah diterima. Token sekali pakai tidak boleh dikirim ulang.
    #[error("jawaban server tidak diterima")]
    Uncertain,
    #[error("jawaban server terlalu besar")]
    TooLarge,
    #[error("jawaban server melewati batas waktu")]
    TimedOut,
    #[error("isi permintaan berbeda dari yang disetujui")]
    NotApproved,
    /// Nama provider mengarah ke perangkat ini, jaringan lokal, atau alamat khusus lain.
    #[error("alamat provider tidak berada di internet publik")]
    Blocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Build {
    Release,
    Development,
}

impl Build {
    pub const CURRENT: Self = if cfg!(debug_assertions) { Self::Development } else { Self::Release };
}

/// Alamat ESAS yang sudah diperiksa. Bentuk teksnya dipertahankan karena klaim `iss` harus sama persis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issuer {
    text: String,
    url: Url,
}

impl Issuer {
    pub fn parse(text: &str, build: Build) -> Result<Self, EgressError> {
        Self::parse_allowing(text, build, None)
    }

    /// `plain` adalah satu alamat publik yang boleh memakai `http`, sama persis dengan `text`. Hanya berlaku di build
    /// pengembangan. Sandi dan token ke alamat itu lewat internet tanpa enkripsi, jadi pemilik yang menuliskannya.
    pub fn parse_allowing(text: &str, build: Build, plain: Option<&str>) -> Result<Self, EgressError> {
        let url = Url::parse(text).map_err(|_| EgressError::InvalidIssuer)?;
        let allowed_scheme = match url.scheme() {
            "https" => true,
            "http" => build == Build::Development && (is_local(url.host()) || plain == Some(text)),
            _ => false,
        };
        // ESAS memakai APP_URL tanpa garis miring penutup. Alamat lain akan gagal belakangan pada klaim `iss`.
        let is_origin = text == url.origin().ascii_serialization();
        if allowed_scheme && is_origin {
            Ok(Self { text: text.to_owned(), url })
        } else {
            Err(EgressError::InvalidIssuer)
        }
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }

    /// Alamat di dalam issuer. `path` ditulis di kode, bukan berasal dari jawaban server.
    pub fn endpoint(&self, path: &'static str) -> Url {
        let mut url = self.url.clone();
        url.set_path(path);
        url
    }
}

fn is_local(host: Option<Host<&str>>) -> bool {
    match host {
        Some(Host::Domain(name)) => name == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback() || ip.is_private(),
        Some(Host::Ipv6(ip)) => ip.is_loopback() || ip.is_unique_local(),
        None => false,
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Limits {
    pub connect: Duration,
    pub total: Duration,
    /// Ukuran jawaban terbesar dalam byte.
    pub body: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self { connect: Duration::from_secs(10), total: Duration::from_secs(30), body: 1024 * 1024 }
    }
}

pub struct Egress {
    client: reqwest::Client,
    issuer: Issuer,
    offline: bool,
    limits: Limits,
}

impl Egress {
    pub fn new(issuer: Issuer, offline: bool, limits: Limits) -> Result<Self, EgressError> {
        let mut client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            // Koneksi lama bisa mati saat perangkat tidur, lalu permintaan sekali pakai jadi tidak pasti.
            .pool_max_idle_per_host(0)
            .connect_timeout(limits.connect)
            .timeout(limits.total)
            .user_agent(concat!("COSMUS/", env!("CARGO_PKG_VERSION")));
        if issuer.url.scheme() == "http" {
            // Tanpa TLS, proxy dari environment akan melihat token. Server lokal juga tidak membutuhkannya.
            client = client.no_proxy();
        }
        Ok(Self { client: client.build().map_err(|_| EgressError::Setup)?, issuer, offline, limits })
    }

    pub fn issuer(&self) -> &Issuer {
        &self.issuer
    }

    /// Mengirim satu kali ke ESAS, tanpa pengulangan dan tanpa mengikuti redirect.
    pub async fn to_issuer(&self, request: Request<Vec<u8>>) -> Result<Response<Vec<u8>>, EgressError> {
        if self.offline {
            return Err(EgressError::Offline);
        }
        let url = Url::parse(&request.uri().to_string()).map_err(|_| EgressError::NotAllowed)?;
        let has_credentials = !url.username().is_empty() || url.password().is_some();
        if url.origin() != self.issuer.url.origin() || has_credentials {
            return Err(EgressError::NotAllowed);
        }

        let request = reqwest::Request::try_from(request).map_err(|_| EgressError::NotAllowed)?;
        // Error reqwest memuat URL, dan URL dapat memuat kode login. Hanya jenisnya yang diteruskan.
        let mut answer = self.client.execute(request).await.map_err(|error| {
            if error.is_connect() { EgressError::NotSent } else { EgressError::Uncertain }
        })?;
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(|_| EgressError::Uncertain)? {
            if body.len() + chunk.len() > self.limits.body {
                return Err(EgressError::TooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        let mut response = Response::new(body);
        *response.status_mut() = answer.status();
        *response.headers_mut() = std::mem::take(answer.headers_mut());
        Ok(response)
    }
}
