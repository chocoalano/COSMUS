//! Percakapan dengan `llama-server` lewat Unix socket. Prosesnya diurus `cosmus-local-runtime`.

use std::path::Path;

use cosmus_egress::{EgressError, RuntimeEgress};
use secrecy::SecretString;
use serde_json::{Value, json};

use crate::{
    Answer, GatewayError, Request,
    cloud::{self, CloudError},
};

/// Jawaban selain hasil model selalu pendek.
const REPORT_BYTES: usize = 256 * 1024;

pub struct LocalServer {
    egress: RuntimeEgress,
}

impl LocalServer {
    /// Belum menghubungi apa pun.
    pub fn at(socket: &Path, key: &SecretString) -> Result<Self, GatewayError> {
        Ok(Self { egress: RuntimeEgress::new(socket, key).map_err(|_| GatewayError::Unavailable)? })
    }

    /// Modelnya sudah dimuat dan siap menerima pekerjaan.
    pub async fn is_ready(&self) -> bool {
        self.egress.get("/health").await.is_ok_and(|answer| answer.status() == 200)
    }

    /// Konteks yang benar-benar disediakan runtime.
    pub async fn context(&self) -> Result<u32, GatewayError> {
        let report = self.report(self.egress.get("/props").await).await?;
        let context = report["default_generation_settings"]["n_ctx"].as_u64();
        context.and_then(|context| u32::try_from(context).ok()).ok_or(GatewayError::Failed)
    }

    /// Jumlah token masukan menurut templat percakapan modelnya. Tidak menjalankan inferensi.
    pub async fn count(&self, request: &Request) -> Result<i64, GatewayError> {
        let body = cloud::chat::body("lokal", request).to_string();
        let answer = self.egress.post("/v1/chat/completions/input_tokens", body).await;
        self.report(answer).await?["input_tokens"].as_i64().ok_or(GatewayError::Failed)
    }

    /// Melepas future ini memutus sambungan, dan runtime berhenti menghitung.
    pub async fn answer(&self, request: &Request) -> Answer {
        let mut body = cloud::chat::body("lokal", request);
        body["max_tokens"] = request.max_output_tokens.into();
        if let Some(shape) = &request.shape {
            body["response_format"] = json!({ "type": "json_schema", "schema": shape.schema });
        }
        match self.egress.post("/v1/chat/completions", body.to_string()).await {
            Ok(mut answer) if answer.status() == 200 => {
                let report = cloud::read_chat(&mut answer).await;
                Answer {
                    text: report.result.map_err(GatewayError::from),
                    partial: report.partial,
                    usage: report.usage,
                }
            }
            _ => GatewayError::Failed.into(),
        }
    }

    async fn report(
        &self,
        answer: Result<cosmus_egress::Answer, EgressError>,
    ) -> Result<Value, GatewayError> {
        let mut answer = answer.map_err(|_| GatewayError::Failed)?;
        if answer.status() != 200 {
            return Err(GatewayError::Failed);
        }
        let mut body = Vec::new();
        while let Some(chunk) = answer.chunk().await.map_err(|_| GatewayError::Failed)? {
            body.extend(chunk);
            if body.len() > REPORT_BYTES {
                return Err(GatewayError::Failed);
            }
        }
        serde_json::from_slice(&body).map_err(|_| GatewayError::Failed)
    }
}

impl From<CloudError> for GatewayError {
    fn from(error: CloudError) -> Self {
        match error {
            CloudError::OutputLimit => Self::OutputLimit,
            CloudError::InputTooLong => Self::InputTooLong,
            _ => Self::Failed,
        }
    }
}
