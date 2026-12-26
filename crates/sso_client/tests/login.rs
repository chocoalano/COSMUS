//! AC-24, AC-25, dan daftar uji di docs/08-sso-integration.md untuk alur masuk.

mod common;

use std::time::{Duration, Instant};

use common::{Answers, CLIENT, Esas, browse, now, s256, sent};
use cosmus_presence::Purpose as Presence;
use cosmus_sso_client::{CALLBACK_PORTS, LoginError, Options, Purpose, SignedIn};
use secrecy::ExposeSecret;
use serde_json::json;

/// Login lengkap dengan browser yang patuh. `change` mengubah jawaban ESAS setelah nonce diketahui.
async fn login(
    esas: &Esas,
    purpose: Purpose,
    change: impl FnOnce(&mut Answers),
) -> Result<SignedIn, LoginError> {
    let client = esas.client();
    let attempt = client.begin(purpose).await?;
    let sent = sent(attempt.url());
    {
        let mut answers = esas.answers();
        answers.claims["nonce"] = json!(sent["nonce"]);
        change(&mut answers);
    }
    let issuer = esas.issuer();
    let query = [("code", "kode-1"), ("iss", &issuer), ("state", &sent["state"])];
    let (_, result) = tokio::join!(browse(&sent["redirect_uri"], &query), client.complete(attempt));
    result
}

#[tokio::test]
async fn a_valid_login_returns_the_account_and_its_tenants() {
    let esas = Esas::start().await;
    let login = login(&esas, Purpose::SignIn, |_| {}).await.unwrap();
    assert_eq!((login.issuer.as_str(), login.subject.as_str()), (esas.issuer().as_str(), "akun-1"));
    assert_eq!((login.name.as_deref(), login.email.as_deref()), (Some("Ani"), Some("ani@contoh.id")));
    assert_eq!(login.tenants.len(), 1);
    assert_eq!((login.tenants[0].id.as_str(), login.tenants[0].is_admin), ("t-1", false));
    assert_eq!(login.tenants[0].permissions, ["cosmus.access"]);
    assert_eq!(login.refresh_token.expose_secret(), "segar-rahasia");
    assert_eq!(esas.answers().userinfo_bearer.as_deref(), Some("Bearer akses-rahasia"));
}

#[tokio::test]
async fn the_browser_gets_pkce_state_and_nonce_but_no_secret() {
    let esas = Esas::start().await;
    let client = esas.client();
    let first = client.begin(Purpose::SignIn).await.unwrap();
    let second = client.begin(Purpose::SignIn).await.unwrap();
    let (a, b) = (sent(first.url()), sent(second.url()));

    assert!(first.url().as_str().starts_with(&format!("{}/oauth/authorize?", esas.issuer())));
    assert_eq!(a["response_type"], "code");
    assert_eq!(a["client_id"], CLIENT);
    assert_eq!(a["scope"], "openid profile email");
    assert_eq!(a["code_challenge_method"], "S256");
    assert!(
        !a.contains_key("prompt") && !a.contains_key("client_secret") && !a.contains_key("code_verifier")
    );
    for key in ["state", "nonce", "code_challenge"] {
        assert_eq!(a[key].len(), 43, "{key} berisi 32 byte");
        assert_ne!(a[key], b[key], "{key} harus baru tiap percobaan");
    }
}

#[tokio::test]
async fn the_code_is_exchanged_once_with_the_matching_verifier() {
    let esas = Esas::start().await;
    let client = esas.client();
    let attempt = client.begin(Purpose::SignIn).await.unwrap();
    let sent = sent(attempt.url());
    esas.answers().claims["nonce"] = json!(sent["nonce"]);
    let issuer = esas.issuer();
    let query = [("code", "kode-1"), ("iss", &issuer), ("state", &sent["state"])];
    let (_, result) = tokio::join!(browse(&sent["redirect_uri"], &query), client.complete(attempt));
    result.unwrap();

    let answers = esas.answers();
    assert_eq!(answers.token_requests.len(), 1);
    let form = &answers.token_requests[0];
    assert_eq!((form["grant_type"].as_str(), form["code"].as_str()), ("authorization_code", "kode-1"));
    assert_eq!(
        (form["client_id"].as_str(), form["redirect_uri"].as_str()),
        (CLIENT, sent["redirect_uri"].as_str())
    );
    assert_eq!(s256(&form["code_verifier"]), sent["code_challenge"]);
    assert!(!form.contains_key("client_secret"));
}

#[tokio::test]
async fn an_id_token_that_fails_any_check_is_refused() {
    type Change = fn(&mut Answers);
    let cases: [(&str, Change); 13] = [
        ("tanda tangan rusak", |a| a.break_signature = true),
        ("alg none", |a| a.header["alg"] = json!("none")),
        ("alg HS256", |a| a.header["alg"] = json!("HS256")),
        ("alg RS512", |a| a.header["alg"] = json!("RS512")),
        ("kid tidak dikenal", |a| a.header["kid"] = json!("k2")),
        ("kunci diterbitkan dengan kid lain", |a| a.published_kid = "k9"),
        ("iss lain", |a| a.claims["iss"] = json!("http://palsu.contoh")),
        ("aud lain", |a| a.claims["aud"] = json!("client-hrms")),
        ("aud ganda", |a| a.claims["aud"] = json!([CLIENT, "client-hrms"])),
        ("nonce lain", |a| a.claims["nonce"] = json!("lain")),
        ("tanpa nonce", |a| {
            a.claims.as_object_mut().unwrap().remove("nonce");
        }),
        ("kedaluwarsa lewat toleransi", |a| a.claims["exp"] = json!(now() - 62)),
        ("diterbitkan di masa depan", |a| a.claims["iat"] = json!(now() + 75)),
    ];
    for (name, change) in cases {
        let esas = Esas::start().await;
        assert_eq!(
            login(&esas, Purpose::SignIn, change).await.unwrap_err(),
            LoginError::TokenRejected,
            "{name}"
        );
        assert_eq!(esas.answers().userinfo_bearer, None, "{name}: access token tidak boleh dipakai");
    }
}

#[tokio::test]
async fn a_clock_that_is_off_by_less_than_a_minute_still_works() {
    for (exp, iat) in [(now() - 50, now() - 950), (now() + 950, now() + 50)] {
        let esas = Esas::start().await;
        login(&esas, Purpose::SignIn, |a| {
            a.claims["exp"] = json!(exp);
            a.claims["iat"] = json!(iat);
        })
        .await
        .unwrap();
    }
}

#[tokio::test]
async fn userinfo_must_describe_the_same_account_and_client() {
    type Change = fn(&mut Answers);
    let cases: [(&str, LoginError, Change); 6] = [
        ("sub lain", LoginError::AccountMismatch, |a| a.userinfo["sub"] = json!("akun-2")),
        ("aud lain", LoginError::AccountMismatch, |a| a.userinfo["aud"] = json!("client-hrms")),
        ("tanpa aud", LoginError::UnexpectedAnswer, |a| {
            a.userinfo.as_object_mut().unwrap().remove("aud");
        }),
        ("tanpa tenants", LoginError::ClientMisconfigured, |a| {
            a.userinfo.as_object_mut().unwrap().remove("tenants");
        }),
        ("tenants kosong", LoginError::NoAccess, |a| a.userinfo["tenants"] = json!([])),
        ("401", LoginError::NoAccess, |a| a.userinfo_status = 401),
    ];
    for (name, expected, change) in cases {
        let esas = Esas::start().await;
        assert_eq!(login(&esas, Purpose::SignIn, change).await.unwrap_err(), expected, "{name}");
    }
}

#[tokio::test]
async fn server_refusals_keep_their_meaning_and_the_code_is_never_sent_twice() {
    for (error, expected) in [
        ((400, "invalid_grant"), LoginError::CodeRefused),
        ((401, "invalid_client"), LoginError::ClientDisabled),
    ] {
        let esas = Esas::start().await;
        let result = login(&esas, Purpose::SignIn, |a| a.token_error = Some(error)).await;
        assert_eq!(result.unwrap_err(), expected);
        assert_eq!(esas.answers().token_requests.len(), 1);
    }
    let esas = Esas::start().await;
    let result = login(&esas, Purpose::SignIn, |a| a.hang_up_on_token = true).await;
    assert_eq!(result.unwrap_err(), LoginError::Uncertain);
    assert_eq!(esas.answers().token_requests.len(), 1);
}

/// Bukti kehadiran lewat login ulang, dipakai di Linux dan saat verifikasi OS tidak ada.
#[tokio::test]
async fn reauthentication_proves_the_same_person_just_signed_in() {
    let again = || Purpose::Reauthenticate { subject: "akun-1".into(), proves: Presence::UnlockApp.into() };

    let esas = Esas::start().await;
    let attempt = esas.client().begin(again()).await.unwrap();
    assert_eq!(sent(attempt.url())["prompt"], "login");
    drop(attempt);
    login(&esas, again(), |_| {}).await.unwrap();

    type Change = fn(&mut Answers);
    let cases: [(&str, LoginError, Change); 3] = [
        ("login lama", LoginError::NotReauthenticated, |a| a.claims["auth_time"] = json!(now() - 62)),
        ("tanpa auth_time", LoginError::NotReauthenticated, |a| {
            a.claims.as_object_mut().unwrap().remove("auth_time");
        }),
        ("orang lain", LoginError::AccountMismatch, |a| {
            a.claims["sub"] = json!("akun-2");
            a.userinfo["sub"] = json!("akun-2");
        }),
    ];
    for (name, expected, change) in cases {
        let esas = Esas::start().await;
        assert_eq!(login(&esas, again(), change).await.unwrap_err(), expected, "{name}");
    }
}

#[tokio::test]
async fn revoking_sends_the_refresh_token_for_this_client() {
    let esas = Esas::start().await;
    let login = login(&esas, Purpose::SignIn, |_| {}).await.unwrap();
    esas.client().revoke(&login.refresh_token).await.unwrap();
    let answers = esas.answers();
    assert_eq!(answers.revoked.len(), 1);
    assert_eq!(
        (answers.revoked[0]["client_id"].as_str(), answers.revoked[0]["token"].as_str()),
        (CLIENT, "segar-rahasia")
    );
}

#[tokio::test]
async fn printing_a_login_or_attempt_shows_no_token() {
    let esas = Esas::start().await;
    let attempt = esas.client().begin(Purpose::SignIn).await.unwrap();
    let state = sent(attempt.url())["state"].clone();
    assert!(!format!("{attempt:?}").contains(&state));
    drop(attempt);
    let login = login(&esas, Purpose::SignIn, |_| {}).await.unwrap();
    assert!(!format!("{login:?}").contains("rahasia"));
}

#[tokio::test]
async fn an_abandoned_login_ends_and_frees_the_port() {
    let esas = Esas::start().await;
    let client = esas.client_with(Options { ports: vec![0], wait: Duration::from_millis(200) });
    let attempt = client.begin(Purpose::SignIn).await.unwrap();
    let port = url::Url::parse(&sent(attempt.url())["redirect_uri"]).unwrap().port().unwrap();
    let started = Instant::now();
    assert_eq!(client.complete(attempt).await.unwrap_err(), LoginError::TimedOut);
    assert!(started.elapsed() < Duration::from_secs(2));
    tokio::net::TcpListener::bind(("127.0.0.1", port)).await.unwrap();
}

#[tokio::test]
async fn busy_ports_are_skipped_and_reported_when_all_are_taken() {
    let hold = async || tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let held = [hold().await, hold().await, hold().await];
    let ports: Vec<u16> = held.iter().map(|l| l.local_addr().unwrap().port()).collect();
    let esas = Esas::start().await;
    let client = esas.client_with(Options { ports: ports.clone(), wait: Duration::from_secs(1) });
    assert_eq!(client.begin(Purpose::SignIn).await.unwrap_err(), LoginError::CallbackPortBusy);

    let [first, second, third] = held;
    drop(third);
    let attempt = client.begin(Purpose::SignIn).await.unwrap();
    assert_eq!(sent(attempt.url())["redirect_uri"], format!("http://127.0.0.1:{}/callback", ports[2]));
    drop((first, second));
}

/// Port ini terdaftar di ESAS. Mengubahnya di sini saja membuat semua login ditolak.
#[test]
fn default_ports_match_the_registered_redirects() {
    assert_eq!(CALLBACK_PORTS, [17811, 23811, 29811]);
    assert_eq!(Options::default().ports, CALLBACK_PORTS);
    assert_eq!(Options::default().wait, Duration::from_secs(300));
    let doc = include_str!("../../../docs/08-sso-integration.md");
    for port in CALLBACK_PORTS {
        assert!(doc.contains(&format!("--redirect http://127.0.0.1:{port}/callback")), "{port}");
    }
}

#[tokio::test]
async fn tokens_from_a_rejected_login_are_revoked() {
    type Change = fn(&mut Answers);
    let cases: [(&str, Change); 3] = [
        ("ID token salah", |a| a.break_signature = true),
        ("akun lain", |a| a.userinfo["sub"] = json!("akun-2")),
        ("tanpa akses", |a| a.userinfo["tenants"] = json!([])),
    ];
    for (name, change) in cases {
        let esas = Esas::start().await;
        login(&esas, Purpose::SignIn, change).await.unwrap_err();
        assert_eq!(esas.answers().refresh, None, "{name}: refresh token masih berlaku");
    }
}

/// Tanpa `prompt=login`, browser yang masih masuk ke ESAS langsung memberi akun yang sama lagi.
#[tokio::test]
async fn switching_accounts_asks_who_is_signing_in() {
    let esas = Esas::start().await;
    let prompt = async |purpose| sent(esas.client().begin(purpose).await.unwrap().url()).remove("prompt");
    assert_eq!(prompt(Purpose::SwitchAccount).await.as_deref(), Some("login"));
    assert_eq!(prompt(Purpose::SignIn).await, None);
    let login = login(&esas, Purpose::SwitchAccount, |a| {
        a.claims["sub"] = json!("akun-2");
        a.userinfo["sub"] = json!("akun-2");
    });
    assert_eq!(login.await.unwrap().subject, "akun-2");
}

/// Orang di depan laptop bisa membuang `prompt=login` dari alamat di browser. ESAS lalu memakai login yang lama.
#[tokio::test]
async fn switching_accounts_needs_a_login_that_just_happened() {
    type Change = fn(&mut Answers);
    let cases: [(&str, Change); 3] = [
        ("satu jam lalu", |a| a.claims["auth_time"] = json!(common::now() - 3600)),
        ("dua menit lalu", |a| a.claims["auth_time"] = json!(common::now() - 120)),
        ("tanpa waktu", |a| drop(a.claims.as_object_mut().unwrap().remove("auth_time"))),
    ];
    for (name, change) in cases {
        let esas = Esas::start().await;
        let refused = login(&esas, Purpose::SwitchAccount, change).await.unwrap_err();
        assert_eq!(refused, LoginError::NotReauthenticated, "{name}");
        assert_eq!(esas.answers().refresh, None, "{name}: refresh token masih berlaku");
    }
}
