//! Bagian "Jaringan" di docs/06-security.md untuk Telegram. AC-20, AC-36.

#[path = "common/penyedia.rs"]
mod common;

use std::{
    net::TcpListener,
    time::{Duration, Instant},
};

use common::{Provider as Fake, Script};
use cosmus_approval::{RelayGates, RelayPermit, RelayScope, authorize_relay};
use cosmus_egress::{Ask, BotEgress, BotToken, Button, EgressError, Letter, Limits};
use serde_json::{Value, json};

const LIMITS: Limits =
    Limits { connect: Duration::from_millis(500), total: Duration::from_millis(600), body: 1000 };
const TOKEN: &str = "123456789:AAExampleExampleExampleExampleExa";

fn token() -> BotToken {
    BotToken::parse(TOKEN).unwrap()
}

fn permit(digest: [u8; 32]) -> RelayPermit {
    let open = |_: &RelayScope| Ok(());
    let gates = RelayGates { session: &open, dispatch: &open };
    authorize_relay(&gates, RelayScope { message_id: "p".into(), digest }).unwrap()
}

fn letter(text: &str) -> Letter {
    let buttons =
        vec![Button { label: "Setujui", data: "aaa".into() }, Button { label: "Tolak", data: "bbb".into() }];
    Letter { chat_id: 42, text: text.into(), buttons }
}

fn bot(fake: &Fake) -> BotEgress {
    BotEgress::reaching(fake.base(), false, LIMITS).unwrap()
}

fn poll(wait: Duration) -> Ask<'static> {
    Ask::Updates { after: Some(8), count: 20, wait }
}

#[test]
fn a_token_has_one_shape_and_never_shows_itself() {
    assert_eq!(token().id(), 123_456_789);
    assert!(!format!("{:?}", token()).contains("AAExample"));
    let secret = "A".repeat(35);
    for wrong in [
        String::new(),
        secret.clone(),
        format!(":{secret}"),
        format!("0:{secret}"),
        format!("12a:{secret}"),
        format!("123456789:{}", "A".repeat(10)),
        format!("123456789:{}", "A".repeat(90)),
        format!("123456789:{}/getMe?x=", "A".repeat(30)),
        format!("123456789:{}%2F..", "A".repeat(30)),
        format!("99999999999999999999:{secret}"),
        format!(" {TOKEN}"),
    ] {
        assert!(BotToken::parse(&wrong).is_none(), "{wrong}");
    }
}

#[tokio::test]
async fn each_request_carries_only_what_its_method_needs() {
    let fake = Fake::answering([Script::json(200, r#"{"ok":true,"result":[]}"#)]);
    let bot = bot(&fake);
    bot.ask(&token(), &Ask::Me).await.unwrap();
    bot.ask(&token(), &poll(Duration::from_secs(25))).await.unwrap();
    bot.ask(&token(), &Ask::Updates { after: None, count: 1, wait: Duration::ZERO }).await.unwrap();
    bot.ask(&token(), &Ask::Acknowledge { press_id: "77" }).await.unwrap();
    let letter = letter("Halo");
    let answer = bot.send(permit(letter.digest()), &token(), &letter).await.unwrap();
    assert_eq!((answer.status, answer.body.as_slice()), (200, br#"{"ok":true,"result":[]}"#.as_slice()));

    let seen = fake.seen();
    let sent: Vec<(String, Value)> = seen
        .iter()
        .map(|seen| {
            assert_eq!(seen.method, "POST");
            assert_eq!(seen.headers["content-type"], "application/json");
            let method = seen.target.strip_prefix(&format!("/bot{TOKEN}/")).unwrap().to_owned();
            (method, serde_json::from_slice(&seen.body).unwrap())
        })
        .collect();
    let kinds = json!(["message", "callback_query"]);
    assert_eq!(sent[0], ("getMe".into(), json!({})));
    assert_eq!(
        sent[1],
        ("getUpdates".into(), json!({ "offset": 8, "limit": 20, "timeout": 25, "allowed_updates": kinds }))
    );
    assert_eq!(sent[2], ("getUpdates".into(), json!({ "limit": 1, "timeout": 0, "allowed_updates": kinds })));
    assert_eq!(sent[3], ("answerCallbackQuery".into(), json!({ "callback_query_id": "77" })));
    assert_eq!(
        sent[4],
        (
            "sendMessage".into(),
            json!({
                "chat_id": 42, "text": "Halo", "link_preview_options": { "is_disabled": true },
                "reply_markup": { "inline_keyboard": [[
                    { "text": "Setujui", "callback_data": "aaa" }, { "text": "Tolak", "callback_data": "bbb" }
                ]] },
            })
        )
    );
}

#[tokio::test]
async fn a_message_without_buttons_has_no_keyboard_and_no_format() {
    let fake = Fake::answering([Script::json(200, "{}")]);
    let letter = Letter { chat_id: 1, text: "<b>*Halo*</b>".into(), buttons: Vec::new() };
    bot(&fake).send(permit(letter.digest()), &token(), &letter).await.unwrap();
    let body: Value = serde_json::from_slice(&fake.seen()[0].body).unwrap();
    assert_eq!(body["text"], "<b>*Halo*</b>");
    assert!(body.get("parse_mode").is_none() && body.get("reply_markup").is_none());
}

#[tokio::test]
async fn a_message_that_differs_from_its_permit_never_leaves() {
    let fake = Fake::answering([Script::json(200, "{}")]);
    let base = letter("Halo");
    let digest = base.digest();
    let other_chat = Letter { chat_id: 43, ..letter("Halo") };
    let mut other_button = letter("Halo");
    other_button.buttons[0].data = "ccc".into();
    let mut other_label = letter("Halo");
    other_label.buttons[0].label = "Lanjut";
    let mut swapped = letter("Halo");
    swapped.buttons.reverse();
    for changed in [letter("Halo!"), other_chat, other_button, other_label, swapped] {
        assert_ne!(changed.digest(), digest);
        let sent = bot(&fake).send(permit(digest), &token(), &changed).await;
        assert_eq!(sent.unwrap_err(), EgressError::NotApproved);
    }
    assert_eq!(fake.connections(), 0);
    assert!(!format!("{base:?}").contains("Halo"));
}

#[tokio::test]
async fn offline_opens_no_connection() {
    let fake = Fake::answering([Script::json(200, "{}")]);
    let bot = BotEgress::reaching(fake.base(), true, LIMITS).unwrap();
    let letter = letter("Halo");
    assert_eq!(bot.ask(&token(), &Ask::Me).await.unwrap_err(), EgressError::Offline);
    assert_eq!(bot.send(permit(letter.digest()), &token(), &letter).await.unwrap_err(), EgressError::Offline);
    assert_eq!(fake.connections(), 0);
}

#[tokio::test]
async fn a_redirect_is_an_answer_not_a_way() {
    let other = Fake::answering([Script::json(200, "{}")]);
    let to = format!("{}curi", other.base());
    let fake = Fake::answering([Script::json(302, "").header("location", &to)]);
    assert_eq!(bot(&fake).ask(&token(), &Ask::Me).await.unwrap().status, 302);
    assert_eq!(other.connections(), 0);
}

#[tokio::test]
async fn a_large_or_slow_or_cut_answer_is_given_up() {
    let large = Fake::answering([Script::json(200, &"x".repeat(1001))]);
    assert_eq!(bot(&large).ask(&token(), &Ask::Me).await.unwrap_err(), EgressError::TooLarge);

    let slow = Fake::answering([Script::stream(&["{", "}"]).slow(Duration::from_secs(5))]);
    let since = Instant::now();
    assert_eq!(bot(&slow).ask(&token(), &Ask::Me).await.unwrap_err(), EgressError::TimedOut);
    assert!(since.elapsed() < Duration::from_secs(3));

    let cut = Fake::answering([Script::json(200, "{").cut()]);
    assert_eq!(bot(&cut).ask(&token(), &Ask::Me).await.unwrap_err(), EgressError::Uncertain);
}

/// Long poll memang lama, jadi waktu tunggunya ditambahkan ke batasnya.
#[tokio::test]
async fn a_long_poll_waits_as_long_as_it_asked() {
    let fake = Fake::answering([Script::stream(&["{", "}"]).slow(Duration::from_millis(500))]);
    let answer = bot(&fake).ask(&token(), &poll(Duration::from_secs(2))).await.unwrap();
    assert_eq!(answer.body, b"{}");
}

#[tokio::test]
async fn an_error_never_names_the_address_it_tried() {
    let port = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let base = url::Url::parse(&format!("http://127.0.0.1:{port}")).unwrap();
    let bot = BotEgress::reaching(base, false, LIMITS).unwrap();
    let error = bot.ask(&token(), &Ask::Me).await.unwrap_err();
    assert_eq!(error, EgressError::NotSent);
    let shown = format!("{error} {error:?}");
    assert!(!shown.contains("AAExample") && !shown.contains("127.0.0.1"), "{shown}");
}

#[tokio::test]
async fn the_only_address_is_telegram_on_the_public_internet() {
    assert_eq!(cosmus_egress::BOT_HOST, "https://api.telegram.org");
    let local = BotEgress::resolving(vec!["127.0.0.1:443".parse().unwrap()], LIMITS).unwrap();
    assert_eq!(local.ask(&token(), &Ask::Me).await.unwrap_err(), EgressError::Blocked);
}
