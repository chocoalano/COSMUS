//! Arti tiap jawaban ESAS menurut tabel di docs/08-sso-integration.md. AC-27, AC-29, AC-30.

mod common;

use std::time::Duration;

use common::Esas;
use cosmus_sso_client::{Access, Denial, Renewal};
use secrecy::{ExposeSecret, SecretString};
use serde_json::json;

fn tenant(id: &str, role: &str, permissions: &[&str]) -> serde_json::Value {
    json!({ "id": id, "slug": id, "name": id, "role": "member", "app_role": role, "permissions": permissions })
}

async fn renew(esas: &Esas, token: &str) -> Renewal {
    esas.client().renew(&SecretString::from(token)).await
}

async fn check(esas: &Esas, token: &str) -> Access {
    esas.client().check_access(Some(&SecretString::from(token)), "akun-1").await
}

#[tokio::test]
async fn a_refresh_token_is_exchanged_for_a_new_pair() {
    let esas = Esas::start().await;
    esas.answers().issue();
    let Renewal::Renewed { access_token, refresh_token } = renew(&esas, "segar-rahasia").await else {
        panic!("harus diperbarui");
    };
    assert_eq!(access_token.expose_secret(), "akses-rahasia-2");
    assert_eq!(refresh_token.expose_secret(), "segar-rahasia-2");
    let request = esas.answers().token_requests[0].clone();
    assert_eq!(request["grant_type"], "refresh_token");
    assert_eq!(request["client_id"], common::CLIENT);
    assert!(!request.contains_key("client_secret"));
}

#[tokio::test]
async fn a_refused_token_and_a_disabled_client_are_told_apart() {
    let esas = Esas::start().await;
    assert!(matches!(renew(&esas, "tidak-dikenal").await, Renewal::Denied(Denial::Grant)));
    esas.answers().token_error = Some((401, "invalid_client"));
    assert!(matches!(renew(&esas, "tidak-dikenal").await, Renewal::Denied(Denial::Client)));
}

#[tokio::test]
async fn only_a_request_that_was_surely_not_processed_may_be_sent_again() {
    let esas = Esas::start().await;
    esas.answers().issue();
    esas.answers().token_error = Some((429, "too_many"));
    esas.answers().retry_after = Some(120);
    let Renewal::NotUsed { retry_after } = renew(&esas, "segar-rahasia").await else { panic!("429") };
    assert_eq!(retry_after, Some(Duration::from_secs(120)));

    let gone = Esas::start_closed().await;
    assert!(matches!(renew(&gone, "segar-rahasia").await, Renewal::NotUsed { retry_after: None }));
}

#[tokio::test]
async fn every_unclear_answer_means_the_token_may_be_spent() {
    for (status, code) in
        [(500, "invalid_grant"), (502, "x"), (302, "x"), (400, "invalid_request"), (404, "x")]
    {
        let esas = Esas::start().await;
        esas.answers().token_error = Some((status, code));
        assert!(matches!(renew(&esas, "segar-rahasia").await, Renewal::Unknown), "{status} {code}");
    }
    let esas = Esas::start().await;
    esas.answers().issue();
    esas.answers().garbled_token_answer = true;
    assert!(matches!(renew(&esas, "segar-rahasia").await, Renewal::Unknown));

    let esas = Esas::start().await;
    esas.answers().issue();
    esas.answers().hang_up_on_token = true;
    assert!(matches!(renew(&esas, "segar-rahasia").await, Renewal::Unknown));
}

#[tokio::test]
async fn access_lists_only_organisations_that_grant_the_app() {
    let esas = Esas::start().await;
    esas.answers().issue();
    esas.answers().userinfo["tenants"] = json!([
        tenant("t-1", "admin", &["cosmus.access", "cosmus.manage"]),
        // Menunggak: hanya boleh ke halaman tagihan.
        tenant("t-2", "admin", &["cosmus.billing"]),
        tenant("t-3", "user", &["hrms.access"]),
    ]);
    let Access::Granted(tenants) = check(&esas, "akses-rahasia").await else { panic!("harus diberi") };
    assert_eq!(tenants.len(), 1);
    assert_eq!((tenants[0].id.as_str(), tenants[0].is_admin), ("t-1", true));
}

#[tokio::test]
async fn a_name_that_could_mislead_is_not_shown() {
    let esas = Esas::start().await;
    esas.answers().issue();
    esas.answers().userinfo["tenants"][0]["name"] = json!("PT \u{202E}Jujur");
    let Access::Granted(tenants) = check(&esas, "akses-rahasia").await else { panic!("harus diberi") };
    assert_eq!(tenants[0].name, "satu");
}

#[tokio::test]
async fn an_answer_about_another_account_or_app_is_not_access() {
    for (field, value) in [("sub", "akun-2"), ("aud", "client-hrms")] {
        let esas = Esas::start().await;
        esas.answers().issue();
        esas.answers().userinfo[field] = json!(value);
        assert!(matches!(check(&esas, "akses-rahasia").await, Access::OtherAccount), "{field}");
    }
}

#[tokio::test]
async fn an_expired_or_missing_access_token_is_rejected() {
    let esas = Esas::start().await;
    assert!(matches!(check(&esas, "akses-rahasia").await, Access::Rejected));
    assert!(matches!(esas.client().check_access(None, "akun-1").await, Access::Rejected));
    assert_eq!(esas.answers().userinfo_bearer, None);
}

#[tokio::test]
async fn trouble_at_esas_is_not_a_decision() {
    for status in [403, 429, 500, 503] {
        let esas = Esas::start().await;
        esas.answers().userinfo_status = status;
        assert!(matches!(check(&esas, "akses-rahasia").await, Access::NoDecision { .. }), "{status}");
    }
    let esas = Esas::start().await;
    esas.answers().issue();
    esas.answers().userinfo.as_object_mut().unwrap().remove("tenants");
    assert!(matches!(check(&esas, "akses-rahasia").await, Access::NoDecision { .. }), "tanpa tenants");
    let gone = Esas::start_closed().await;
    assert!(matches!(check(&gone, "akses-rahasia").await, Access::NoDecision { .. }), "tidak terhubung");
}
