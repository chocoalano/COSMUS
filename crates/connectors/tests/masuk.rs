//! Masuk lewat browser: dokumen, alamat, dan formulirnya. T149, T150.

use cosmus_connectors::{
    Challenge, Client, Issuer, OauthError, Resource, Tokens, authorize_url, exchange_form, issuer_documents,
    refresh_form, registration, resource_documents,
};
use cosmus_domain::address::BaseUrl;
use serde_json::{Value, json};

fn address() -> BaseUrl {
    BaseUrl::parse("https://mcp.catatan.example/v1/mcp").unwrap()
}

fn issuer_document() -> Value {
    json!({
        "issuer": "https://masuk.catatan.example",
        "authorization_endpoint": "https://masuk.catatan.example/izin?dari=mcp",
        "token_endpoint": "https://masuk.catatan.example/token",
        "registration_endpoint": "https://masuk.catatan.example/daftar",
        "code_challenge_methods_supported": ["plain", "S256"],
        "authorization_response_iss_parameter_supported": true,
        "scopes_supported": ["baca", "offline_access"],
    })
}

fn issuer() -> Issuer {
    Issuer::read(&issuer_document(), "https://masuk.catatan.example").unwrap()
}

#[test]
fn the_refusal_says_where_to_sign_in() {
    let read = Challenge::read(
        r#"Bearer error="insufficient_scope", scope="baca tulis", resource_metadata="https://a.example/x,\"y\"", realm=x"#,
    );
    assert_eq!(read.resource_metadata.as_deref(), Some(r#"https://a.example/x,"y""#));
    assert_eq!((read.scope.as_deref(), read.needs_more), (Some("baca tulis"), true));
    for empty in ["", "Bearer", "Basic realm=\"x\"", "Bearer scope=\"a\u{7}b\"", "Bearer scope="] {
        assert_eq!(Challenge::read(empty), Challenge::default(), "{empty}");
    }
    let _ = Challenge::read(r#"Bearer scope="tidak ditutup\"#);
}

#[test]
fn documents_are_tried_in_order() {
    let known = "https://mcp.catatan.example/.well-known/oauth-protected-resource";
    let given = Challenge {
        resource_metadata: Some("https://mcp.catatan.example/meta".into()),
        ..Challenge::default()
    };
    let expected = ["https://mcp.catatan.example/meta".to_owned(), format!("{known}/v1/mcp"), known.into()];
    assert_eq!(resource_documents(&address(), &given), expected);
    assert_eq!(
        issuer_documents("https://a.example/tenan/"),
        [
            "https://a.example/.well-known/oauth-authorization-server/tenan",
            "https://a.example/.well-known/openid-configuration/tenan",
            "https://a.example/tenan/.well-known/openid-configuration",
        ]
    );
    assert_eq!(issuer_documents("https://a.example").len(), 2);
    assert!(issuer_documents("bukan alamat").is_empty() && issuer_documents("mailto:a@b.example").is_empty());
}

/// Token hanya diminta untuk alamat connectornya sendiri.
#[test]
fn a_token_is_only_asked_for_this_address() {
    let read = |id: &str| {
        let document = json!({ "resource": id, "authorization_servers": ["https://masuk.catatan.example"] });
        Resource::read(&document, &address()).map(|resource| resource.id)
    };
    for own in [
        "https://mcp.catatan.example/v1/mcp",
        "https://mcp.catatan.example",
        "https://mcp.catatan.example/v1/",
    ] {
        assert_eq!(read(own).as_deref(), Ok(own));
    }
    for foreign in [
        "https://bank.example",
        "http://mcp.catatan.example",
        "https://mcp.catatan.example/v2",
        "https://mcp.catatan.example/v1/mc",
        "https://mcp.catatan.example:8443",
        "bukan alamat",
    ] {
        assert_eq!(read(foreign), Err(OauthError::Foreign), "{foreign}");
    }
    let bare =
        Resource::read(&json!({ "authorization_servers": ["https://m.example"] }), &address()).unwrap();
    assert_eq!(bare.id, "https://mcp.catatan.example/v1/mcp");
    assert_eq!(Resource::read(&json!({}), &address()), Err(OauthError::Unreadable));
    assert_eq!(Resource::of_origin(&address()).issuer, "https://mcp.catatan.example");
}

#[test]
fn an_issuer_must_be_itself_and_support_pkce() {
    let read = |change: fn(&mut Value)| {
        let mut document = issuer_document();
        change(&mut document);
        Issuer::read(&document, "https://masuk.catatan.example/").unwrap_err()
    };
    assert_eq!(read(|d| d["issuer"] = "https://lain.example".into()), OauthError::Foreign);
    assert_eq!(read(|d| d["code_challenge_methods_supported"] = json!(["plain"])), OauthError::NoPkce);
    assert_eq!(
        read(|d| drop(d.as_object_mut().unwrap().remove("code_challenge_methods_supported"))),
        OauthError::NoPkce
    );
    assert_eq!(read(|d| drop(d.as_object_mut().unwrap().remove("token_endpoint"))), OauthError::Unreadable);
}

#[test]
fn the_page_to_open_carries_everything_that_binds_the_answer() {
    let resource = Resource::read(
        &json!({ "authorization_servers": ["https://masuk.catatan.example"], "scopes_supported": ["baca"] }),
        &address(),
    )
    .unwrap();
    let scope = resource.scope(&Challenge::default(), &issuer());
    assert_eq!(scope.as_deref(), Some("baca offline_access"));
    let asked = Challenge { scope: Some("tulis".into()), ..Challenge::default() };
    assert_eq!(resource.scope(&asked, &issuer()).as_deref(), Some("tulis offline_access"));

    let client = Client { id: "cosmus-1".into(), secret: None };
    let redirect = "http://127.0.0.1:4321/callback";
    let open = |issuer: &Issuer| {
        authorize_url(issuer, &client, redirect, ("negara", "sidik"), &resource, scope.as_deref())
    };
    let url = open(&issuer()).unwrap();
    for part in [
        "https://masuk.catatan.example/izin?dari=mcp&response_type=code&client_id=cosmus-1",
        "redirect_uri=http%3A%2F%2F127.0.0.1%3A4321%2Fcallback",
        "state=negara&code_challenge=sidik&code_challenge_method=S256",
        "resource=https%3A%2F%2Fmcp.catatan.example%2Fv1%2Fmcp",
        "scope=baca+offline_access",
    ] {
        assert!(url.contains(part), "{part} tidak ada di {url}");
    }
    let mut filled = issuer();
    filled.authorize = "https://masuk.catatan.example/izin?state=milik-server".into();
    assert_eq!(open(&filled), Err(OauthError::Unreadable));
}

#[test]
fn forms_and_tokens_keep_their_secrets() {
    let client = Client::read(&json!({ "client_id": "c", "client_secret": "rahasia" })).unwrap();
    assert!(!format!("{client:?}").contains("rahasia\""));
    let form =
        exchange_form(&client, "kode", "pkce", "http://127.0.0.1:1/callback", "https://mcp.catatan.example");
    let of = |name: &str| form.iter().find(|(key, _)| *key == name).map(|(_, value)| value.as_str());
    assert_eq!(
        (of("code"), of("code_verifier"), of("client_secret")),
        (Some("kode"), Some("pkce"), Some("rahasia"))
    );
    assert_eq!(of("resource"), Some("https://mcp.catatan.example"));
    let form = refresh_form(&Client { id: "c".into(), secret: None }, "lama", "https://mcp.catatan.example");
    assert!(
        form.contains(&("grant_type", "refresh_token".into()))
            && form.iter().all(|(key, _)| *key != "client_secret")
    );
    assert_eq!(registration("http://127.0.0.1:1/callback", None)["token_endpoint_auth_method"], "none");
    assert_eq!(Client::read(&json!({ "client_id": "" })), Err(OauthError::Unreadable));

    let good =
        json!({ "access_token": "abc", "token_type": "bearer", "expires_in": 3600, "refresh_token": "def" });
    let tokens = Tokens::read(200, &good).unwrap();
    assert_eq!(
        (tokens.access.as_str(), tokens.refresh.as_deref(), tokens.lasts_s),
        ("abc", Some("def"), Some(3600))
    );
    let printed = format!("{tokens:?}");
    assert!(!printed.contains("abc") && !printed.contains("def"), "{printed}");
    assert_eq!(Tokens::read(400, &json!({ "error": "invalid_grant" })), Err(OauthError::Refused));
    assert_eq!(
        Tokens::read(200, &json!({ "access_token": "a", "token_type": "mac" })),
        Err(OauthError::Unreadable)
    );
}
