//! Bentuk pesannya mengikuti spesifikasi MCP 2026-07-28, dan versi sebelumnya untuk agen yang belum beralih.

use cosmus_guest_door::{Answer, Ask, Heard, Server};
use serde_json::{Value, json};

const MODERN: &str = "2026-07-28";

fn ask(server: &mut Server, id: Value, method: &str, params: Value) -> Heard {
    server.hear(&json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }).to_string())
}

/// Permintaan versi baru, lengkap dengan keterangan yang diwajibkannya.
fn modern(server: &mut Server, method: &str, mut params: Value) -> Heard {
    params["_meta"] = json!({
        "io.modelcontextprotocol/protocolVersion": MODERN,
        "io.modelcontextprotocol/clientCapabilities": {},
    });
    ask(server, json!(1), method, params)
}

fn reply(heard: Heard) -> Value {
    match heard {
        Heard::Reply(reply) => reply,
        other => panic!("bukan jawaban: {other:?}"),
    }
}

fn code(heard: Heard) -> i64 {
    reply(heard)["error"]["code"].as_i64().unwrap()
}

fn legacy() -> Server {
    let mut server = Server::default();
    let params =
        json!({ "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": { "name": "uji" } });
    let hello = reply(ask(&mut server, json!("a"), "initialize", params));
    assert_eq!(hello["id"], "a");
    assert_eq!(hello["result"]["protocolVersion"], "2025-06-18");
    assert_eq!(hello["result"]["capabilities"], json!({ "tools": {} }));
    assert_eq!(hello["result"]["serverInfo"]["name"], "cosmus");
    server
}

#[test]
fn a_new_agent_discovers_the_server_and_its_five_tools() {
    let mut server = Server::default();
    let found = reply(modern(&mut server, "server/discover", json!({})));
    assert_eq!(found["result"]["supportedVersions"], json!([MODERN]));
    assert_eq!(found["result"]["resultType"], "complete");
    assert_eq!(found["result"]["capabilities"], json!({ "tools": {} }));

    let list = reply(modern(&mut server, "tools/list", json!({})));
    let names: Vec<_> = list["result"]["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        names,
        ["list_apps", "start_session", "take_steps", "session_status", "session_events", "stop_session"]
    );
    assert_eq!(list["result"]["cacheScope"], "public");
    assert!(list["result"]["ttlMs"].is_u64());
    assert_eq!(list, reply(modern(&mut server, "tools/list", json!({}))), "daftarnya selalu sama");
}

#[test]
fn no_tool_approves_anything() {
    let list = reply(modern(&mut Server::default(), "tools/list", json!({})));
    for tool in list["result"]["tools"].as_array().unwrap() {
        let name = tool["name"].as_str().unwrap();
        for word in ["approve", "allow", "confirm", "setuju", "izin"] {
            assert!(!name.contains(word), "{name}");
        }
        let fields = tool["inputSchema"]["properties"].as_object().unwrap();
        for field in fields.keys() {
            assert!(
                ["app", "goal", "steps", "minutes", "catatan", "langkah", "selesai", "belum_bisa", "after"]
                    .contains(&field.as_str()),
                "{name}.{field}"
            );
        }
    }
}

#[test]
fn an_older_agent_still_works() {
    let mut server = legacy();
    assert_eq!(server.hear(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#), Heard::Nothing);
    assert_eq!(reply(ask(&mut server, json!(2), "ping", json!({})))["result"], json!({}));
    let list = reply(ask(&mut server, json!(3), "tools/list", json!({})));
    assert_eq!(list["result"]["tools"].as_array().unwrap().len(), 6);
    assert!(list["result"].get("resultType").is_none());
    let heard = ask(&mut server, json!(4), "tools/call", json!({ "name": "session_status" }));
    assert_eq!(heard, Heard::Call { id: json!(4), ask: Ask::SessionStatus {} });
    let events = |server: &mut Server, given: Value| {
        ask(server, json!(5), "tools/call", json!({ "name": "session_events", "arguments": given }))
    };
    let from = |after| Heard::Call { id: json!(5), ask: Ask::SessionEvents { after } };
    assert_eq!(events(&mut server, json!({})), from(0));
    assert_eq!(events(&mut server, json!({ "after": 3 })), from(3));
    for bad in [json!({ "after": -1 }), json!({ "after": "3" }), json!({ "run": "x" })] {
        assert_eq!(reply(events(&mut server, bad))["result"]["isError"], true);
    }
    let said = server.said(&json!(4), &Answer { id: 1, text: "halo".into(), is_error: false });
    assert_eq!(said["result"], json!({ "content": [{ "type": "text", "text": "halo" }], "isError": false }));
}

#[test]
fn an_unknown_old_version_gets_the_newest_one_known() {
    let mut server = Server::default();
    let hello = reply(ask(&mut server, json!(1), "initialize", json!({ "protocolVersion": "1999-01-01" })));
    assert_eq!(hello["result"]["protocolVersion"], cosmus_connectors::LEGACY[0]);
}

#[test]
fn a_new_request_must_name_a_known_version_and_its_abilities() {
    let meta = |meta: Value| {
        let mut server = Server::default();
        ask(&mut server, json!(7), "tools/list", json!({ "_meta": meta }))
    };
    assert_eq!(code(meta(json!({}))), -32_602);
    assert_eq!(code(meta(json!({ "io.modelcontextprotocol/protocolVersion": MODERN }))), -32_602);
    let other = reply(meta(json!({
        "io.modelcontextprotocol/protocolVersion": "2030-01-01",
        "io.modelcontextprotocol/clientCapabilities": {},
    })));
    assert_eq!(other["error"]["code"], -32_022);
    assert_eq!(other["error"]["data"], json!({ "supported": [MODERN], "requested": "2030-01-01" }));
}

#[test]
fn a_broken_message_is_answered_without_an_effect() {
    let mut server = legacy();
    assert_eq!(code(server.hear("{")), -32_700);
    assert_eq!(code(server.hear("[]")), -32_600);
    assert_eq!(code(server.hear(r#"{"jsonrpc":"1.0","id":1,"method":"ping"}"#)), -32_600);
    assert_eq!(code(server.hear(r#"{"jsonrpc":"2.0","id":{},"method":"ping"}"#)), -32_600);
    assert_eq!(code(ask(&mut server, json!(1), "resources/list", json!({}))), -32_601);
    assert_eq!(code(ask(&mut server, json!(1), "tools/call", json!({ "name": "approve" }))), -32_602);
}

#[test]
fn a_call_becomes_one_request_from_the_closed_list() {
    let mut server = Server::default();
    let mut call = |name: &str, given: Value| {
        modern(&mut server, "tools/call", json!({ "name": name, "arguments": given }))
    };
    assert_eq!(call("list_apps", json!({})), Heard::Call { id: json!(1), ask: Ask::ListApps {} });
    assert_eq!(
        call("start_session", json!({ "app": "Catatan", "goal": "Tulis daftar", "steps": 5 })),
        Heard::Call {
            id: json!(1),
            ask: Ask::StartSession {
                app: "Catatan".into(),
                goal: "Tulis daftar".into(),
                steps: Some(5),
                minutes: None,
            },
        }
    );
    let turn = json!({ "langkah": [{ "aksi": "tekan", "nomor": 3 }] });
    assert_eq!(call("take_steps", turn.clone()), Heard::Call { id: json!(1), ask: Ask::TakeSteps { turn } });

    // Isian yang tidak dikenal, termasuk yang mengaku sudah disetujui, tidak diteruskan sama sekali.
    for (name, given) in [
        ("start_session", json!({ "app": "Catatan" })),
        ("start_session", json!({ "app": "Catatan", "goal": "x", "approved": true })),
        ("start_session", json!({ "app": "Catatan", "goal": "x", "steps": 900 })),
        ("stop_session", json!({ "turn": {} })),
        ("list_apps", json!([1])),
    ] {
        let refused = reply(call(name, given));
        assert_eq!(refused["result"]["isError"], true, "{name}");
        assert_eq!(refused["result"]["resultType"], "complete");
    }
}

#[test]
fn an_agent_cannot_rename_its_call() {
    let given = json!({ "name": "session_status", "arguments": { "ask": "stop_session" } });
    let heard = modern(&mut Server::default(), "tools/call", given);
    assert_eq!(heard, Heard::Call { id: json!(1), ask: Ask::SessionStatus {} });
}

#[test]
fn a_cancelled_call_is_recognised() {
    let line = r#"{"jsonrpc":"2.0","method":"notifications/cancelled","params":{"requestId":9}}"#;
    assert_eq!(Server::default().hear(line), Heard::Dropped { id: json!(9) });
}
