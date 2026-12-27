//! Jawaban Bot API dan perintah dibaca sebagai data. Yang tidak dikenal tidak pernah menjadi perintah. AC-20, AC-35.

use cosmus_telegram_bridge::{
    Bot, Command, Event, Misread, Refusal, Sender, answer, read_bot, read_sent, read_updates,
};
use proptest::prelude::*;
use serde_json::{Value, json};

const RINA: i64 = 4_503_599_627_370_495;

fn person(id: i64) -> Value {
    json!({ "id": id, "is_bot": false, "first_name": "Rina", "username": "rina_s" })
}

fn message(text: &str) -> Value {
    json!({
        "message_id": 5, "date": 1_800_000_000, "from": person(RINA),
        "chat": { "id": RINA, "type": "private", "first_name": "Rina" }, "text": text,
    })
}

fn with(mut value: Value, key: &str, change: Value) -> Value {
    value[key] = change;
    value
}

fn event(update: Value) -> Event {
    let mut update = update;
    update["update_id"] = json!(7);
    let mut updates = read_updates(&json!([update])).unwrap();
    assert_eq!((updates.len(), updates[0].id), (1, 7));
    updates.remove(0).event
}

#[test]
fn a_private_text_message_is_read_with_its_sender_and_time() {
    let Event::Message { from, text, at_ms, reply_to } = event(json!({ "message": message("/status") }))
    else {
        panic!("bukan pesan");
    };
    assert_eq!(reply_to, None);
    let answer = with(message("besok saja"), "reply_to_message", json!({ "message_id": 41 }));
    let Event::Message { reply_to, .. } = event(json!({ "message": answer })) else { panic!("bukan pesan") };
    assert_eq!(reply_to, Some(41));
    assert_eq!(from, Sender { user_id: RINA, name: "Rina".into(), username: Some("rina_s".into()) });
    assert_eq!((text.as_str(), at_ms), ("/status", 1_800_000_000_000));
}

#[test]
fn only_a_message_typed_by_the_person_in_their_own_chat_counts() {
    let base = || message("/status");
    let refused = [
        ("grup", with(base(), "chat", json!({ "id": RINA, "type": "group" }))),
        ("supergrup", with(base(), "chat", json!({ "id": -100, "type": "supergroup" }))),
        ("chat orang lain", with(base(), "chat", json!({ "id": 9, "type": "private" }))),
        ("tanpa pengirim", with(base(), "from", Value::Null)),
        ("dari bot", with(base(), "from", json!({ "id": RINA, "is_bot": true, "first_name": "B" }))),
        ("terusan", with(base(), "forward_origin", json!({ "type": "hidden_user", "date": 1 }))),
        ("lewat bot lain", with(base(), "via_bot", person(3))),
        ("atas nama channel", with(base(), "sender_chat", json!({ "id": -1, "type": "channel" }))),
        ("pesan bisnis", with(base(), "business_connection_id", json!("b"))),
        ("terjadwal atau otomatis", with(base(), "is_from_offline", json!(true))),
        ("tanpa teks", with(base(), "text", Value::Null)),
        ("ID bukan angka", with(base(), "chat", json!({ "id": "4503", "type": "private" }))),
    ];
    for (why, message) in refused {
        assert_eq!(event(json!({ "message": message })), Event::Other, "{why}");
    }
    for kind in ["edited_message", "channel_post", "business_message", "inline_query", "my_chat_member"] {
        assert_eq!(event(json!({ kind: base() })), Event::Other, "{kind}");
    }
}

#[test]
fn a_button_press_counts_only_from_the_same_private_chat() {
    let press = |message: Value| {
        event(
            json!({ "callback_query": { "id": "99", "from": person(RINA), "message": message, "data": "abc" } }),
        )
    };
    let expected = Event::Press {
        id: "99".into(),
        from: Sender { user_id: RINA, name: "Rina".into(), username: Some("rina_s".into()) },
        data: "abc".into(),
    };
    assert_eq!(press(message("x")), expected);
    // Pesan yang sudah tua hanya membawa chat-nya.
    assert_eq!(
        press(json!({ "chat": { "id": RINA, "type": "private" }, "message_id": 5, "date": 0 })),
        expected
    );
    assert_eq!(
        press(json!({ "chat": { "id": -5, "type": "group" }, "message_id": 5, "date": 0 })),
        Event::Other
    );
    assert_eq!(press(Value::Null), Event::Other);
}

#[test]
fn a_strange_update_is_skipped_without_losing_its_place() {
    let list = json!([
        { "update_id": 12, "poll": { "id": 1 } },
        { "update_id": 11, "message": { "text": ["bukan teks"] } },
        { "update_id": 10, "message": message("/help") },
    ]);
    let updates = read_updates(&list).unwrap();
    assert_eq!(updates.iter().map(|update| update.id).collect::<Vec<_>>(), [10, 11, 12]);
    assert!(matches!(updates[0].event, Event::Message { .. }));
    assert_eq!((&updates[1].event, &updates[2].event), (&Event::Other, &Event::Other));
    // Tanpa nomor yang bisa dibaca, tidak ada yang boleh dianggap sudah diproses.
    for broken in [json!({}), json!([{ "message": message("/help") }]), json!([{ "update_id": -4 }])] {
        assert!(read_updates(&broken).is_none(), "{broken}");
    }
}

#[test]
fn names_cannot_hide_or_reorder_what_the_owner_sees() {
    let odd = json!({ "id": RINA, "is_bot": false, "first_name": "Rina\u{202E}\nadmin", "username": "x y" });
    let Event::Message { from, .. } = event(json!({ "message": with(message("/start a"), "from", odd) }))
    else {
        panic!("bukan pesan");
    };
    assert_eq!((from.name.as_str(), from.username), ("Rina admin", None));
    let long = json!({ "id": RINA, "is_bot": false, "first_name": "a".repeat(500) });
    let Event::Message { from, .. } = event(json!({ "message": with(message("/start a"), "from", long) }))
    else {
        panic!("bukan pesan");
    };
    assert!(from.name.chars().count() <= 64);
}

#[test]
fn every_refusal_has_one_meaning() {
    let refused = |status: u16, body: Value| answer(status, body.to_string().as_bytes()).unwrap_err();
    let error = |code: u16| json!({ "ok": false, "error_code": code, "description": "x" });
    assert_eq!(refused(401, error(401)), Refusal::Token);
    assert_eq!(refused(404, error(404)), Refusal::Token);
    assert_eq!(refused(409, error(409)), Refusal::Conflict);
    assert_eq!(refused(400, error(400)), Refusal::Rejected);
    assert_eq!(refused(403, error(403)), Refusal::Rejected);
    assert_eq!(refused(500, error(500)), Refusal::Broken);
    assert_eq!(refused(302, json!({})), Refusal::Broken);
    // `ok` yang salah tidak menjadi berhasil karena status HTTP-nya.
    assert_eq!(refused(200, error(409)), Refusal::Conflict);
    assert_eq!(refused(200, json!({ "result": [] })), Refusal::Broken);
    let busy = |after: Value| {
        refused(429, json!({ "ok": false, "error_code": 429, "parameters": { "retry_after": after } }))
    };
    assert_eq!(busy(json!(7)), Refusal::Busy { after_s: 7 });
    assert_eq!(busy(json!(9_000_000)), Refusal::Busy { after_s: 3600 });
    assert_eq!(busy(Value::Null), Refusal::Busy { after_s: 30 });
    assert_eq!(answer(200, b"<html>").unwrap_err(), Refusal::Broken);
    assert_eq!(answer(200, br#"{"ok":true,"result":[]}"#).unwrap(), json!([]));
}

#[test]
fn the_bot_and_the_sent_message_must_be_the_expected_ones() {
    let bot = json!({ "id": 123_456, "is_bot": true, "first_name": "COSMUS", "username": "kantor_bot" });
    assert_eq!(read_bot(&bot), Some(Bot { id: 123_456, name: "kantor_bot".into() }));
    assert_eq!(read_bot(&with(bot.clone(), "is_bot", json!(false))), None);
    assert_eq!(read_bot(&with(bot, "username", json!("a b"))), None);

    let sent = json!({ "message_id": 44, "date": 1, "chat": { "id": RINA, "type": "private" } });
    assert_eq!(read_sent(&sent, RINA), Some(44));
    assert_eq!(read_sent(&sent, 9), None);
}

#[test]
fn commands_are_matched_exactly() {
    let parse = |text: &str| Command::parse(text, "kantor_bot");
    assert_eq!(parse("/status"), Ok(Command::Status));
    assert_eq!(parse("/status@kantor_bot"), Ok(Command::Status));
    assert_eq!(parse("/tasks"), Ok(Command::Tasks));
    assert_eq!(parse("/approvals"), Ok(Command::Approvals));
    assert_eq!(parse("/help"), Ok(Command::Help));
    assert_eq!(parse("/start"), Ok(Command::Start(None)));
    assert_eq!(parse("/start ABCD2345"), Ok(Command::Start(Some("ABCD2345".into()))));
    assert_eq!(parse("/run baca-laporan"), Ok(Command::Run("baca-laporan".into())));
    assert_eq!(parse("/cancel 00ABcdef"), Ok(Command::Cancel("00abcdef".into())));

    for text in ["/run", "/run a b", "/run Baca", "/run ../x", "/run a;b", "/run  a"] {
        assert_eq!(parse(text), Err(Misread::RunUsage), "{text}");
    }
    for text in ["/cancel", "/cancel xyz", "/cancel 0123456", "/cancel 012345678"] {
        assert_eq!(parse(text), Err(Misread::CancelUsage), "{text}");
    }
    // Kalimat biasa tidak pernah menjadi perintah, apa pun isinya.
    for text in ["status", "tolong jalankan /run a", "Setujui", "kirim"] {
        assert_eq!(parse(text), Ok(Command::Say(text.into())), "{text}");
    }
    for text in [
        "/Status",
        " /status",
        "/status ",
        "/status sekarang",
        "/help lagi",
        "/tasks semua",
        "/approvals 1",
        "/status\n/run a",
        "/statuss",
        "/status@bot_lain",
        "/setujui",
        "",
        "/",
        "/run\u{202E} a",
    ] {
        assert_eq!(parse(text), Err(Misread::Unknown), "{text:?}");
    }
    assert_eq!(parse(&format!("/run {}", "a".repeat(5_000))), Err(Misread::Unknown));
}

proptest! {
    #[test]
    fn no_text_becomes_a_run_without_a_plain_slug(text in ".{0,80}") {
        if let Ok(Command::Run(slug)) = Command::parse(&text, "kantor_bot") {
            prop_assert_eq!(text, format!("/run {slug}"));
            prop_assert!(slug.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'));
        }
    }

    #[test]
    fn no_body_breaks_the_reader(status in 100_u16..600, body in proptest::collection::vec(any::<u8>(), 0..200)) {
        if let Ok(value) = answer(status, &body) {
            let _ = read_updates(&value);
        }
    }
}
