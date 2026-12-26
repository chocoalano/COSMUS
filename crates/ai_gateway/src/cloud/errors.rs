//! Kegagalan provider dalam satu bahasa. Pesan asli provider tidak diteruskan, karena bisa memuat isi permintaan.

use cosmus_egress::EgressError;
use serde_json::Value;

/// Lebih lama dari ini tidak berguna untuk ditunggu.
const LONGEST_WAIT_S: u64 = 86_400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CloudError {
    #[error("aplikasi sedang dipaksa offline")]
    Offline,
    /// Koneksi tidak terbentuk, jadi tidak ada yang terkirim.
    #[error("provider tidak bisa dihubungi")]
    Unreachable,
    #[error("alamat provider tidak berada di internet publik")]
    Blocked,
    #[error("kunci API ditolak")]
    Unauthorized,
    #[error("kunci ini tidak berhak memakai model atau region itu")]
    Forbidden,
    #[error("saldo atau kuota habis")]
    NoQuota,
    #[error("model tidak ditemukan")]
    ModelNotFound,
    /// Hanya untuk alamat dasar yang diisi pengguna.
    #[error("alamat dasar atau model tidak ditemukan")]
    AddressNotFound,
    #[error("terlalu banyak permintaan")]
    RateLimited { wait_s: Option<u64> },
    #[error("masukan terlalu panjang untuk model ini")]
    InputTooLong,
    #[error("provider menolak bentuk permintaan")]
    Rejected,
    #[error("provider sedang gangguan")]
    Busy,
    #[error("model menolak menjawab")]
    Refused,
    #[error("jawaban terpotong oleh batas token")]
    OutputLimit,
    #[error("jawaban terputus")]
    Interrupted,
    #[error("batas waktu habis")]
    TimedOut,
    #[error("jawaban provider tidak dikenali")]
    Unexpected,
}

impl CloudError {
    /// Kode run di `docs/04-api-contract.md`.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Offline => "NETWORK_DISABLED",
            Self::Unreachable => "PROVIDER_UNREACHABLE",
            Self::Blocked => "PROVIDER_ADDRESS_REFUSED",
            Self::Unauthorized => "CREDENTIAL_REJECTED",
            Self::Forbidden => "PROVIDER_FORBIDDEN",
            Self::NoQuota => "PROVIDER_QUOTA",
            Self::ModelNotFound => "MODEL_NOT_FOUND",
            Self::AddressNotFound => "PROVIDER_PATH_NOT_FOUND",
            Self::RateLimited { .. } => "RATE_LIMITED",
            Self::InputTooLong => "INPUT_TOO_LONG",
            Self::Rejected => "PROVIDER_REJECTED",
            Self::Busy => "PROVIDER_BUSY",
            Self::Refused => "MODEL_REFUSED",
            Self::OutputLimit => "OUTPUT_LIMIT",
            Self::Interrupted => "PROVIDER_INTERRUPTED",
            Self::TimedOut => "MODEL_TIMEOUT",
            Self::Unexpected => "PROVIDER_ERROR",
        }
    }
}

impl From<EgressError> for CloudError {
    fn from(error: EgressError) -> Self {
        match error {
            EgressError::Offline => Self::Offline,
            EgressError::NotSent | EgressError::Setup => Self::Unreachable,
            EgressError::Blocked => Self::Blocked,
            EgressError::Uncertain => Self::Interrupted,
            EgressError::TimedOut => Self::TimedOut,
            EgressError::TooLarge
            | EgressError::NotAllowed
            | EgressError::NotApproved
            | EgressError::InvalidIssuer => Self::Unexpected,
        }
    }
}

/// Error di tengah jawaban, menurut kata kuncinya saja.
pub(super) fn named(word: &str) -> Option<CloudError> {
    let quota = ["insufficient_quota", "credit_balance_exhausted", "Arrearage", "billing_error"];
    Some(match word {
        word if quota.contains(&word) || word.ends_with("spend_limit_exceeded") => CloudError::NoQuota,
        "rate_limit_exceeded" | "rate_limit_error" | "slow_down" | "RESOURCE_EXHAUSTED" => {
            CloudError::RateLimited { wait_s: None }
        }
        "context_length_exceeded" => CloudError::InputTooLong,
        "model_not_found" => CloudError::ModelNotFound,
        "data_inspection_failed" | "content_filter" => CloudError::Refused,
        "API_KEY_INVALID" | "invalid_api_key" | "authentication_error" => CloudError::Unauthorized,
        "server_error" | "overloaded_error" | "api_error" | "timeout_error" | "UNAVAILABLE" | "INTERNAL"
        | "DEADLINE_EXCEEDED" => CloudError::Busy,
        _ => return None,
    })
}

/// Kata kunci dari badan error semua provider: `code`, `type`, `status`, dan `reason` milik Google.
pub(super) fn words(body: &Value) -> impl Iterator<Item = &str> {
    let error = &body["error"];
    let details = error["details"].as_array().into_iter().flatten().map(|detail| &detail["reason"]);
    [&error["code"], &error["type"], &error["status"]].into_iter().chain(details).filter_map(Value::as_str)
}

pub(super) fn refusal(status: u16, body: &Value, wait_s: Option<u64>) -> CloudError {
    let known = words(body).find_map(named);
    match status {
        401 => CloudError::Unauthorized,
        402 => CloudError::NoQuota,
        403 => known.filter(|error| *error == CloudError::NoQuota).unwrap_or(CloudError::Forbidden),
        404 => CloudError::ModelNotFound,
        413 => CloudError::InputTooLong,
        400 | 422 => known.unwrap_or(CloudError::Rejected),
        429 if known == Some(CloudError::NoQuota) => CloudError::NoQuota,
        429 => {
            let wait_s = wait_s.or_else(|| google_wait(body)).map(|wait| wait.min(LONGEST_WAIT_S));
            CloudError::RateLimited { wait_s }
        }
        408 | 500..=599 => CloudError::Busy,
        _ => CloudError::Unexpected,
    }
}

/// `"37.2s"` dibulatkan ke atas.
fn google_wait(body: &Value) -> Option<u64> {
    let wait =
        body["error"]["details"].as_array()?.iter().find_map(|detail| detail["retryDelay"].as_str())?;
    let (whole, part) = wait.strip_suffix('s')?.split_once('.').unwrap_or((wait.strip_suffix('s')?, ""));
    Some(whole.parse::<u64>().ok()?.saturating_add(u64::from(part.contains(|c| c != '0'))))
}
