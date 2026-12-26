//! Percakapan dengan runtime GGUF. Jawabannya direkam dari `llama-server b13706`, lalu dipotong pendek.
#![cfg(unix)]

#[path = "../../egress/tests/common/penyedia.rs"]
mod common;

use std::sync::{Arc, atomic::AtomicBool};

use common::{Provider as Fake, Script};
use cosmus_ai_gateway::{Answer, GatewayError, Request, Shape, TokenUsage, local::LocalServer};
use cosmus_domain::work::Template;
use secrecy::SecretString;
use serde_json::{Value, json};

const CHAT: &str = "/v1/chat/completions";
const COUNT: &str = "/v1/chat/completions/input_tokens";
const STREAM: &str = include_str!("fixture/llama_server.sse");

fn request() -> Request {
    Request {
        template: Template::Brief,
        system: "Anda Raka.".into(),
        prompt: "Harga Rp18.000".into(),
        max_output_tokens: 600,
        shape: None,
    }
}

fn stage() -> (tempfile::TempDir, LocalServer, Fake) {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("r.sock");
    let server = LocalServer::at(&socket, &SecretString::from("kunci-uji")).unwrap();
    let fake = Fake::on_socket(&socket, Arc::new(AtomicBool::new(true)));
    (dir, server, fake)
}

async fn answer(stream: &str) -> Answer {
    let (_dir, server, fake) = stage();
    fake.route(CHAT, Script::stream(&[stream]));
    server.answer(&request()).await
}

#[tokio::test]
async fn the_runtime_answers_with_its_own_count() {
    let (_dir, server, fake) = stage();
    // Potongan sekecil ini memutus baris dan karakter multibyte di tengah.
    let parts: Vec<String> =
        STREAM.chars().collect::<Vec<_>>().chunks(9).map(|part| part.iter().collect()).collect();
    fake.route(CHAT, Script::stream(&parts.iter().map(String::as_str).collect::<Vec<_>>()));
    let answer = server.answer(&request()).await;
    assert_eq!(answer.text.as_deref(), Ok("Kopi Susu Pagi ☕ buka pukul 07.00."));
    let usage = TokenUsage { cache_read: Some(0), ..TokenUsage::new(41, 16) };
    assert_eq!(answer.usage, Some(usage));

    let seen = &fake.seen()[0];
    let body: Value = serde_json::from_slice(&seen.body).unwrap();
    assert_eq!(body["max_tokens"], 600);
    let expected = json!([{ "role": "system", "content": "Anda Raka." }, { "role": "user", "content": "Harga Rp18.000" }]);
    assert_eq!(body["messages"], expected);
    assert_eq!(seen.headers["authorization"], "Bearer kunci-uji");
}

/// AC-11: token yang sudah terpakai tidak hilang bersama jawabannya.
#[tokio::test]
async fn a_cut_answer_keeps_its_usage() {
    let cut = answer(&STREAM.replace("\"finish_reason\":\"stop\"", "\"finish_reason\":\"length\"")).await;
    assert_eq!(cut.text, Err(GatewayError::OutputLimit));
    assert_eq!(cut.usage.unwrap().output, 16);
}

#[tokio::test]
async fn a_broken_answer_is_never_a_result() {
    let head = STREAM.split_once("\n\n").unwrap().0.to_owned() + "\n\n";
    for (what, stream) in [
        ("terputus sebelum penutup", head.as_str()),
        ("bukan JSON", "data: {\n\n"),
        ("kosong", ""),
        ("error di tengah", "data: {\"error\":{\"message\":\"x\",\"type\":\"server_error\"}}\n\n"),
    ] {
        assert_eq!(answer(stream).await, GatewayError::Failed.into(), "{what}");
    }
    let (_dir, server, fake) = stage();
    fake.route(CHAT, Script::json(500, "{}"));
    assert_eq!(server.answer(&request()).await, GatewayError::Failed.into());
}

/// Runtime lokal selalu memaksakan bentuknya, karena COSMUS sendiri yang menyediakan versinya.
#[tokio::test]
async fn the_runtime_is_told_the_shape_of_the_answer() {
    let (_dir, server, fake) = stage();
    fake.route(CHAT, Script::stream(&[STREAM]));
    fake.route(COUNT, Script::json(200, r#"{"input_tokens":32}"#));
    let schema = json!({ "type": "object" });
    let shaped = Request { shape: Some(Shape { name: "langkah", schema: schema.clone() }), ..request() };
    server.answer(&shaped).await.text.unwrap();
    server.count(&shaped).await.unwrap();
    server.answer(&request()).await.text.unwrap();
    let shapes: Vec<_> = fake
        .seen()
        .iter()
        .map(|seen| serde_json::from_slice::<Value>(&seen.body).unwrap()["response_format"].clone())
        .collect();
    assert_eq!(shapes, [json!({ "type": "json_schema", "schema": schema }), Value::Null, Value::Null]);
}

#[tokio::test]
async fn tokens_are_counted_before_anything_runs() {
    let (_dir, server, fake) = stage();
    fake.route(COUNT, Script::json(200, r#"{"input_tokens":32,"object":"response.input_tokens"}"#));
    assert_eq!(server.count(&request()).await, Ok(32));
    assert!(fake.seen().iter().all(|seen| seen.target != CHAT));
    for bad in [Script::json(400, "{}"), Script::json(200, "{}"), Script::json(200, &"x".repeat(300_000))] {
        fake.route(COUNT, bad);
        assert_eq!(server.count(&request()).await, Err(GatewayError::Failed));
    }
}

#[tokio::test]
async fn readiness_and_context_come_from_the_runtime() {
    let (_dir, server, fake) = stage();
    assert!(!server.is_ready().await, "belum menjawab");
    fake.route("/health", Script::json(503, r#"{"error":{"message":"Loading model"}}"#));
    assert!(!server.is_ready().await, "masih memuat");
    fake.route("/health", Script::json(200, r#"{"status":"ok"}"#));
    assert!(server.is_ready().await);
    fake.route("/props", Script::json(200, r#"{"default_generation_settings":{"n_ctx":8192}}"#));
    assert_eq!(server.context().await, Ok(8_192));
}
