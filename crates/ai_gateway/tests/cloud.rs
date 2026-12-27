//! Lima adapter provider terhadap jawaban simulasi. Tidak ada tes di sini yang menghubungi provider sungguhan.
//! AC-06, AC-07.

#[path = "../../egress/tests/common/penyedia.rs"]
mod common;

use std::time::Duration;

use common::{Provider as Fake, Script};
use cosmus_ai_gateway::{
    Request, Shape, TokenUsage,
    cloud::{self, CloudError, Connection, Report},
};
use cosmus_approval::{EgressGates, EgressScope, authorize_egress};
use cosmus_domain::{
    address::BaseUrl,
    work::{Provider, Region, Template},
};
use cosmus_egress::{Limits, ProviderEgress};
use secrecy::SecretString;
use serde_json::{Value, json};

const LIMITS: Limits =
    Limits { connect: Duration::from_millis(500), total: Duration::from_secs(5), body: 1024 * 1024 };
const TEXT: &str = "Brief: Kopi Susu Pagi, Rp18.000 ☕, buka 07.00.";
const USAGE: TokenUsage =
    TokenUsage { input: 420, output: 210, cache_read: Some(100), cache_write: Some(20), reasoning: Some(64) };

fn connection(provider: Provider) -> Connection {
    let region = (provider == Provider::QwenCloud).then_some(Region::Singapore);
    let base =
        (provider == Provider::Compatible).then(|| BaseUrl::parse("https://ai.contoh.com/api/v1").unwrap());
    Connection { provider, region, base, model_ref: "model-uji".into() }
}

fn fixture(provider: Provider) -> &'static str {
    match provider {
        Provider::OpenAi => include_str!("fixture/openai.sse"),
        Provider::Anthropic => include_str!("fixture/anthropic.sse"),
        Provider::Gemini => include_str!("fixture/gemini.sse"),
        Provider::DeepSeek => include_str!("fixture/deepseek.sse"),
        Provider::QwenCloud => include_str!("fixture/qwen_cloud.sse"),
        Provider::Compatible => include_str!("fixture/compatible.sse"),
    }
}

fn request() -> Request {
    Request {
        template: Template::Brief,
        system: "Anda Raka.".into(),
        prompt: "Harga Rp18.000".into(),
        max_output_tokens: 600,
        shape: None,
    }
}

async fn ask(provider: Provider, script: Script) -> (Report, Fake) {
    send(&connection(provider), &request(), script).await
}

/// Isi yang benar-benar tiba di provider.
async fn posted(connection: &Connection, request: &Request) -> Value {
    let (_, fake) = send(connection, request, Script::json(500, "{}")).await;
    serde_json::from_slice(&fake.seen()[0].body).unwrap()
}

async fn send(connection: &Connection, request: &Request, script: Script) -> (Report, Fake) {
    let fake = Fake::answering([script]);
    let egress = ProviderEgress::reaching(fake.base(), false, LIMITS).unwrap();
    let parcel = cloud::parcel(connection, request).unwrap();
    let open = |_: &EgressScope| Ok(());
    let scope = EgressScope { run_id: "run-1".into(), digest: parcel.digest() };
    let permit = authorize_egress(&EgressGates { session: &open, dispatch: &open }, scope).unwrap();
    let report = cloud::ask(&egress, permit, connection, &parcel, &SecretString::from("kunci-uji")).await;
    (report, fake)
}

async fn answer(provider: Provider, stream: &str) -> Report {
    ask(provider, Script::stream(&[stream])).await.0
}

/// Isi `fixture` tanpa peristiwa yang memuat `mark`.
fn without(provider: Provider, mark: &str) -> String {
    let events = fixture(provider).replace("\r\n", "\n");
    assert!(events.contains(mark), "{provider:?} tidak memuat {mark}");
    events.split_inclusive("\n\n").filter(|event| !event.contains(mark)).collect()
}

#[tokio::test]
async fn each_provider_answers_and_reports_the_same_total() {
    for provider in Provider::ALL {
        // Potongan sekecil ini memutus baris dan karakter multibyte di tengah.
        let bytes: Vec<char> = fixture(*provider).chars().collect();
        let parts: Vec<String> = bytes.chunks(7).map(|part| part.iter().collect()).collect();
        let parts: Vec<&str> = parts.iter().map(String::as_str).collect();
        let (report, _) = ask(*provider, Script::stream(&parts)).await;
        assert_eq!(report.result.as_deref(), Ok(TEXT), "{provider:?}");
        let usage = report.usage.unwrap();
        // Hanya OpenAI dan Anthropic yang melaporkan penulisan cache, dan Anthropic tidak merinci penalaran.
        let cache_write = matches!(provider, Provider::OpenAi | Provider::Anthropic).then_some(20);
        let reasoning = (*provider != Provider::Anthropic).then_some(64);
        assert_eq!(usage, TokenUsage { cache_write, reasoning, ..USAGE }, "{provider:?}");
        assert_eq!(usage.input + usage.output, 630);
        assert!(report.response_id.unwrap().contains("uji"), "{provider:?}");
    }
}

#[tokio::test]
async fn each_request_has_the_documented_shape_and_hides_the_key() {
    for provider in Provider::ALL {
        let (_, fake) = ask(*provider, Script::stream(&[fixture(*provider)])).await;
        let seen = &fake.seen()[0];
        let body: Value = serde_json::from_slice(&seen.body).unwrap();
        let chat = json!([{ "role": "system", "content": "Anda Raka." }, { "role": "user", "content": "Harga Rp18.000" }]);
        let (target, header, value, expected) = match provider {
            Provider::OpenAi => (
                "/v1/responses",
                "authorization",
                "Bearer kunci-uji",
                json!({ "model": "model-uji", "instructions": "Anda Raka.", "input": "Harga Rp18.000",
                    "max_output_tokens": 600, "stream": true, "store": false }),
            ),
            Provider::Anthropic => (
                "/v1/messages",
                "x-api-key",
                "kunci-uji",
                json!({ "model": "model-uji", "system": "Anda Raka.", "max_tokens": 600, "stream": true,
                    "messages": [{ "role": "user", "content": "Harga Rp18.000" }] }),
            ),
            Provider::Gemini => (
                "/v1beta/models/model-uji:streamGenerateContent?alt=sse",
                "x-goog-api-key",
                "kunci-uji",
                json!({ "systemInstruction": { "parts": [{ "text": "Anda Raka." }] },
                    "contents": [{ "role": "user", "parts": [{ "text": "Harga Rp18.000" }] }],
                    "generationConfig": { "maxOutputTokens": 600 } }),
            ),
            Provider::DeepSeek => (
                "/chat/completions",
                "authorization",
                "Bearer kunci-uji",
                json!({ "model": "model-uji", "messages": chat, "max_tokens": 600, "stream": true,
                    "stream_options": { "include_usage": true } }),
            ),
            Provider::QwenCloud => (
                "/compatible-mode/v1/chat/completions",
                "authorization",
                "Bearer kunci-uji",
                json!({ "model": "model-uji", "messages": chat, "max_completion_tokens": 600, "stream": true,
                    "stream_options": { "include_usage": true } }),
            ),
            Provider::Compatible => (
                "/api/v1/chat/completions",
                "authorization",
                "Bearer kunci-uji",
                json!({ "model": "model-uji", "messages": chat, "max_tokens": 600, "stream": true,
                    "stream_options": { "include_usage": true } }),
            ),
        };
        assert_eq!((seen.target.as_str(), &body), (target, &expected), "{provider:?}");
        assert_eq!(seen.headers[header], value, "{provider:?}");
        let version = seen.headers.get("anthropic-version").map(String::as_str);
        assert_eq!(version, (*provider == Provider::Anthropic).then_some("2026-10-21"));
        assert!(!seen.target.contains("kunci") && !seen.text().contains("kunci"));
    }
}

/// Skema hanya dikirim ke provider yang mendokumentasikannya untuk semua modelnya. Selebihnya diperiksa COSMUS sendiri.
#[tokio::test]
async fn a_shape_is_enforced_where_the_provider_documents_it() {
    let schema = json!({ "type": "object", "properties": {}, "required": [], "additionalProperties": false });
    let shaped = Request { shape: Some(Shape { name: "langkah", schema: schema.clone() }), ..request() };
    for provider in Provider::ALL {
        let mut expected = posted(&connection(*provider), &request()).await;
        match provider {
            Provider::OpenAi => {
                expected["text"] = json!({ "format": {
                    "type": "json_schema", "name": "langkah", "strict": true, "schema": schema } });
            }
            Provider::Anthropic => {
                expected["output_config"] = json!({ "format": { "type": "json_schema", "schema": schema } });
            }
            Provider::Gemini => {
                expected["generationConfig"]["responseMimeType"] = "application/json".into();
                expected["generationConfig"]["responseJsonSchema"] = schema.clone();
            }
            Provider::DeepSeek => expected["response_format"] = json!({ "type": "json_object" }),
            Provider::QwenCloud | Provider::Compatible => {}
        }
        assert_eq!(posted(&connection(*provider), &shaped).await, expected, "{provider:?}");
    }
}

/// Model OpenAI yang berpikir menolak nama lama batas keluaran, juga lewat layanan perantara.
#[tokio::test]
async fn a_compatible_service_gets_the_limit_its_model_understands() {
    for (model, limit) in [
        ("gpt-4o", "max_tokens"),
        ("openai/gpt-4.1-mini", "max_tokens"),
        ("gpt-oss-120b", "max_tokens"),
        ("olmo-3", "max_tokens"),
        ("qwen3-32b", "max_tokens"),
        ("gpt-5.6", "max_completion_tokens"),
        ("openai/gpt-5-mini", "max_completion_tokens"),
        ("gpt-10", "max_completion_tokens"),
        ("o3", "max_completion_tokens"),
        ("openai/o4-mini", "max_completion_tokens"),
    ] {
        let connection = Connection { model_ref: model.into(), ..connection(Provider::Compatible) };
        let body = posted(&connection, &request()).await;
        let sent = ["max_tokens", "max_completion_tokens"].map(|name| body[name] == 600);
        assert_eq!(sent, [limit == "max_tokens", limit != "max_tokens"], "{model}");
    }
}

/// Pemakaian yang tidak dilaporkan tetap kosong, sedangkan jawabannya tetap dipakai.
#[tokio::test]
async fn a_missing_or_inconsistent_report_is_never_guessed() {
    for provider in Provider::ALL {
        let original = fixture(*provider);
        let missing = match provider {
            Provider::Gemini => original.replace("usageMetadata", "tidakAda"),
            Provider::Anthropic => original.replace("\"usage\":{\"output_tokens\":210}", "\"lain\":1"),
            _ => original.replace("\"usage\"", "\"tidakAda\""),
        };
        assert_ne!(missing, original);
        let report = answer(*provider, &missing).await;
        assert_eq!((report.result.as_deref(), report.usage), (Ok(TEXT), None), "{provider:?}");
        if *provider != Provider::Anthropic {
            let odd = original.replace(":630", ":631");
            assert_ne!(odd, original);
            assert_eq!(answer(*provider, &odd).await.usage, None, "{provider:?}");
        }
    }
}

#[tokio::test]
async fn an_answer_that_stops_halfway_is_not_a_result() {
    for (provider, ending) in [
        (Provider::OpenAi, "response.completed"),
        (Provider::Anthropic, "stop_reason\":\"end_turn"),
        (Provider::Gemini, "finishReason"),
        (Provider::DeepSeek, "finish_reason\":\"stop"),
        (Provider::QwenCloud, "finish_reason\":\"stop"),
        (Provider::Compatible, "finish_reason\":\"stop"),
    ] {
        let half = without(provider, ending);
        let report = answer(provider, &half).await;
        assert_eq!(report.result, Err(CloudError::Interrupted), "{provider:?}");
        if !matches!(provider, Provider::QwenCloud | Provider::Compatible) {
            assert_eq!(report.usage, None, "{provider:?}: angka sementara bukan laporan akhir");
        }
        let cut = ask(provider, Script::stream(&[&half]).cut()).await.0;
        assert_eq!((cut.result, cut.usage.is_some()), (Err(CloudError::Interrupted), report.usage.is_some()));
        let kept = cut.partial.expect("yang sudah diterima tidak dibuang");
        assert!(TEXT.starts_with(&kept), "{provider:?}: {kept}");
    }
}

/// Alasan berhenti yang belum dikenal bukan jawaban yang lengkap, dan teksnya tidak hilang.
#[tokio::test]
async fn an_unknown_ending_keeps_the_text_as_a_partial() {
    let odd = fixture(Provider::Compatible).replace("\"stop\"", "\"alasan_baru\"");
    let report = answer(Provider::Compatible, &odd).await;
    assert_eq!((report.result, report.partial.as_deref()), (Err(CloudError::Unexpected), Some(TEXT)));
}

/// ID yang kosong akan bentrok dengan jawaban lain yang juga tanpa ID, lalu pemakaiannya hilang.
#[tokio::test]
async fn an_empty_response_id_is_no_id() {
    let id = answer(Provider::Compatible, fixture(Provider::Compatible)).await.response_id.unwrap();
    let nameless = fixture(Provider::Compatible).replace(&format!("\"{id}\""), "\"\"");
    let report = answer(Provider::Compatible, &nameless).await;
    assert_eq!((report.result.as_deref(), report.response_id), (Ok(TEXT), None));
}

#[tokio::test]
async fn thoughts_written_into_the_answer_are_not_part_of_it() {
    let said = |text: &str| {
        let delta = serde_json::json!({ "id": "x", "choices": [{ "delta": { "content": text }, "finish_reason": "stop" }] });
        format!("data: {delta}\n\ndata: [DONE]\n\n")
    };
    let report = answer(Provider::Compatible, &said("<think>\nragu\n</think>\n\nKopi <think> pagi")).await;
    assert_eq!(report.result.as_deref(), Ok("Kopi <think> pagi"));
    let report = answer(Provider::Compatible, &said("<think>belum selesai")).await;
    assert_eq!((report.result, report.partial), (Err(CloudError::Unexpected), None));
}

/// Misalnya model yang menghabiskan batasnya untuk berpikir. Pemakaiannya tetap tercatat.
#[tokio::test]
async fn an_answer_without_text_is_not_a_result() {
    let quiet = fixture(Provider::DeepSeek).replace("\"content\":", "\"reasoning_content\":");
    let report = answer(Provider::DeepSeek, &quiet).await;
    assert_eq!((report.result, report.usage.is_some()), (Err(CloudError::Unexpected), true));
}

#[tokio::test]
async fn a_cut_off_or_refused_answer_keeps_its_usage() {
    let incomplete = |reason: &str| {
        fixture(Provider::OpenAi).replace("response.completed", "response.incomplete").replace(
            "\"status\":\"completed\"",
            &format!("\"status\":\"incomplete\",\"incomplete_details\":{{\"reason\":\"{reason}\"}}"),
        )
    };
    let swap = |provider, old: &str, new: &str| {
        let changed = fixture(provider).replace(old, new);
        assert_ne!(changed, fixture(provider));
        changed
    };
    let (long, no) = (CloudError::OutputLimit, CloudError::Refused);
    for (provider, stream, expected) in [
        (Provider::OpenAi, incomplete("max_output_tokens"), long),
        (Provider::OpenAi, incomplete("content_filter"), no),
        (Provider::OpenAi, swap(Provider::OpenAi, "output_text.delta", "refusal.delta"), no),
        (Provider::Anthropic, swap(Provider::Anthropic, "end_turn", "max_tokens"), long),
        (Provider::Anthropic, swap(Provider::Anthropic, "end_turn", "model_context_window_exceeded"), long),
        (Provider::Anthropic, swap(Provider::Anthropic, "end_turn", "refusal"), no),
        (Provider::Gemini, swap(Provider::Gemini, "STOP", "MAX_TOKENS"), long),
        (Provider::Gemini, swap(Provider::Gemini, "STOP", "SAFETY"), no),
        (Provider::Gemini, swap(Provider::Gemini, "STOP", "RECITATION"), no),
        (Provider::DeepSeek, swap(Provider::DeepSeek, "\"stop\"", "\"length\""), long),
        (Provider::DeepSeek, swap(Provider::DeepSeek, "\"stop\"", "\"content_filter\""), no),
        (
            Provider::DeepSeek,
            swap(Provider::DeepSeek, "\"stop\"", "\"insufficient_system_resource\""),
            CloudError::Busy,
        ),
        (Provider::QwenCloud, swap(Provider::QwenCloud, "\"stop\"", "\"length\""), long),
    ] {
        let report = answer(provider, &stream).await;
        assert_eq!(report.result, Err(expected), "{provider:?}");
        assert_eq!(report.usage.map(|usage| usage.input + usage.output), Some(630), "{provider:?}");
        // Yang terpotong disimpan sebagai bagian. Yang ditolak provider tidak.
        if expected == CloudError::OutputLimit {
            assert_eq!(report.partial.as_deref(), Some(TEXT), "{provider:?}");
        } else if expected == CloudError::Refused {
            assert_eq!(report.partial, None, "{provider:?}");
        }
    }
    let blocked = "data: {\"promptFeedback\":{\"blockReason\":\"SAFETY\"},\"usageMetadata\":{\"promptTokenCount\":9,\"totalTokenCount\":9}}\n\n";
    let report = answer(Provider::Gemini, blocked).await;
    assert_eq!((report.result, report.usage.map(|usage| usage.input)), (Err(no), Some(9)));
}

#[tokio::test]
async fn an_error_in_the_middle_of_a_stream_is_named() {
    let overloaded = "event: error\ndata: {\"type\":\"error\",\"error\":{\"type\":\"overloaded_error\",\"message\":\"x\"}}\n\n";
    let failed = |code: &str| {
        format!(
            "data: {{\"type\":\"response.failed\",\"response\":{{\"id\":\"r\",\"error\":{{\"code\":\"{code}\",\"message\":\"x\"}}}}}}\n\n"
        )
    };
    let limited = CloudError::RateLimited { wait_s: None };
    for (provider, tail, expected) in [
        (Provider::Anthropic, overloaded.to_owned(), CloudError::Busy),
        (Provider::Anthropic, overloaded.replace("overloaded_error", "rate_limit_error"), limited),
        (Provider::OpenAi, failed("server_error"), CloudError::Busy),
        (Provider::OpenAi, failed("rate_limit_exceeded"), limited),
        (Provider::OpenAi, failed("credit_balance_exhausted"), CloudError::NoQuota),
        (
            Provider::OpenAi,
            "data: {\"type\":\"error\",\"code\":\"server_error\",\"message\":\"x\"}\n\n".into(),
            CloudError::Busy,
        ),
        (
            Provider::Gemini,
            "data: {\"error\":{\"code\":503,\"status\":\"UNAVAILABLE\"}}\n\n".into(),
            CloudError::Busy,
        ),
        (Provider::DeepSeek, "data: {\"error\":{\"code\":\"rate_limit_exceeded\"}}\n\n".into(), limited),
        (Provider::QwenCloud, "data: bukan json\n\n".into(), CloudError::Unexpected),
    ] {
        assert_eq!(answer(provider, &tail).await.result, Err(expected), "{provider:?} {tail}");
    }
}

#[tokio::test]
async fn a_refused_request_says_what_to_fix() {
    use Provider::{Anthropic, Compatible, DeepSeek, Gemini, OpenAi, QwenCloud};
    let code = |code: &str| format!("{{\"error\":{{\"code\":\"{code}\",\"message\":\"isi rahasia\"}}}}");
    let kind =
        |kind: &str| format!("{{\"type\":\"error\",\"error\":{{\"type\":\"{kind}\"}},\"request_id\":\"r\"}}");
    let google = "{\"error\":{\"code\":400,\"status\":\"INVALID_ARGUMENT\",\"details\":[{\"reason\":\"API_KEY_INVALID\"}]}}";
    let wait = "{\"error\":{\"code\":429,\"status\":\"RESOURCE_EXHAUSTED\",\"details\":[{\"retryDelay\":\"37.2s\"}]}}";
    let limited = |wait_s| CloudError::RateLimited { wait_s };
    for (provider, status, body, expected) in [
        (OpenAi, 401, code("invalid_api_key"), CloudError::Unauthorized),
        (OpenAi, 403, code("unsupported_country_region_territory"), CloudError::Forbidden),
        (OpenAi, 404, code("model_not_found"), CloudError::ModelNotFound),
        (OpenAi, 400, code("context_length_exceeded"), CloudError::InputTooLong),
        (OpenAi, 400, code("invalid_value"), CloudError::Rejected),
        (OpenAi, 429, code("rate_limit_exceeded"), limited(None)),
        (OpenAi, 429, code("credit_balance_exhausted"), CloudError::NoQuota),
        (OpenAi, 429, code("project_spend_limit_exceeded"), CloudError::NoQuota),
        (
            OpenAi,
            429,
            "{\"error\":{\"type\":\"insufficient_quota\",\"code\":null}}".into(),
            CloudError::NoQuota,
        ),
        (OpenAi, 503, "<html>".into(), CloudError::Busy),
        (Anthropic, 401, kind("authentication_error"), CloudError::Unauthorized),
        (Anthropic, 402, kind("billing_error"), CloudError::NoQuota),
        (Anthropic, 403, kind("permission_error"), CloudError::Forbidden),
        (Anthropic, 404, kind("not_found_error"), CloudError::ModelNotFound),
        (Anthropic, 413, kind("request_too_large"), CloudError::InputTooLong),
        (Anthropic, 529, kind("overloaded_error"), CloudError::Busy),
        (Gemini, 400, google.into(), CloudError::Unauthorized),
        (Gemini, 429, wait.into(), limited(Some(38))),
        (Gemini, 404, "{}".into(), CloudError::ModelNotFound),
        (DeepSeek, 402, code("invalid_request_error"), CloudError::NoQuota),
        (DeepSeek, 422, code("invalid_request_error"), CloudError::Rejected),
        (QwenCloud, 401, code("invalid_api_key"), CloudError::Unauthorized),
        (QwenCloud, 400, code("Arrearage"), CloudError::NoQuota),
        (QwenCloud, 400, code("data_inspection_failed"), CloudError::Refused),
        (QwenCloud, 429, code("insufficient_quota"), CloudError::NoQuota),
        (QwenCloud, 429, code("Throttling.RateQuota"), limited(None)),
        (QwenCloud, 302, String::new(), CloudError::Unexpected),
        (Compatible, 401, code("invalid_api_key"), CloudError::Unauthorized),
        (Compatible, 404, code("model_not_found"), CloudError::ModelNotFound),
        (Compatible, 404, "<html>".into(), CloudError::AddressNotFound),
        (Compatible, 405, String::new(), CloudError::AddressNotFound),
        (Compatible, 302, String::new(), CloudError::Unexpected),
    ] {
        let (report, fake) = ask(provider, Script::json(status, &body)).await;
        assert_eq!(
            report,
            Report { result: Err(expected), partial: None, usage: None, response_id: None },
            "{provider:?} {status} {body}"
        );
        assert_eq!(fake.connections(), 1, "tidak pernah diulang sendiri");
        assert!(!format!("{report:?}").contains("rahasia"));
    }
    for (header, expected) in [("12", Some(12)), ("besok", None), ("99999999", Some(86_400))] {
        let script = Script::json(429, &code("slow_down")).header("retry-after", header);
        assert_eq!(ask(OpenAi, script).await.0.result, Err(limited(expected)));
    }
}

#[tokio::test]
async fn a_connection_check_reads_the_model_and_nothing_else() {
    let key = SecretString::from("kunci-uji");
    let list = "{\"object\":\"list\",\"data\":[{\"id\":\"model-uji\"}]}";
    for (provider, target) in [
        (Provider::OpenAi, "/v1/models/model-uji"),
        (Provider::Anthropic, "/v1/models/model-uji"),
        (Provider::Gemini, "/v1beta/models/model-uji"),
        (Provider::DeepSeek, "/models"),
        (Provider::Compatible, "/api/v1/models"),
    ] {
        let fake = Fake::answering([Script::json(200, list)]);
        let egress = ProviderEgress::reaching(fake.base(), false, LIMITS).unwrap();
        assert!(cloud::can_check(provider));
        assert_eq!(cloud::check(&egress, &connection(provider), &key).await, Ok(()), "{provider:?}");
        let seen = &fake.seen()[0];
        assert_eq!((seen.method.as_str(), seen.target.as_str(), seen.body.len()), ("GET", target, 0));
        fake.then(Script::json(401, "{}"));
        assert_eq!(cloud::check(&egress, &connection(provider), &key).await, Err(CloudError::Unauthorized));
    }
    let fake = Fake::answering([Script::json(200, "{\"data\":[{\"id\":\"lain\"}]}")]);
    let egress = ProviderEgress::reaching(fake.base(), false, LIMITS).unwrap();
    for provider in [Provider::DeepSeek, Provider::Compatible] {
        let missing = cloud::check(&egress, &connection(provider), &key).await;
        assert_eq!(missing, Err(CloudError::ModelNotFound));
    }
    fake.then(Script::json(404, "<html>"));
    let lost = cloud::check(&egress, &connection(Provider::Compatible), &key).await;
    assert_eq!(lost, Err(CloudError::AddressNotFound));
    assert!(!cloud::can_check(Provider::QwenCloud), "alamatnya tidak ada di dokumentasi resmi");
}

/// Token selalu berupa satu byte atau lebih, jadi jumlah byte tidak pernah lebih kecil dari jumlah tokennya.
#[test]
fn the_input_ceiling_counts_bytes() {
    let request = Request { system: "é".into(), prompt: "☕a".into(), ..request() };
    assert_eq!(cloud::input_ceiling(&request), 6 + cloud::FRAMING_TOKENS);
    // Bentuk jawaban yang diminta ikut dikirim, jadi ikut dihitung.
    let schema = serde_json::json!({ "type": "object" });
    let bytes = i64::try_from(schema.to_string().len()).unwrap();
    let request = Request { shape: Some(Shape { name: "uji", schema }), ..request };
    assert_eq!(cloud::input_ceiling(&request), 6 + bytes + cloud::FRAMING_TOKENS);
}

#[test]
fn a_connection_that_does_not_fit_its_provider_makes_no_parcel() {
    let bad_region = Connection { region: None, ..connection(Provider::QwenCloud) };
    let bad_model = Connection { model_ref: "../v1/files".into(), ..connection(Provider::Gemini) };
    let no_base = Connection { base: None, ..connection(Provider::Compatible) };
    let stray_base = Connection { provider: Provider::OpenAi, ..connection(Provider::Compatible) };
    for connection in [bad_region, bad_model, no_base, stray_base] {
        assert!(cloud::parcel(&connection, &request()).is_err(), "{connection:?}");
    }
}

/// `pemilik/model` hanya masuk ke isi permintaan, jadi tidak bisa mengubah alamatnya.
#[tokio::test]
async fn an_owner_in_the_model_id_stays_in_the_body() {
    let id = "meta-llama/Llama-3.3-70B-Instruct";
    let owned = |provider| Connection { model_ref: id.into(), ..connection(provider) };
    let digest = |base: &str| {
        let base = Some(BaseUrl::parse(base).unwrap());
        cloud::parcel(&Connection { base, ..owned(Provider::Compatible) }, &request()).unwrap().digest()
    };
    assert_eq!(digest("https://ai.contoh.com/v1/"), digest("https://AI.contoh.com/v1"));
    assert_ne!(digest("https://ai.contoh.com/v1"), digest("https://ai.contoh.com/v2"));
    assert!(cloud::parcel(&owned(Provider::DeepSeek), &request()).is_err());

    let list = format!("{{\"data\":[{{\"id\":\"{id}\"}}]}}");
    let fake = Fake::answering([Script::json(200, &list)]);
    let egress = ProviderEgress::reaching(fake.base(), false, LIMITS).unwrap();
    let key = SecretString::from("kunci-uji");
    assert_eq!(cloud::check(&egress, &owned(Provider::Compatible), &key).await, Ok(()));
    assert_eq!(fake.seen()[0].target, "/api/v1/models");
}
