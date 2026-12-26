//! Port menuju model. Hanya worker kerja yang memanggilnya, dan selalu untuk satu `task_run_id`.
//!
//! Model lokal lewat [`InferenceGateway`]. Percakapan dengan runtime GGUF ada di [`local`]. Build pengembangan juga
//! memuat [`Simulator`], sedangkan build rilis memakai [`NoModel`] di tempatnya. Provider cloud ada di [`cloud`],
//! terpisah karena setiap pengirimannya membutuhkan izin.

pub mod cloud;
pub mod local;

use std::{pin::Pin, time::Duration};

use cosmus_domain::work::Template;
use serde_json::Value;

pub type Counted<'a> = Pin<Box<dyn Future<Output = Result<i64, GatewayError>> + Send + 'a>>;
pub type Reply<'a> = Pin<Box<dyn Future<Output = Answer> + Send + 'a>>;

/// Asal model pada setiap catatan pemakaian dari simulator.
pub const SIMULATION: &str = "simulation";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Model {
    pub title: String,
    pub model_ref: String,
    /// Asal model, ikut tercatat di pemakaian.
    pub scope: String,
    /// Ruang untuk masukan dan keluaran sekaligus.
    pub context_tokens: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub template: Template,
    pub system: String,
    pub prompt: String,
    pub max_output_tokens: i64,
    /// Bentuk jawaban yang diminta. Tidak semua provider memaksakannya, jadi pemanggil tetap memeriksa jawabannya.
    pub shape: Option<Shape>,
}

/// JSON Schema dengan semua kunci wajib dan tanpa kunci lain, seperti yang diminta mode ketat OpenAI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shape {
    pub name: &'static str,
    pub schema: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub text: Result<String, GatewayError>,
    /// Yang sempat ditulis ketika `text` gagal.
    pub partial: Option<String>,
    /// `None` bila model tidak melaporkannya. Angkanya tidak pernah ditebak. Jawaban yang terpotong tetap membawa
    /// pemakaiannya.
    pub usage: Option<TokenUsage>,
}

impl From<GatewayError> for Answer {
    fn from(error: GatewayError) -> Self {
        Self { text: Err(error), partial: None, usage: None }
    }
}

/// Cache dan penalaran sudah termasuk di dalam `input` dan `output`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TokenUsage {
    pub input: i64,
    pub output: i64,
    pub cache_read: Option<i64>,
    pub cache_write: Option<i64>,
    pub reasoning: Option<i64>,
}

impl TokenUsage {
    pub const fn new(input: i64, output: i64) -> Self {
        Self { input, output, cache_read: None, cache_write: None, reasoning: None }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum GatewayError {
    #[error("tidak ada model yang bisa dipakai di perangkat ini")]
    Unavailable,
    #[error("isi folder runtime berbeda dari yang dikenal aplikasi")]
    RuntimeDamaged,
    #[error("file model hilang atau berubah")]
    FileMissing,
    #[error("runtime menolak model ini")]
    Incompatible,
    #[error("model memakai memori lebih dari batasnya")]
    OverMemory,
    #[error("model tidak siap atau tidak menjawab dalam batas waktu")]
    TimedOut,
    #[error("isinya melebihi batas token masukan")]
    InputTooLong,
    #[error("jawabannya terpotong batas token")]
    OutputLimit,
    #[error("model gagal menjawab")]
    Failed,
}

impl GatewayError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::Unavailable => "RUNTIME_UNAVAILABLE",
            Self::RuntimeDamaged => "RUNTIME_DAMAGED",
            Self::FileMissing => "MODEL_FILE_MISSING",
            Self::Incompatible => "MODEL_INCOMPATIBLE",
            Self::OverMemory => "MEMORY_LIMIT",
            Self::TimedOut => "MODEL_TIMEOUT",
            Self::InputTooLong => "INPUT_TOO_LONG",
            Self::OutputLimit => "OUTPUT_LIMIT",
            Self::Failed => "PROVIDER_ERROR",
        }
    }
}

pub trait InferenceGateway: Send + Sync {
    /// Model yang siap dipakai.
    fn models(&self) -> Vec<Model>;

    /// Dihitung sebelum pengiriman, supaya masukan yang melebihi batas tidak pernah dikirim.
    fn count_tokens<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Counted<'a>;

    /// Melepas future ini menghentikan pekerjaannya.
    fn generate<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Reply<'a>;
}

pub struct NoModel;

impl InferenceGateway for NoModel {
    fn models(&self) -> Vec<Model> {
        Vec::new()
    }

    fn count_tokens<'a>(&'a self, _: &'a str, _: &'a Request) -> Counted<'a> {
        Box::pin(async { Err(GatewayError::Unavailable) })
    }

    fn generate<'a>(&'a self, _: &'a str, _: &'a Request) -> Reply<'a> {
        Box::pin(async { GatewayError::Unavailable.into() })
    }
}

/// Jawaban tetap untuk mencoba alur kerja. Tidak memanggil model, dan hasilnya menyebutkan itu.
pub struct Simulator {
    delay: Duration,
}

impl Simulator {
    pub const fn new(delay: Duration) -> Self {
        Self { delay }
    }
}

impl InferenceGateway for Simulator {
    fn models(&self) -> Vec<Model> {
        vec![Model {
            title: "Simulasi".into(),
            model_ref: "simulator-cosmus".into(),
            scope: SIMULATION.into(),
            context_tokens: 8_192,
        }]
    }

    fn count_tokens<'a>(&'a self, _: &'a str, request: &'a Request) -> Counted<'a> {
        Box::pin(async move { Ok(counted(request)) })
    }

    fn generate<'a>(&'a self, _: &'a str, request: &'a Request) -> Reply<'a> {
        Box::pin(async move {
            tokio::time::sleep(self.delay).await;
            let output = example(request.template).output.min(request.max_output_tokens);
            let text = format!(
                "Contoh dari simulator. Tidak ada model yang dipanggil.\n\nBahan yang diterima:\n\n{}",
                request.prompt
            );
            Answer { text: Ok(text), partial: None, usage: Some(TokenUsage::new(counted(request), output)) }
        })
    }
}

fn counted(request: &Request) -> i64 {
    let letters = request.system.chars().count() + request.prompt.chars().count();
    let counted = i64::try_from(letters.div_ceil(4)).unwrap_or(i64::MAX);
    counted.max(example(request.template).input)
}

const fn example(template: Template) -> TokenUsage {
    match template {
        Template::Brief => TokenUsage::new(420, 210),
        Template::Script => TokenUsage::new(680, 290),
        Template::General | Template::Checklist => TokenUsage::new(300, 150),
    }
}
