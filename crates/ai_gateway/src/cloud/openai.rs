//! Responses API. `store: false`, karena bawaannya menyimpan jawaban di OpenAI.

use cosmus_egress::{Destination, Parcel};
use serde_json::{Value, json};

use super::{CloudError, Heard, errors, tallied};
use crate::{Request, TokenUsage};

pub(super) fn parcel(to: Destination, model: &str, request: &Request) -> Parcel {
    let mut body = json!({
        "model": model, "instructions": request.system, "input": request.prompt,
        "max_output_tokens": request.max_output_tokens, "stream": true, "store": false,
    });
    if let Some(shape) = &request.shape {
        body["text"] = json!({ "format": {
            "type": "json_schema", "name": shape.name, "strict": true, "schema": shape.schema,
        } });
    }
    Parcel::new(to, "/v1/responses", None, &[], body.to_string())
}

pub(super) fn event(event: &Value, heard: &mut Heard) -> Result<(), CloudError> {
    let response = &event["response"];
    heard.named(&response["id"]);
    match event["type"].as_str().unwrap_or_default() {
        "response.output_text.delta" => heard.text.push_str(event["delta"].as_str().unwrap_or_default()),
        "response.refusal.delta" => heard.end = Some(Err(CloudError::Refused)),
        "error" => {
            return Err(event["code"].as_str().and_then(errors::named).unwrap_or(CloudError::Unexpected));
        }
        kind @ ("response.completed" | "response.incomplete" | "response.failed") => {
            heard.usage = usage(&response["usage"]);
            heard.is_closed = true;
            let end = match kind {
                "response.completed" => Ok(()),
                "response.incomplete" => Err(match response["incomplete_details"]["reason"].as_str() {
                    Some("max_output_tokens") => CloudError::OutputLimit,
                    Some("content_filter") => CloudError::Refused,
                    _ => CloudError::Interrupted,
                }),
                _ => Err(errors::words(response).find_map(errors::named).unwrap_or(CloudError::Unexpected)),
            };
            heard.end.get_or_insert(end);
        }
        _ => {}
    }
    Ok(())
}

fn usage(usage: &Value) -> Option<TokenUsage> {
    let reported = TokenUsage {
        input: usage["input_tokens"].as_i64()?,
        output: usage["output_tokens"].as_i64()?,
        cache_read: usage["input_tokens_details"]["cached_tokens"].as_i64(),
        cache_write: usage["input_tokens_details"]["cache_write_tokens"].as_i64(),
        reasoning: usage["output_tokens_details"]["reasoning_tokens"].as_i64(),
    };
    tallied(reported, &usage["total_tokens"])
}
