//! Provider cloud. Bentuk permintaan dan laporannya mengikuti dokumentasi resmi tiap provider, yang sumbernya
//! dicatat di `docs/02-architecture.md`.
//!
//! Tidak ada pengulangan otomatis, model pengganti, atau penghitungan token lewat jaringan. Ketiganya mengirim isi
//! atau memakai biaya di luar yang disetujui.

mod anthropic;
pub(crate) mod chat;
mod errors;
mod gemini;
mod openai;
mod sse;

use std::time::Duration;

use cosmus_approval::EgressPermit;
use cosmus_domain::{
    address::BaseUrl,
    work::{Provider, Region},
};
use cosmus_egress::{Answer, Credential, Destination, EgressError, Limits, Parcel, ProviderEgress};
use secrecy::SecretString;
use serde_json::Value;

use crate::{Request, TokenUsage};
use chat::Json;
pub use errors::CloudError;

/// Batas satu jawaban. Model yang berpikir dulu bisa membutuhkan beberapa menit untuk batas keluaran yang dipakai
/// COSMUS.
pub const LIMITS: Limits =
    Limits { connect: Duration::from_secs(10), total: Duration::from_secs(300), body: 16 * 1024 * 1024 };
/// Cadangan untuk penanda pesan yang ditambahkan provider.
pub const FRAMING_TOKENS: i64 = 64;
/// Jawaban error hanya dibaca sejauh ini.
const ERROR_BYTES: usize = 64 * 1024;
const ID_CHARS: usize = 200;

/// Model yang dituju, tanpa kuncinya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Connection {
    pub provider: Provider,
    pub region: Option<Region>,
    /// Hanya untuk layanan yang kompatibel dengan OpenAI.
    pub base: Option<BaseUrl>,
    pub model_ref: String,
}

impl Connection {
    pub fn destination(&self) -> Result<Destination, EgressError> {
        if !self.provider.names(&self.model_ref) {
            return Err(EgressError::NotAllowed);
        }
        Destination::new(self.provider, self.region, self.base.clone())
    }

    /// Jalur di bawah alamat dasar. Provider lain memakai jalurnya sendiri.
    fn under_base(&self, path: &str) -> String {
        format!("{}{path}", self.base.as_ref().map_or("", BaseUrl::path))
    }
}

/// Akhir satu panggilan. Pemakaian bisa ada walaupun jawabannya tidak bisa dipakai.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    pub result: Result<String, CloudError>,
    /// Yang sempat diterima ketika `result` gagal. Bukan jawaban yang lengkap.
    pub partial: Option<String>,
    /// `None` bila provider tidak melaporkannya, atau laporannya tidak cocok dengan jumlahnya sendiri.
    pub usage: Option<TokenUsage>,
    pub response_id: Option<String>,
}

/// Permintaan lengkap untuk satu run, persis seperti yang akan disetujui dan dikirim.
pub fn parcel(connection: &Connection, request: &Request) -> Result<Parcel, EgressError> {
    let to = connection.destination()?;
    let model = connection.model_ref.as_str();
    Ok(match connection.provider {
        Provider::OpenAi => openai::parcel(to, model, request),
        Provider::Anthropic => anthropic::parcel(to, model, request),
        Provider::Gemini => gemini::parcel(to, model, request),
        Provider::DeepSeek => chat::parcel(to, "/chat/completions", "max_tokens", Json::Mode, model, request),
        Provider::QwenCloud => {
            let path = "/compatible-mode/v1/chat/completions";
            chat::parcel(to, path, "max_completion_tokens", Json::Unsure, model, request)
        }
        Provider::Compatible => {
            let limit = compatible_limit(model);
            let path = connection.under_base("/chat/completions");
            chat::parcel(to, &path, limit, Json::Unsure, model, request)
        }
    })
}

/// Nama lama batas keluaran masih yang paling luas diterima di luar OpenAI, tetapi model OpenAI yang berpikir
/// menolaknya, juga bila dipanggil lewat perantara seperti `openai/gpt-5-mini`.
fn compatible_limit(model: &str) -> &'static str {
    let name = model.rsplit('/').next().unwrap_or(model);
    let leading =
        |text: &str| text.chars().take_while(char::is_ascii_digit).collect::<String>().parse::<u32>();
    let is_reasoning = name.strip_prefix("gpt-").is_some_and(|rest| leading(rest).is_ok_and(|n| n >= 5))
        || name.strip_prefix('o').is_some_and(|rest| leading(rest).is_ok());
    if is_reasoning { "max_completion_tokens" } else { "max_tokens" }
}

/// Jumlah token masukan yang tidak mungkin terlampaui, karena satu token mewakili paling sedikit satu byte.
pub fn input_ceiling(request: &Request) -> i64 {
    let schema = request.shape.as_ref().map_or(0, |shape| shape.schema.to_string().len());
    let bytes = request.system.len() + request.prompt.len() + schema;
    i64::try_from(bytes).unwrap_or(i64::MAX).saturating_add(FRAMING_TOKENS)
}

fn credential(provider: Provider, secret: &SecretString) -> Credential<'_> {
    match provider {
        Provider::Anthropic => Credential { header: "x-api-key", prefix: "", secret },
        Provider::Gemini => Credential { header: "x-goog-api-key", prefix: "", secret },
        Provider::OpenAi | Provider::DeepSeek | Provider::QwenCloud | Provider::Compatible => {
            Credential { header: "authorization", prefix: "Bearer ", secret }
        }
    }
}

/// Yang sudah terbaca dari satu jawaban.
#[derive(Default)]
struct Heard {
    text: String,
    /// Masukan yang disebut Anthropic di awal jawaban. Belum menjadi laporan.
    started: Option<TokenUsage>,
    usage: Option<TokenUsage>,
    response_id: Option<String>,
    /// Diisi peristiwa penutup. Tanpa itu jawabannya terputus.
    end: Option<Result<(), CloudError>>,
    /// Tidak ada lagi yang perlu dibaca.
    is_closed: bool,
}

impl Heard {
    fn named(&mut self, id: &Value) {
        let is_id =
            |id: &&str| (1..=ID_CHARS).contains(&id.len()) && id.chars().all(|c| c.is_ascii_graphic());
        let id = id.as_str().filter(is_id);
        if let (None, Some(id)) = (&self.response_id, id) {
            self.response_id = Some(id.to_owned());
        }
    }

    fn data(&mut self, read: Reader, data: &str) -> Result<(), CloudError> {
        if data == "[DONE]" {
            self.is_closed = true;
            return Ok(());
        }
        read(&serde_json::from_str(data).map_err(|_| CloudError::Unexpected)?, self)
    }

    fn report(self, broken: Option<CloudError>) -> Report {
        let text = without_thoughts(&self.text);
        let has_text = !text.trim().is_empty();
        let result = match self.end {
            Some(Ok(())) if !has_text => Err(CloudError::Unexpected),
            Some(end) => end,
            None => Err(broken.unwrap_or(CloudError::Interrupted)),
        };
        // Yang dihentikan karena isinya ditolak provider tidak disimpan sebagai hasil sebagian.
        let is_kept = has_text && matches!(result, Err(error) if error != CloudError::Refused);
        Report {
            partial: is_kept.then(|| text.to_owned()),
            result: result.map(|()| text.to_owned()),
            usage: self.usage,
            response_id: self.response_id,
        }
    }
}

/// Sebagian model menulis jalan pikirannya di antara tanda ini, sebelum jawabannya. Itu bukan hasil.
fn without_thoughts(text: &str) -> &str {
    let Some(thoughts) = text.trim_start().strip_prefix("<think>") else { return text };
    thoughts.split_once("</think>").map_or("", |(_, answer)| answer.trim_start())
}

/// Pembaca satu peristiwa dalam bentuk milik satu provider.
type Reader = fn(&Value, &mut Heard) -> Result<(), CloudError>;

const fn reader(provider: Provider) -> Reader {
    match provider {
        Provider::OpenAi => openai::event,
        Provider::Anthropic => anthropic::event,
        Provider::Gemini => gemini::event,
        Provider::DeepSeek | Provider::QwenCloud | Provider::Compatible => chat::event,
    }
}

/// Mengirim isi yang disetujui dan membaca jawabannya sampai selesai. Melepas future ini memutus koneksinya.
pub async fn ask(
    egress: &ProviderEgress,
    permit: EgressPermit,
    connection: &Connection,
    parcel: &Parcel,
    key: &SecretString,
) -> Report {
    let mut heard = Heard::default();
    let sent = egress.send(permit, parcel, credential(connection.provider, key)).await;
    let broken = match sent {
        Err(error) => Some(error.into()),
        Ok(mut answer) => match answer.status() {
            200 => listen(reader(connection.provider), &mut answer, &mut heard).await.err(),
            _ => Some(refusal(connection.provider, &mut answer).await),
        },
    };
    heard.report(broken)
}

/// Jawaban runtime GGUF, yang bentuknya sama dengan Chat Completions.
pub(crate) async fn read_chat(answer: &mut Answer) -> Report {
    let mut heard = Heard::default();
    let broken = listen(chat::event, answer, &mut heard).await.err();
    heard.report(broken)
}

async fn listen(read: Reader, answer: &mut Answer, heard: &mut Heard) -> Result<(), CloudError> {
    let mut lines = sse::Lines::default();
    while !heard.is_closed {
        let Some(chunk) = answer.chunk().await? else { break };
        for data in lines.push(&chunk)? {
            heard.data(read, &data)?;
        }
    }
    Ok(())
}

async fn refusal(provider: Provider, answer: &mut Answer) -> CloudError {
    let mut body = Vec::new();
    while let Ok(Some(chunk)) = answer.chunk().await {
        body.extend(chunk);
        if body.len() > ERROR_BYTES {
            break;
        }
    }
    let wait_s = answer.header("retry-after").and_then(|wait| wait.parse().ok());
    let body = serde_json::from_slice(&body).unwrap_or_default();
    // Alamat dasarnya diisi pengguna, jadi yang tidak ditemukan bisa alamatnya.
    if provider == Provider::Compatible
        && matches!(answer.status(), 404 | 405)
        && errors::words(&body).find_map(errors::named) != Some(CloudError::ModelNotFound)
    {
        return CloudError::AddressNotFound;
    }
    errors::refusal(answer.status(), &body, wait_s)
}

/// Apakah kunci dan modelnya bisa diperiksa tanpa mengirim isi. Qwen Cloud tidak mendokumentasikan alamat untuk itu.
pub const fn can_check(provider: Provider) -> bool {
    !matches!(provider, Provider::QwenCloud)
}

/// Memeriksa kunci dan ID model lewat daftar model provider.
pub async fn check(
    egress: &ProviderEgress,
    connection: &Connection,
    key: &SecretString,
) -> Result<(), CloudError> {
    let model = &connection.model_ref;
    let (path, headers): (String, &[_]) = match connection.provider {
        Provider::OpenAi => (format!("/v1/models/{model}"), &[]),
        Provider::Anthropic => (format!("/v1/models/{model}"), &anthropic::HEADERS),
        Provider::Gemini => (format!("/v1beta/models/{model}"), &[]),
        Provider::DeepSeek => ("/models".into(), &[]),
        Provider::Compatible => (connection.under_base("/models"), &[]),
        Provider::QwenCloud => return Err(CloudError::Unexpected),
    };
    let to = connection.destination()?;
    let mut answer = egress.look_up(to, &path, headers, credential(connection.provider, key)).await?;
    if answer.status() != 200 {
        return Err(refusal(connection.provider, &mut answer).await);
    }
    if matches!(connection.provider, Provider::DeepSeek | Provider::Compatible) {
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await? {
            body.extend(chunk);
        }
        let list: Value = serde_json::from_slice(&body).map_err(|_| CloudError::Unexpected)?;
        let known = list["data"].as_array().ok_or(CloudError::Unexpected)?;
        if !known.iter().any(|known| known["id"] == model.as_str()) {
            return Err(CloudError::ModelNotFound);
        }
    }
    Ok(())
}

/// Laporan yang tidak cocok dengan jumlahnya sendiri dianggap tidak ada.
fn tallied(usage: TokenUsage, total: &Value) -> Option<TokenUsage> {
    let is_sound = usage.input >= 0
        && usage.output >= 0
        && total.as_i64().is_none_or(|total| usage.input.checked_add(usage.output) == Some(total));
    is_sound.then_some(usage)
}
