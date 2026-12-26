//! Messages API. Parameter `fallbacks` sengaja tidak dikirim, karena persetujuan pengguna menyebut satu model.

use cosmus_egress::{Destination, Parcel};
use serde_json::{Value, json};

use super::{CloudError, Heard, errors, tallied};
use crate::{Request, TokenUsage};

pub(super) const HEADERS: [(&str, &str); 1] = [("anthropic-version", "2026-10-21")];

pub(super) fn parcel(to: Destination, model: &str, request: &Request) -> Parcel {
    let mut body = json!({
        "model": model, "system": request.system, "max_tokens": request.max_output_tokens, "stream": true,
        "messages": [{ "role": "user", "content": request.prompt }],
    });
    if let Some(shape) = &request.shape {
        body["output_config"] = json!({ "format": { "type": "json_schema", "schema": shape.schema } });
    }
    Parcel::new(to, "/v1/messages", None, &HEADERS, body.to_string())
}

pub(super) fn event(event: &Value, heard: &mut Heard) -> Result<(), CloudError> {
    match event["type"].as_str().unwrap_or_default() {
        "message_start" => {
            heard.named(&event["message"]["id"]);
            // Baru menjadi laporan setelah `message_delta` membawa jumlah keluaran akhirnya.
            heard.started = input(&event["message"]["usage"]);
        }
        "content_block_delta" if event["delta"]["type"] == "text_delta" => {
            heard.text.push_str(event["delta"]["text"].as_str().unwrap_or_default());
        }
        "message_delta" => {
            if let Some(reason) = event["delta"]["stop_reason"].as_str() {
                heard.end = Some(match reason {
                    "end_turn" | "stop_sequence" => Ok(()),
                    "max_tokens" | "model_context_window_exceeded" => Err(CloudError::OutputLimit),
                    "refusal" => Err(CloudError::Refused),
                    _ => Err(CloudError::Unexpected),
                });
            }
            let output = event["usage"]["output_tokens"].as_i64();
            let start = input(&event["usage"]).or(heard.started);
            heard.usage = start
                .zip(output)
                .and_then(|(start, output)| tallied(TokenUsage { output, ..start }, &Value::Null));
        }
        "message_stop" => heard.is_closed = true,
        "error" => {
            return Err(errors::words(event).find_map(errors::named).unwrap_or(CloudError::Unexpected));
        }
        _ => {}
    }
    Ok(())
}

/// `input_tokens` milik Anthropic hanya sisa yang tidak menyentuh cache.
fn input(usage: &Value) -> Option<TokenUsage> {
    let fresh = usage["input_tokens"].as_i64()?;
    let cache_write = usage["cache_creation_input_tokens"].as_i64();
    let cache_read = usage["cache_read_input_tokens"].as_i64();
    let input = fresh.checked_add(cache_write.unwrap_or(0))?.checked_add(cache_read.unwrap_or(0))?;
    Some(TokenUsage { input, cache_read, cache_write, ..TokenUsage::default() })
}
