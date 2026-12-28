//! Bagian "Connectors" di docs/06-security.md: yang dikirim ke server connector dan yang diterima darinya. AC-50,
//! AC-52. T147, T149, T152.

#[path = "common/penyedia.rs"]
mod common;

use std::{
    net::TcpListener,
    time::{Duration, Instant},
};

use common::{Provider as Fake, Script, Seen};
use cosmus_approval::{
    Barred, CallCase, CallLive, CallPermit, CallScope, Consent, Door, Mission, Proof, Session, Stop, Tool,
    ToolGrant, authorize_call, call_digest,
};
use cosmus_domain::{address::BaseUrl, automation::Purpose, connector::ToolUse, work::Role};
use cosmus_egress::{ConnectorEgress, EgressError, Era, Hail, Limits, PublicUrl};
use secrecy::SecretString;
use serde_json::{Value, json};

const LIMITS: Limits =
    Limits { connect: Duration::from_millis(500), total: Duration::from_millis(600), body: 2_000 };
const NOW: i64 = 1_800_000_000_000;
const LISTED: &str = r#"{"jsonrpc":"2.0","id":1,"result":{"tools":[]}}"#;
const ISSUER: &str = "https://login.contoh.example";

struct Now;

impl CallLive for Now {
    fn now_ms(&self) -> i64 {
        NOW
    }
    fn call(&self) -> Stop {
        Stop { is_engaged: false, epoch: 0 }
    }
    fn session(&self) -> Option<Session> {
        Some(Session { id: "s".into(), is_fresh: true })
    }
    fn role_of(&self, _: &str) -> Option<Role> {
        Some(Role::Owner)
    }
    fn consume(&self, _: &CallScope) -> Result<(), Barred> {
        Ok(())
    }
}

fn permit(tool: &str, arguments: Value) -> CallPermit {
    let door = Door {
        id: "c".into(),
        name: "Catatan".into(),
        host: "mcp.contoh.example".into(),
        path: "/mcp".into(),
        version: 1,
    };
    let mission = Mission {
        goal: "Cari catatan".into(),
        doors: vec![door.clone()],
        model: "m".into(),
        host: None,
        calls: 5,
        minutes: 5,
    };
    let proof = Proof {
        purpose: Purpose::AutomationRun,
        subject: "r".into(),
        principal_id: "ani".into(),
        session_id: "s".into(),
        verified_at_ms: NOW,
        expires_at_ms: NOW + 60_000,
    };
    let schema = json!({ "type": "object" });
    let known = Tool { name: tool.into(), title: None, about: String::new(), schema, claims_to_read: true };
    let digest = mission.digest();
    let case = CallCase {
        run_id: "r".into(),
        call_id: "p".into(),
        mission_digest: digest,
        epoch: 0,
        given: Consent { principal_id: "ani".into(), session_id: "s".into(), at_ms: NOW, proof },
        waited_ms: 0,
        connector_id: "c".into(),
        tool: tool.into(),
        call_digest: call_digest(&digest, "p", &door, tool, &arguments),
        arguments,
        mission,
        consent: None,
        grant: ToolGrant { is_on: true, door, chosen: known.digest(), tool: known, choice: ToolUse::Runs },
        heard: Vec::new(),
        sent: 0,
        is_unsure: false,
    };
    authorize_call(case, &Now).unwrap()
}

fn search() -> CallPermit {
    permit("search_notes", json!({ "q": "rapat" }))
}

fn egress(fake: &Fake) -> ConnectorEgress {
    ConnectorEgress::reaching(fake.base(), false, LIMITS).unwrap()
}

fn address() -> BaseUrl {
    BaseUrl::parse("https://mcp.contoh.example/mcp").unwrap()
}

fn token() -> SecretString {
    SecretString::from("rahasia-sekali")
}

fn legacy(session: Option<&str>) -> Era {
    Era::Legacy { version: "2025-06-18", session: session.map(Into::into) }
}

fn body(seen: &Seen) -> Value {
    serde_json::from_slice(&seen.body).unwrap()
}

fn header<'a>(seen: &'a Seen, name: &str) -> Option<&'a str> {
    seen.headers.get(name).map(String::as_str)
}

/// Versi baru tidak punya sesi: tiap permintaan membawa versinya sendiri, di header dan di isinya.
#[tokio::test]
async fn a_modern_request_says_its_version_every_time() {
    let fake = Fake::answering([Script::json(200, LISTED)]);
    let (egress, token) = (egress(&fake), token());
    let hail = Hail::Tools { cursor: Some("lanjut") };
    egress.hail(&address(), &Era::Modern, Some(&token), hail).await.unwrap();
    egress.hail(&address(), &legacy(Some("sesi")), None, Hail::Discover).await.unwrap();
    egress.call(search(), &Era::Modern, Some(&token)).await.unwrap();

    let seen = fake.seen();
    let version = json!("2026-07-28");
    for (one, method) in seen.iter().zip(["tools/list", "server/discover", "tools/call"]) {
        assert_eq!((one.method.as_str(), one.target.as_str()), ("POST", "/mcp"));
        assert_eq!(header(one, "x-tujuan"), Some("mcp.contoh.example"));
        assert_eq!(header(one, "mcp-protocol-version"), version.as_str());
        assert_eq!(header(one, "mcp-method"), Some(method));
        assert_eq!(header(one, "mcp-session-id"), None);
        assert_eq!(header(one, "accept"), Some("application/json, text/event-stream"));
        let body = body(one);
        assert_eq!(body["method"], method);
        let meta = &body["params"]["_meta"];
        assert_eq!(meta["io.modelcontextprotocol/protocolVersion"], version);
        assert_eq!(meta["io.modelcontextprotocol/clientCapabilities"], json!({}));
        assert_eq!(meta["io.modelcontextprotocol/clientInfo"]["name"], "COSMUS");
    }
    assert_eq!(body(&seen[0])["params"]["cursor"], "lanjut");
    assert_eq!(header(&seen[0], "authorization"), Some("Bearer rahasia-sekali"));
    assert_eq!(header(&seen[1], "authorization"), None);
    assert_eq!(header(&seen[2], "mcp-name"), Some("search_notes"));
    let ids: Vec<_> = seen.iter().map(|one| body(one)["id"].as_i64().unwrap()).collect();
    assert_eq!(ids, [1, 2, 3]);
}

#[tokio::test]
async fn an_older_server_gets_its_session_back() {
    let opened = r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2025-06-18"}}"#;
    let fake = Fake::answering([
        Script::json(200, opened).header("mcp-session-id", "sesi-7"),
        Script::json(202, ""),
        Script::json(200, LISTED),
    ]);
    let egress = egress(&fake);
    let opened = egress.hail(&address(), &legacy(None), None, Hail::Initialize).await.unwrap();
    let era = legacy(opened.session.as_deref());
    assert_eq!(egress.hail(&address(), &era, None, Hail::Initialized).await.unwrap().status, 202);
    egress.hail(&address(), &era, None, Hail::Tools { cursor: None }).await.unwrap();

    let seen = fake.seen();
    let about = &body(&seen[0])["params"];
    assert_eq!((&about["protocolVersion"], &about["capabilities"]), (&json!("2025-11-25"), &json!({})));
    assert_eq!((header(&seen[0], "mcp-protocol-version"), header(&seen[0], "mcp-session-id")), (None, None));
    assert!(body(&seen[1]).get("id").is_none(), "pemberitahuan tidak menunggu jawaban");
    for one in &seen[1..] {
        assert_eq!(header(one, "mcp-protocol-version"), Some("2025-06-18"));
        assert_eq!(header(one, "mcp-session-id"), Some("sesi-7"));
        assert_eq!(header(one, "mcp-method"), None);
        assert!(body(one)["params"].get("_meta").is_none());
    }
}

/// Isinya hanya dari izinnya, dan alamatnya juga.
#[tokio::test]
async fn a_call_is_exactly_the_one_that_was_allowed() {
    let fake = Fake::answering([Script::json(200, r#"{"jsonrpc":"2.0","id":1,"result":{"content":[]}}"#)]);
    let arguments = json!({ "q": "rapat \"besar\"\n", "batas": 3 });
    let reply = egress(&fake)
        .call(permit("search_notes", arguments.clone()), &legacy(Some("s")), Some(&token()))
        .await
        .unwrap();
    assert_eq!(reply.status, 200);
    let seen = fake.seen();
    assert_eq!(seen.len(), 1);
    assert_eq!((seen[0].target.as_str(), header(&seen[0], "x-tujuan")), ("/mcp", Some("mcp.contoh.example")));
    assert_eq!(body(&seen[0])["params"], json!({ "name": "search_notes", "arguments": arguments }));
}

/// Aliran dibaca sampai pesan yang menjawab permintaannya, lalu ditinggalkan walau servernya tetap membukanya.
#[tokio::test]
async fn a_stream_gives_only_the_answer_to_its_own_request() {
    let answer = r#"{"jsonrpc":"2.0","id":1,"result":{"content":[{"type":"text","text":"ya"}]}}"#;
    let news = r#"{"jsonrpc":"2.0","method":"notifications/progress","params":{}}"#;
    let foreign = r#"{"jsonrpc":"2.0","id":9,"result":{"content":[]}}"#;
    let asks = r#"{"jsonrpc":"2.0","id":1,"method":"sampling/createMessage","params":{}}"#;
    let (head, tail) = answer.split_at(20);
    let parts = [
        ": hai\r\n\r\n".to_owned(),
        format!("event: message\r\ndata: {news}\r\n\r\n"),
        format!("data: {foreign}\n\ndata: {asks}\n\ndata: {head}"),
        format!("{tail}\n"),
        "\n".to_owned(),
        ": masih terbuka\n\n".to_owned(),
    ];
    let mut script = Script::stream(&[]).slow(Duration::from_millis(20));
    script.parts = parts.to_vec();
    // Alirannya terbuka paling sedikit dua kali batas waktunya, jadi menunggu akhirnya pasti gagal. Batasnya longgar,
    // karena mesin tes yang penuh bisa menunda tiap potongannya.
    let limits = Limits { total: Duration::from_secs(10), body: 100_000, ..LIMITS };
    script.parts.extend(std::iter::repeat_n(": masih terbuka\n\n".to_owned(), 1_000));
    let fake = Fake::answering([script]);
    let since = Instant::now();
    let patient = ConnectorEgress::reaching(fake.base(), false, limits).unwrap();
    let reply = patient.hail(&address(), &Era::Modern, None, Hail::Discover).await.unwrap();
    assert!(since.elapsed() < limits.total);
    assert_eq!(
        serde_json::from_slice::<Value>(&reply.body).unwrap(),
        serde_json::from_str::<Value>(answer).unwrap()
    );

    for script in [Script::stream(&["data: {}\n\n"]), Script::stream(&[&format!("data: {answer}\n")])] {
        let fake = Fake::answering([script]);
        assert_eq!(egress(&fake).call(search(), &Era::Modern, None).await, Err(EgressError::Uncertain));
    }
}

/// T149. Server yang mengalihkan ke alamat lain tidak diikuti, dan tokennya tidak ikut.
#[tokio::test]
async fn a_token_goes_nowhere_but_its_own_server() {
    let elsewhere = Fake::answering([Script::json(200, "{}")]);
    let away = Script::json(307, "").header("location", elsewhere.base().as_str());
    let fake = Fake::answering([away]);
    let egress = egress(&fake);
    let hailed = egress.hail(&address(), &Era::Modern, Some(&token()), Hail::Discover).await.unwrap();
    assert_eq!(hailed.status, 307);
    assert_eq!(egress.call(search(), &Era::Modern, Some(&token())).await.unwrap().status, 307);
    let login = PublicUrl::parse(&format!("{ISSUER}/token")).unwrap();
    let form = [("grant_type", "refresh_token".to_owned()), ("refresh_token", "a&b=c".to_owned())];
    assert_eq!(egress.exchange(&login, &form).await.unwrap().status, 307);
    assert_eq!(elsewhere.connections(), 0);

    let last = fake.seen().pop().unwrap();
    assert_eq!(header(&last, "authorization"), None);
    assert_eq!(header(&last, "x-tujuan"), Some("login.contoh.example"));
    assert_eq!(header(&last, "content-type"), Some("application/x-www-form-urlencoded"));
    assert_eq!(last.text(), "grant_type=refresh_token&refresh_token=a%26b%3Dc");
}

#[tokio::test]
async fn a_login_document_is_read_without_any_token() {
    let fake = Fake::answering([Script::json(200, r#"{"issuer":"x"}"#)]);
    let egress = egress(&fake);
    let page = PublicUrl::parse(&format!("{ISSUER}/.well-known/oauth-authorization-server?a=1")).unwrap();
    assert_eq!(egress.document(&page).await.unwrap().body, br#"{"issuer":"x"}"#);
    egress.register(&page, &json!({ "client_name": "COSMUS" })).await.unwrap();
    let seen = fake.seen();
    assert_eq!(seen[0].method, "GET");
    assert_eq!(seen[0].target, "/.well-known/oauth-authorization-server?a=1");
    assert_eq!((seen[1].method.as_str(), body(&seen[1])), ("POST", json!({ "client_name": "COSMUS" })));
    assert!(seen.iter().all(|one| header(one, "authorization").is_none()));
}

/// T147, T149. Alamat yang ditunjuk server tidak boleh membawa COSMUS ke perangkat ini atau jaringan lokal.
#[test]
fn a_pointed_address_must_be_public_and_encrypted() {
    for fine in ["https://login.contoh.example/a?b=c", "https://login.contoh.example:8443/", ISSUER] {
        assert!(PublicUrl::parse(fine).is_ok(), "{fine}");
    }
    for wrong in [
        "",
        "http://login.contoh.example/a",
        "https://127.0.0.1/a",
        "https://2130706433/a",
        "https://[::1]/a",
        "https://localhost/a",
        "https://printer.local/a",
        "https://kantor/a",
        "https://ani:rahasia@login.contoh.example/a",
        "https://login.contoh.example/a#b",
        "file:///etc/passwd",
        "javascript:alert(1)",
        "cosmus://login.contoh.example",
    ] {
        assert_eq!(PublicUrl::parse(wrong), Err(EgressError::NotAllowed), "{wrong}");
    }
    let long = format!("{ISSUER}/{}", "a".repeat(2_000));
    assert_eq!(PublicUrl::parse(&long), Err(EgressError::NotAllowed));
}

/// Nama yang sah tetapi mengarah ke perangkat ini atau jaringan kantor, juga bila hanya salah satu alamatnya.
#[tokio::test]
async fn a_name_that_leads_home_is_refused() {
    let trap = TcpListener::bind("127.0.0.1:0").unwrap();
    trap.set_nonblocking(true).unwrap();
    let here = trap.local_addr().unwrap();
    for addresses in [vec![here], vec!["203.1.113.9:443".parse().unwrap(), here]] {
        let egress = ConnectorEgress::resolving(addresses, LIMITS).unwrap();
        let hailed = egress.hail(&address(), &Era::Modern, Some(&token()), Hail::Discover).await;
        assert_eq!(hailed, Err(EgressError::Blocked));
        assert_eq!(egress.call(search(), &Era::Modern, None).await, Err(EgressError::Blocked));
        let page = PublicUrl::parse(ISSUER).unwrap();
        assert_eq!(egress.document(&page).await, Err(EgressError::Blocked));
    }
    assert!(trap.accept().is_err(), "tidak ada koneksi yang dibuka");
}

/// T152. Server yang membanjiri atau tidak pernah selesai.
#[tokio::test]
async fn an_answer_has_a_size_and_a_time_limit() {
    let flood = "x".repeat(LIMITS.body + 1);
    let slow = Script::stream(&[": a\n\n"; 100]).slow(Duration::from_millis(50));
    for (script, expected) in [
        (Script::json(200, &flood), EgressError::TooLarge),
        (Script::stream(&[&format!("data: {flood}")]), EgressError::TooLarge),
        (slow, EgressError::TimedOut),
        (Script::json(200, "{").cut(), EgressError::Uncertain),
    ] {
        let fake = Fake::answering([script]);
        let hailed = egress(&fake).hail(&address(), &Era::Modern, None, Hail::Discover).await;
        assert_eq!(hailed, Err(expected));
    }
}

#[tokio::test]
async fn forced_offline_opens_no_connection() {
    let fake = Fake::answering([Script::json(200, "{}")]);
    let egress = ConnectorEgress::reaching(fake.base(), true, LIMITS).unwrap();
    let page = PublicUrl::parse(ISSUER).unwrap();
    assert_eq!(egress.call(search(), &Era::Modern, None).await, Err(EgressError::Offline));
    let hailed = egress.hail(&address(), &Era::Modern, None, Hail::Discover).await;
    assert_eq!(hailed, Err(EgressError::Offline));
    assert_eq!(egress.document(&page).await, Err(EgressError::Offline));
    assert_eq!(egress.register(&page, &json!({})).await, Err(EgressError::Offline));
    assert_eq!(egress.exchange(&page, &[]).await, Err(EgressError::Offline));
    assert_eq!(fake.connections(), 0);
}

/// Header hanya memuat yang boleh ada di header. Nama alat dan sesi datang dari servernya.
#[tokio::test]
async fn text_from_a_server_cannot_add_a_header() {
    let fake = Fake::answering([Script::json(200, "{}")]);
    let egress = egress(&fake);
    let era = legacy(Some("a\r\nx-lain: 1"));
    let hailed = egress.hail(&address(), &era, None, Hail::Tools { cursor: None }).await;
    assert_eq!(hailed, Err(EgressError::NotAllowed));
    let secret = SecretString::from("a\r\nx-lain: 1");
    let hailed = egress.hail(&address(), &Era::Modern, Some(&secret), Hail::Discover).await;
    assert_eq!(hailed, Err(EgressError::NotAllowed));
    assert_eq!(fake.connections(), 0);
    let reply = egress.hail(&address(), &Era::Modern, None, Hail::Discover).await.unwrap();
    assert_eq!(format!("{reply:?}"), "Reply(200, 2 byte)");
}
