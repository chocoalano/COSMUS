//! Listener loopback menghadapi program lokal lain. Permintaan yang salah tidak boleh mengakhiri login yang sah.

mod common;

use std::time::Duration;

use common::{Esas, browse, callback_request, raw, sent};
use cosmus_sso_client::{Callback, LoginError, Named, Options, Purpose};
use serde_json::json;

#[tokio::test]
async fn wrong_requests_get_400_and_the_real_callback_still_wins() {
    let esas = Esas::start().await;
    let client = esas.client();
    let attempt = client.begin(Purpose::SignIn).await.unwrap();
    let sent = sent(attempt.url());
    esas.answers().claims["nonce"] = json!(sent["nonce"]);
    let (to, state, issuer) = (sent["redirect_uri"].clone(), sent["state"].clone(), esas.issuer());
    let good = [("code", "kode-1"), ("iss", issuer.as_str()), ("state", state.as_str())];
    let request = callback_request(&to, &good);

    let browser = async {
        let wrong_state = state.replace(&state[..1], if state.starts_with('A') { "B" } else { "A" });
        let queries: [&[(&str, &str)]; 8] = [
            &[("code", "jahat"), ("iss", &issuer), ("state", &wrong_state)],
            &[("code", "jahat"), ("iss", &issuer)],
            &[("code", "jahat"), ("iss", "http://palsu.contoh"), ("state", &state)],
            &[("code", "jahat"), ("state", &state)],
            &[("code", "jahat"), ("code", "kode-1"), ("iss", &issuer), ("state", &state)],
            &[("code", "jahat"), ("error", "access_denied"), ("iss", &issuer), ("state", &state)],
            &[("error", "access_denied"), ("iss", &issuer), ("state", &wrong_state)],
            &[("iss", &issuer), ("state", &state)],
        ];
        for query in queries {
            assert!(browse(&to, query).await.starts_with("HTTP/1.1 400 "), "{query:?}");
        }
        let host = to.trim_start_matches("http://").trim_end_matches("/callback");
        for (name, request) in [
            ("Host nama lain", request.replace(host, "jahat.contoh")),
            ("Host localhost", request.replace("127.0.0.1", "localhost")),
            ("tanpa Host", request.replace(&format!("Host: {host}\r\n"), "")),
            ("Host ganda", request.replace("\r\n\r\n", "\r\nHost: jahat.contoh\r\n\r\n")),
            ("POST", request.replace("GET", "POST")),
            ("path lain", request.replace("/callback", "/callback/x")),
            ("bukan HTTP", "halo\r\n\r\n".into()),
        ] {
            assert!(raw(&to, request.as_bytes()).await.starts_with("HTTP/1.1 400 "), "{name}");
        }
        browse(&to, &good).await
    };
    let (page, login) = tokio::join!(browser, client.complete(attempt));
    login.unwrap();
    assert_eq!(esas.answers().token_requests[0]["code"], "kode-1");

    let (head, body) = page.split_once("\r\n\r\n").unwrap();
    assert!(head.starts_with("HTTP/1.1 200 "));
    for header in [
        "Content-Security-Policy: default-src 'none'",
        "Referrer-Policy: no-referrer",
        "Cache-Control: no-store",
        "Content-Type: text/html; charset=utf-8",
    ] {
        assert!(head.contains(header), "{header}");
    }
    // Saat halaman ini tampil, kode belum ditukar dan akunnya masih bisa ditolak.
    assert!(!body.contains("sudah masuk"));
    assert!(body.contains("Kembali ke COSMUS") && !body.contains("<script") && !body.contains("kode-1"));
}

#[tokio::test]
async fn an_idle_connection_does_not_delay_the_real_callback() {
    let esas = Esas::start().await;
    let client = esas.client();
    let attempt = client.begin(Purpose::SignIn).await.unwrap();
    let sent = sent(attempt.url());
    esas.answers().claims["nonce"] = json!(sent["nonce"]);
    let (to, issuer) = (sent["redirect_uri"].clone(), esas.issuer());
    let good = [("code", "kode-1"), ("iss", issuer.as_str()), ("state", sent["state"].as_str())];
    let started = std::time::Instant::now();
    let browser = async {
        // Browser membuka koneksi cadangan yang tidak mengirim apa pun.
        tokio::select! { _ = raw(&to, b"") => {}, _ = tokio::time::sleep(Duration::from_millis(100)) => {} }
        let idle = tokio::spawn({
            let to = to.clone();
            async move { raw(&to, b"GET /callb").await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        browse(&to, &good).await;
        idle.abort();
    };
    let ((), login) = tokio::join!(browser, client.complete(attempt));
    login.unwrap();
    assert!(started.elapsed() < Duration::from_secs(2), "{:?}", started.elapsed());
}

#[tokio::test]
async fn an_oversized_request_is_cut_off() {
    let esas = Esas::start().await;
    let client = esas.client_with(Options { ports: vec![0], wait: Duration::from_secs(1) });
    let attempt = client.begin(Purpose::SignIn).await.unwrap();
    let sent = sent(attempt.url());
    let to = sent["redirect_uri"].clone();
    let issuer = esas.issuer();
    let good = [("code", "kode-1"), ("iss", issuer.as_str()), ("state", sent["state"].as_str())];
    let padded =
        callback_request(&to, &good).replace("\r\n\r\n", &format!("\r\nX: {}\r\n\r\n", "x".repeat(9000)));
    let (_, result) = tokio::join!(raw(&to, padded.as_bytes()), client.complete(attempt));
    assert_eq!(result.unwrap_err(), LoginError::TimedOut);
    assert!(esas.answers().token_requests.is_empty());
}

#[tokio::test]
async fn guessing_stops_after_twenty_requests() {
    let esas = Esas::start().await;
    let client = esas.client();
    let attempt = client.begin(Purpose::SignIn).await.unwrap();
    let sent = sent(attempt.url());
    let to = sent["redirect_uri"].clone();
    let guesses = async {
        for _ in 0..20 {
            browse(&to, &[("code", "x"), ("iss", "x"), ("state", "x")]).await;
        }
    };
    let ((), result) = tokio::join!(guesses, client.complete(attempt));
    assert_eq!(result.unwrap_err(), LoginError::TooManyCallbacks);
}

#[tokio::test]
async fn a_refusal_from_the_platform_ends_the_login() {
    let esas = Esas::start().await;
    for (error, expected) in [("access_denied", LoginError::NoAccess), ("server_error", LoginError::Refused)]
    {
        let client = esas.client();
        let attempt = client.begin(Purpose::SignIn).await.unwrap();
        let sent = sent(attempt.url());
        let issuer = esas.issuer();
        let query = [("error", error), ("iss", issuer.as_str()), ("state", sent["state"].as_str())];
        let (_, result) = tokio::join!(browse(&sent["redirect_uri"], &query), client.complete(attempt));
        assert_eq!(result.unwrap_err(), expected);
    }
}

/// Penerbit token sebuah connector boleh tidak menyebut dirinya, dan yang menyebut nama lain tetap ditolak.
#[tokio::test]
async fn an_issuer_that_never_promised_its_name_may_leave_it_out() {
    const ISSUER: &str = "https://login.contoh.example";
    let wait = |named| async move {
        let callback = Callback::listen(&[0]).await.unwrap();
        let to = callback.redirect_uri();
        let waiting = tokio::spawn(callback.wait_for("s-1".into(), named, Duration::from_millis(400)));
        let other = [("code", "jahat"), ("iss", "https://palsu.contoh.example"), ("state", "s-1")];
        assert!(browse(&to, &other).await.starts_with("HTTP/1.1 400 "));
        browse(&to, &[("code", "kode-1"), ("state", "s-1")]).await;
        waiting.await.unwrap()
    };
    assert_eq!(wait(Named::IfGiven(ISSUER.into())).await.as_deref(), Ok("kode-1"));
    assert_eq!(wait(Named::Always(ISSUER.into())).await, Err(LoginError::TimedOut));
}
