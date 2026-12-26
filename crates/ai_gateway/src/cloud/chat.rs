//! Bentuk Chat Completions milik DeepSeek, Qwen Cloud, layanan lain yang kompatibel dengan OpenAI, dan runtime GGUF.

use cosmus_egress::{Destination, Parcel};
use serde_json::{Value, json};

use super::{CloudError, Heard, errors, tallied};
use crate::{Request, TokenUsage};

/// Apakah mode JSON berlaku untuk semua model providernya. Di Qwen Cloud dan layanan lain dukungannya berbeda tiap
/// model, dan yang tidak mendukung menolak seluruh permintaannya.
#[derive(Clone, Copy)]
pub(super) enum Json {
    Mode,
    Unsure,
}

pub(super) fn parcel(
    to: Destination,
    path: &str,
    output_limit: &str,
    json: Json,
    model: &str,
    request: &Request,
) -> Parcel {
    let mut body = body(model, request);
    body[output_limit] = request.max_output_tokens.into();
    if let (Some(_), Json::Mode) = (&request.shape, json) {
        body["response_format"] = json!({ "type": "json_object" });
    }
    Parcel::new(to, path, None, &[], body.to_string())
}

/// Permintaan tanpa batas keluaran, karena namanya berbeda di tiap server.
pub(crate) fn body(model: &str, request: &Request) -> Value {
    json!({
        "model": model, "stream": true, "stream_options": { "include_usage": true },
        "messages": [
            { "role": "system", "content": request.system },
            { "role": "user", "content": request.prompt },
        ],
    })
}

pub(super) fn event(event: &Value, heard: &mut Heard) -> Result<(), CloudError> {
    if event["error"].is_object() {
        return Err(errors::words(event).find_map(errors::named).unwrap_or(CloudError::Unexpected));
    }
    heard.named(&event["id"]);
    // Pemakaian datang bersama potongan terakhir, atau sesudahnya dengan `choices` kosong.
    if event["usage"].is_object() {
        heard.usage = usage(&event["usage"]);
    }
    let choice = &event["choices"][0];
    // `reasoning_content` tidak ditampilkan. Tokennya tetap terhitung di laporan pemakaian.
    heard.text.push_str(choice["delta"]["content"].as_str().unwrap_or_default());
    if let Some(reason) = choice["finish_reason"].as_str() {
        heard.end = Some(match reason {
            "stop" => Ok(()),
            "length" => Err(CloudError::OutputLimit),
            "content_filter" => Err(CloudError::Refused),
            "insufficient_system_resource" => Err(CloudError::Busy),
            "aborted" => Err(CloudError::Interrupted),
            _ => Err(CloudError::Unexpected),
        });
    }
    Ok(())
}

fn usage(usage: &Value) -> Option<TokenUsage> {
    let cached = usage["prompt_cache_hit_tokens"].as_i64();
    let reported = TokenUsage {
        input: usage["prompt_tokens"].as_i64()?,
        output: usage["completion_tokens"].as_i64()?,
        cache_read: cached.or_else(|| usage["prompt_tokens_details"]["cached_tokens"].as_i64()),
        cache_write: None,
        reasoning: usage["completion_tokens_details"]["reasoning_tokens"].as_i64(),
    };
    tallied(reported, &usage["total_tokens"])
}
