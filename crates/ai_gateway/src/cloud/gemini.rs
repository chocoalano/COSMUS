//! `streamGenerateContent`. Tidak ada peristiwa penutup selain `finishReason` pada potongan terakhir.

use cosmus_egress::{Destination, Parcel};
use serde_json::{Value, json};

use super::{CloudError, Heard, errors, tallied};
use crate::{Request, TokenUsage};

pub(super) fn parcel(to: Destination, model: &str, request: &Request) -> Parcel {
    let mut body = json!({
        "systemInstruction": { "parts": [{ "text": request.system }] },
        "contents": [{ "role": "user", "parts": [{ "text": request.prompt }] }],
        "generationConfig": { "maxOutputTokens": request.max_output_tokens },
    });
    if let Some(shape) = &request.shape {
        body["generationConfig"]["responseMimeType"] = "application/json".into();
        body["generationConfig"]["responseJsonSchema"] = shape.schema.clone();
    }
    let path = format!("/v1beta/models/{model}:streamGenerateContent");
    Parcel::new(to, path, Some("alt=sse"), &[], body.to_string())
}

pub(super) fn event(event: &Value, heard: &mut Heard) -> Result<(), CloudError> {
    if event["error"].is_object() {
        return Err(errors::words(event).find_map(errors::named).unwrap_or(CloudError::Unexpected));
    }
    heard.named(&event["responseId"]);
    let candidate = &event["candidates"][0];
    for part in candidate["content"]["parts"].as_array().into_iter().flatten() {
        if part["thought"] != true {
            heard.text.push_str(part["text"].as_str().unwrap_or_default());
        }
    }
    let end = match candidate["finishReason"].as_str() {
        _ if event["promptFeedback"]["blockReason"].is_string() => Err(CloudError::Refused),
        None => return Ok(()),
        Some("STOP") => Ok(()),
        Some("MAX_TOKENS") => Err(CloudError::OutputLimit),
        Some("MALFORMED_FUNCTION_CALL" | "OTHER" | "FINISH_REASON_UNSPECIFIED") => {
            Err(CloudError::Unexpected)
        }
        // Selebihnya adalah alasan penolakan, seperti SAFETY dan RECITATION.
        Some(_) => Err(CloudError::Refused),
    };
    heard.end = Some(end);
    heard.usage = usage(&event["usageMetadata"]);
    Ok(())
}

/// Penalaran dilaporkan di luar `candidatesTokenCount`, tetapi ditagih sebagai keluaran.
fn usage(usage: &Value) -> Option<TokenUsage> {
    let count = |name: &str| usage[name].as_i64();
    let reasoning = count("thoughtsTokenCount");
    let reported = TokenUsage {
        input: count("promptTokenCount")?.checked_add(count("toolUsePromptTokenCount").unwrap_or(0))?,
        output: count("candidatesTokenCount").unwrap_or(0).checked_add(reasoning.unwrap_or(0))?,
        cache_read: count("cachedContentTokenCount"),
        cache_write: None,
        reasoning,
    };
    tallied(reported, &usage["totalTokenCount"])
}
