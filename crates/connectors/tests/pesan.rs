//! Pesan server connector: yang dibaca, yang dibersihkan, dan yang ditolak. T146, T152.

use cosmus_connectors::{
    ArgumentError, WireError, check_arguments, discovered, heard, initialized, is_modern_refusal, listed,
    outline, result,
};
use proptest::prelude::*;
use serde_json::{Value, json};

fn refused(code: i64) -> Vec<u8> {
    json!({ "jsonrpc": "2.0", "id": 1, "error": { "code": code, "message": "salah\u{202e} \n bentuk" } })
        .to_string()
        .into_bytes()
}

#[test]
fn only_a_whole_message_is_read() {
    let body = |value: Value| value.to_string().into_bytes();
    assert_eq!(
        result(&body(json!({ "jsonrpc": "2.0", "id": 1, "result": { "a": 1 } }))),
        Ok(json!({ "a": 1 }))
    );
    for bad in [
        json!({ "jsonrpc": "1.0", "id": 1, "result": {} }),
        json!({ "jsonrpc": "2.0", "id": 1 }),
        json!({ "jsonrpc": "2.0", "id": 1, "result": [] }),
        json!([]),
    ] {
        assert_eq!(result(&body(bad.clone())), Err(WireError::Unreadable), "{bad}");
    }
    assert_eq!(result(b"<html>"), Err(WireError::Unreadable));
    let why = result(&refused(-32_602)).unwrap_err();
    assert_eq!(why, WireError::Refused { code: -32_602, message: "salah bentuk".into() });
}

/// Hanya penolakan milik versi baru yang membuktikan servernya memakai versi itu.
#[test]
fn the_version_is_settled_from_the_answer() {
    assert!(is_modern_refusal(&refused(-32_022)));
    for older in [-32_601, -32_602, -32_000] {
        assert!(!is_modern_refusal(&refused(older)));
    }
    assert!(!is_modern_refusal(b""));
    assert_eq!(discovered(&json!({ "supportedVersions": ["2026-07-28", "2099-01-01"] })), Ok(()));
    assert_eq!(discovered(&json!({ "supportedVersions": ["2099-01-01"] })), Err(WireError::Version));
    assert_eq!(initialized(&json!({ "protocolVersion": "2025-06-18" })), Ok("2025-06-18"));
    assert_eq!(initialized(&json!({ "protocolVersion": "2024-11-05" })), Err(WireError::Version));
    assert_eq!(initialized(&json!({})), Err(WireError::Unreadable));
}

/// Alat yang bentuknya tidak bisa diperiksa tidak ditawarkan, dan tulisan tersembunyi di keterangannya dibuang.
#[test]
fn tools_are_cleaned_before_anyone_sees_them() {
    let schema = json!({ "type": "object", "properties": {} });
    let deep = (0..14).fold(json!({}), |inside, _| json!({ "properties": inside }));
    let page = json!({ "nextCursor": "dua", "tools": [
        { "name": "cari", "title": "Cari\ncatatan", "description": "Mencari.\u{200b}\u{e0041} Selesai", "inputSchema": schema,
          "annotations": { "readOnlyHint": true, "destructiveHint": false } },
        { "name": "tulis", "inputSchema": schema, "annotations": { "title": "Tulis" } },
        { "name": "cari", "inputSchema": schema },
        { "name": "dengan spasi", "inputSchema": schema },
        { "name": "", "inputSchema": schema },
        { "name": "daftar", "inputSchema": { "type": "array" } },
        { "name": "tajuk", "inputSchema": { "type": "object", "properties": { "w": { "x-mcp-header": "Region" } } } },
        { "name": "dalam", "inputSchema": deep },
        { "name": "besar", "inputSchema": { "type": "object", "description": "x".repeat(40_000) } },
        { "name": "tanpa_bentuk" },
    ] });
    let page = listed(&page).unwrap();
    let names: Vec<_> = page.tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!((names, page.left_out, page.next.as_deref()), (vec!["cari", "tulis"], 8, Some("dua")));
    let [find, write] = page.tools.as_slice() else { unreachable!() };
    assert_eq!((find.title.as_deref(), find.about.as_str()), (Some("Cari catatan"), "Mencari. Selesai"));
    assert!(find.claims_to_read && !write.claims_to_read);
    assert_eq!(write.title.as_deref(), Some("Tulis"));
    assert_eq!(listed(&json!({ "tools": "banyak" })), Err(WireError::Unreadable));
}

#[test]
fn an_answer_is_text_with_a_limit() {
    let read = |value: Value| heard(&value).unwrap();
    let parts = read(json!({ "content": [
        { "type": "text", "text": "Satu\u{0007}" }, { "type": "image", "data": "AAAA", "mimeType": "image/png" },
        { "type": "resource", "resource": { "uri": "x://1", "text": "Dua" } },
    ] }));
    assert_eq!((parts.text.as_str(), parts.is_partial, parts.is_error), ("Satu\nDua", true, false));
    let data = read(json!({ "content": [], "structuredContent": { "total": 3 }, "isError": true }));
    assert_eq!((data.text.as_str(), data.is_error), (r#"{"total":3}"#, true));
    let long = read(json!({ "content": [{ "type": "text", "text": "é".repeat(30_000) }] }));
    assert_eq!((long.text.chars().count(), long.is_partial), (20_000, true));
    assert_eq!(heard(&json!({ "resultType": "input_required" })), Err(WireError::NeedsInput));
    assert_eq!(heard(&json!({ "content": {} })), Err(WireError::Unreadable));
    assert!(!format!("{parts:?}").contains("Dua"));
}

fn schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "q": { "type": "string", "description": "Kata yang\ndicari" },
            "jumlah": { "type": ["integer", "null"] },
            "urut": { "enum": ["baru", "lama"] },
            "saring": { "$ref": "#/$defs/saring" },
            "id": { "anyOf": [{ "type": "string" }, { "type": "integer" }] },
            "tag": { "type": "array", "items": { "type": "string" } },
        },
        "required": ["q"],
        "additionalProperties": false,
        "$defs": { "saring": {
            "type": "object", "properties": { "sejak": { "type": "string" } }, "required": ["sejak"],
        } },
    })
}

#[test]
fn arguments_follow_the_shape_the_tool_asked_for() {
    let check = |arguments: Value| check_arguments(&schema(), &arguments);
    for good in [
        json!({ "q": "a" }),
        json!({ "q": "a", "jumlah": 3, "urut": "baru", "id": 7, "tag": ["x"], "saring": { "sejak": "kemarin" } }),
        json!({ "q": "a", "jumlah": null, "id": "7" }),
    ] {
        assert_eq!(check(good.clone()), Ok(()), "{good}");
    }
    let wrong = |at: &str| Err(ArgumentError::Wrong(at.into()));
    assert_eq!(check(json!({})), Err(ArgumentError::Missing("q".into())));
    assert_eq!(check(json!({ "q": "a", "lain": 1 })), Err(ArgumentError::Unknown("lain".into())));
    assert_eq!(check(json!({ "q": 1 })), wrong("q"));
    assert_eq!(check(json!({ "q": "a", "jumlah": 1.5 })), wrong("jumlah"));
    assert_eq!(check(json!({ "q": "a", "urut": "acak" })), wrong("urut"));
    assert_eq!(check(json!({ "q": "a", "id": true })), wrong("id"));
    assert_eq!(check(json!({ "q": "a", "tag": [1] })), wrong("tag"));
    assert_eq!(check(json!({ "q": "a", "saring": {} })), Err(ArgumentError::Missing("saring.sejak".into())));
    assert_eq!(check(json!(["q"])), Err(ArgumentError::NotAnObject));
    assert_eq!(check(json!({ "q": "x".repeat(16_000) })), Err(ArgumentError::TooLong));
}

/// Skema yang merujuk dirinya sendiri tidak membuatnya berputar.
#[test]
fn a_shape_that_points_at_itself_ends() {
    let looped = json!({ "type": "object", "properties": { "a": { "$ref": "#/properties/a" } } });
    assert_eq!(check_arguments(&looped, &json!({ "a": 1 })), Ok(()));
    assert!(outline(&looped, 200).starts_with("a: "));
}

#[test]
fn the_outline_fits_a_small_model() {
    let text = outline(&schema(), 1_000);
    for part in [
        "q: teks, wajib (Kata yang dicari)",
        "jumlah: bilangan bulat atau null",
        r#"salah satu dari "baru" "lama""#,
        "saring.sejak: teks, wajib",
    ] {
        assert!(text.contains(part), "{part} tidak ada di {text}");
    }
    assert_eq!(outline(&schema(), 20).chars().count(), 21);
    assert_eq!(outline(&json!({ "type": "object" }), 100), "tanpa isian");
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 128, ..ProptestConfig::default() })]

    /// Apa pun yang dikirim servernya, tidak ada yang membuat COSMUS berhenti.
    #[test]
    fn nothing_from_a_server_breaks_the_reader(body in ".{0,400}", bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        let _ = result(body.as_bytes());
        let _ = result(&bytes);
        let value = serde_json::from_str::<Value>(&body).unwrap_or(json!({ "tools": [body], "content": [body] }));
        let _ = (listed(&value), heard(&value), discovered(&value), initialized(&value));
    }
}
