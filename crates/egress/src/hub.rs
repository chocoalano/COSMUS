//! Unduhan file model dari Hugging Face. Hanya mengambil file yang revisi, ukuran, dan hash-nya sudah diketahui, tanpa
//! kredensial dan tanpa mengirim apa pun tentang pengguna.

use std::time::Duration;

use http::{
    StatusCode,
    header::{CONTENT_LENGTH, CONTENT_RANGE, LOCATION, RANGE},
};
use reqwest::Response;
use url::Url;

use crate::{
    EgressError,
    provider::{Lookup, broken, client, refused},
};

const HOST: &str = "https://huggingface.co";
const CONNECT: Duration = Duration::from_secs(10);
/// Unduhan boleh lama, tetapi tidak boleh diam selama ini.
const SILENCE: Duration = Duration::from_secs(30);
const HOPS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum HubError {
    #[error(transparent)]
    Egress(#[from] EgressError),
    #[error("model ini memerlukan persetujuan di Hugging Face")]
    Gated,
    #[error("file model tidak ada lagi di Hugging Face")]
    Missing,
    #[error("file di Hugging Face berbeda dari yang tercatat di aplikasi")]
    Changed,
    #[error("Hugging Face sedang sibuk")]
    Busy,
    #[error("jawaban Hugging Face tidak dikenal")]
    Unexpected,
}

/// Satu file pada satu commit, dengan isi yang sudah diketahui.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HubFile {
    path: String,
    sha256: String,
    size: u64,
}

impl HubFile {
    pub fn new(repo: &str, revision: &str, file: &str, sha256: &str, size: u64) -> Result<Self, EgressError> {
        let is_hex = |text: &str, length: usize| {
            text.len() == length && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
        };
        let is_name = |text: &str| {
            !text.is_empty()
                && !text.starts_with('.')
                && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-'))
        };
        let is_repo = repo.split_once('/').is_some_and(|(owner, name)| is_name(owner) && is_name(name));
        if is_repo && is_hex(revision, 40) && is_name(file) && is_hex(sha256, 64) && size > 0 {
            Ok(Self { path: format!("/{repo}/resolve/{revision}/{file}"), sha256: sha256.into(), size })
        } else {
            Err(EgressError::NotAllowed)
        }
    }
}

pub struct HubEgress {
    client: reqwest::Client,
    is_offline: bool,
    base: Url,
}

impl HubEgress {
    pub fn new(is_offline: bool) -> Result<Self, EgressError> {
        let base = Url::parse(HOST).map_err(|_| EgressError::Setup)?;
        Self::with(base, is_offline, SILENCE)
    }

    /// Server palsu menggantikan `huggingface.co`. Aturan redirect tetap berlaku.
    #[cfg(feature = "test-support")]
    pub fn reaching(base: Url, is_offline: bool, silence: Duration) -> Result<Self, EgressError> {
        Self::with(base, is_offline, silence)
    }

    fn with(base: Url, is_offline: bool, silence: Duration) -> Result<Self, EgressError> {
        let builder = client(CONNECT, Lookup::System).read_timeout(silence);
        Ok(Self { client: builder.build().map_err(|_| EgressError::Setup)?, is_offline, base })
    }

    /// Membuka unduhan mulai dari byte `from`. Bila server tidak bisa melanjutkan, [`Download::starts_at`] kembali 0.
    ///
    /// Hash dan ukuran yang disebut Hugging Face dicocokkan sebelum satu byte pun diunduh. Pemanggil tetap wajib
    /// menghitung hash seluruh file, karena jawaban ini belum membuktikan isinya.
    pub async fn open(&self, file: &HubFile, from: u64) -> Result<Download, HubError> {
        if from >= file.size {
            return Err(HubError::Unexpected);
        }
        let mut url = self.base.clone();
        url.set_path(&file.path);
        let mut answer = self.get(url.clone(), from).await?;
        let (digest, size) = (header(&answer, "x-linked-etag"), header(&answer, "x-linked-size"));
        match (digest, size) {
            (Some(digest), Some(size)) => {
                if digest.trim_matches('"') != file.sha256 || size.parse() != Ok(file.size) {
                    return Err(HubError::Changed);
                }
            }
            _ => return Err(refusal(&answer)),
        }
        for _ in 0..HOPS {
            if !answer.status().is_redirection() {
                return Download::of(answer, file, from);
            }
            let next = header(&answer, LOCATION.as_str()).and_then(|location| url.join(location).ok());
            url = next.ok_or(HubError::Unexpected)?;
            if !self.is_allowed(&url) {
                return Err(EgressError::NotAllowed.into());
            }
            answer = self.get(url.clone(), from).await?;
        }
        Err(HubError::Unexpected)
    }

    fn is_allowed(&self, url: &Url) -> bool {
        is_hub(url) || (cfg!(feature = "test-support") && url.origin() == self.base.origin())
    }

    async fn get(&self, url: Url, from: u64) -> Result<Response, EgressError> {
        if self.is_offline {
            return Err(EgressError::Offline);
        }
        let mut request = self.client.get(url);
        if from > 0 {
            request = request.header(RANGE, format!("bytes={from}-"));
        }
        request.send().await.map_err(|error| refused(&error))
    }
}

/// Hugging Face dan host unduhannya, hanya lewat HTTPS biasa.
pub fn is_hub(url: &Url) -> bool {
    let is_known = url.domain().is_some_and(|host| {
        host == "huggingface.co" || host.ends_with(".huggingface.co") || host.ends_with(".hf.co")
    });
    is_known
        && url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

fn header<'a>(answer: &'a Response, name: &str) -> Option<&'a str> {
    answer.headers().get(name)?.to_str().ok()
}

fn refusal(answer: &Response) -> HubError {
    match answer.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => HubError::Gated,
        StatusCode::NOT_FOUND | StatusCode::GONE => HubError::Missing,
        StatusCode::TOO_MANY_REQUESTS => HubError::Busy,
        status if status.is_server_error() => HubError::Busy,
        _ => HubError::Unexpected,
    }
}

/// Isi file yang dibaca sepotong demi sepotong. Melepasnya memutus koneksi.
#[derive(Debug)]
pub struct Download {
    answer: Response,
    starts_at: u64,
    left: u64,
}

impl Download {
    fn of(answer: Response, file: &HubFile, from: u64) -> Result<Self, HubError> {
        let starts_at = match answer.status() {
            StatusCode::OK => 0,
            StatusCode::PARTIAL_CONTENT => {
                let expected = format!("bytes {from}-{}/{}", file.size - 1, file.size);
                if header(&answer, CONTENT_RANGE.as_str()) != Some(&expected) {
                    return Err(HubError::Unexpected);
                }
                from
            }
            _ => return Err(refusal(&answer)),
        };
        let left = file.size - starts_at;
        let length = header(&answer, CONTENT_LENGTH.as_str()).map(str::parse::<u64>);
        if length.is_some_and(|length| length != Ok(left)) {
            return Err(HubError::Changed);
        }
        Ok(Self { answer, starts_at, left })
    }

    /// Letak byte pertama yang akan dibaca.
    pub fn starts_at(&self) -> u64 {
        self.starts_at
    }

    /// `None` hanya bila seluruh file sudah diterima. Koneksi yang putus di tengah adalah error.
    pub async fn chunk(&mut self) -> Result<Option<Vec<u8>>, EgressError> {
        let Some(chunk) = self.answer.chunk().await.map_err(|error| broken(&error))? else {
            return if self.left == 0 { Ok(None) } else { Err(EgressError::Uncertain) };
        };
        self.left = self.left.checked_sub(chunk.len() as u64).ok_or(EgressError::TooLarge)?;
        Ok(Some(chunk.to_vec()))
    }
}
