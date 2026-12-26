//! Bagian "Jaringan" di docs/06-security.md untuk provider cloud. AC-07, AC-37.

#[path = "common/penyedia.rs"]
mod common;

use std::{
    net::{IpAddr, TcpListener},
    time::{Duration, Instant},
};

use common::{Provider as Fake, Script};
use cosmus_approval::{EgressGates, EgressPermit, EgressScope, authorize_egress};
use cosmus_domain::{
    address::BaseUrl,
    work::{Provider, Region},
};
use cosmus_egress::{Credential, Destination, EgressError, Limits, Parcel, ProviderEgress, is_public};
use secrecy::SecretString;

const LIMITS: Limits =
    Limits { connect: Duration::from_millis(500), total: Duration::from_millis(600), body: 1000 };

fn permit(digest: [u8; 32]) -> EgressPermit {
    let open = |_: &EgressScope| Ok(());
    authorize_egress(
        &EgressGates { session: &open, dispatch: &open },
        EgressScope { run_id: "r".into(), digest },
    )
    .unwrap()
}

fn openai() -> Destination {
    Destination::new(Provider::OpenAi, None, None).unwrap()
}

/// Layanan yang kompatibel dengan OpenAI di alamat pilihan pengguna.
fn compatible(base: &str) -> Destination {
    Destination::new(Provider::Compatible, None, Some(BaseUrl::parse(base).unwrap())).unwrap()
}

fn parcel(body: &str) -> Parcel {
    Parcel::new(openai(), "/v1/responses", None, &[("x-versi", "1")], body.into())
}

fn key() -> SecretString {
    SecretString::from("kunci-uji")
}

fn bearer(secret: &SecretString) -> Credential<'_> {
    Credential { header: "authorization", prefix: "Bearer ", secret }
}

#[test]
fn every_provider_has_one_fixed_address() {
    let host = |provider, region| Destination::new(provider, region, None).map(|to| to.host().to_owned());
    for (provider, expected) in [
        (Provider::OpenAi, "api.openai.com"),
        (Provider::Anthropic, "api.anthropic.com"),
        (Provider::Gemini, "generativelanguage.googleapis.com"),
        (Provider::DeepSeek, "api.deepseek.com"),
    ] {
        assert_eq!(host(provider, None).unwrap(), expected);
        assert_eq!(host(provider, Some(Region::Singapore)), Err(EgressError::NotAllowed));
    }
    assert_eq!(host(Provider::QwenCloud, None), Err(EgressError::NotAllowed));
    for region in Region::ALL {
        let expected = format!("{}.maas.qwencloudapi.com", region.as_str());
        assert_eq!(host(Provider::QwenCloud, Some(*region)).unwrap(), expected);
    }
}

/// T78, T80: hanya layanan yang kompatibel yang membawa alamat sendiri, dan alamatnya bukan pengganti alamat provider.
#[test]
fn only_a_compatible_service_brings_its_own_address() {
    assert_eq!(compatible("https://ai.contoh.com/v1").host(), "ai.contoh.com");
    assert_eq!(compatible("https://ai.contoh.com:8443/v1").host(), "ai.contoh.com:8443");
    let base = || Some(BaseUrl::parse("https://ai.contoh.com/v1").unwrap());
    for provider in Provider::ALL {
        for region in [None, Some(Region::Singapore)] {
            let is_allowed = *provider == Provider::Compatible && region.is_none();
            assert_eq!(
                Destination::new(*provider, region, base()).is_ok(),
                is_allowed,
                "{provider:?} {region:?}"
            );
        }
    }
    assert_eq!(Destination::new(Provider::Compatible, None, None).unwrap_err(), EgressError::NotAllowed);
}

#[test]
fn the_digest_covers_everything_but_the_key() {
    let base = parcel("isi").digest();
    assert_eq!(base, parcel("isi").digest());
    let anthropic = Destination::new(Provider::Anthropic, None, None).unwrap();
    let singapore = Destination::new(Provider::QwenCloud, Some(Region::Singapore), None).unwrap();
    let tokyo = Destination::new(Provider::QwenCloud, Some(Region::Tokyo), None).unwrap();
    let headers: &[(&str, &str)] = &[("x-versi", "1")];
    let others = [
        parcel("isi "),
        parcel(""),
        Parcel::new(openai(), "/v1/response", None, headers, "sisi".into()),
        Parcel::new(openai(), "/v1/responses", Some("alt=sse"), headers, "isi".into()),
        Parcel::new(openai(), "/v1/responses", None, &[("x-versi", "2")], "isi".into()),
        Parcel::new(openai(), "/v1/responses", None, &[], "isi".into()),
        Parcel::new(anthropic, "/v1/responses", None, headers, "isi".into()),
        Parcel::new(singapore, "/v1/responses", None, headers, "isi".into()),
        Parcel::new(tokyo, "/v1/responses", None, headers, "isi".into()),
        Parcel::new(compatible("https://ai.contoh.com"), "/v1/responses", None, headers, "isi".into()),
        Parcel::new(compatible("https://ai.contoh.com:8443"), "/v1/responses", None, headers, "isi".into()),
        Parcel::new(compatible("https://ai.c0ntoh.com"), "/v1/responses", None, headers, "isi".into()),
    ];
    let mut digests: Vec<_> = others.iter().map(Parcel::digest).chain([base]).collect();
    digests.sort_unstable();
    digests.dedup();
    assert_eq!(digests.len(), others.len() + 1);
}

#[tokio::test]
async fn an_approved_parcel_arrives_as_it_was_approved() {
    let provider = Fake::answering([Script::json(200, "baik")]);
    let egress = ProviderEgress::reaching(provider.base(), false, LIMITS).unwrap();
    let parcel = parcel("{\"a\":1}");
    let key = key();
    let mut answer = egress.send(permit(parcel.digest()), &parcel, bearer(&key)).await.unwrap();
    assert_eq!((answer.status(), answer.chunk().await.unwrap().unwrap()), (200, b"baik".to_vec()));
    assert_eq!(answer.chunk().await.unwrap(), None);
    let seen = &provider.seen()[0];
    assert_eq!(
        (seen.method.as_str(), seen.target.as_str(), seen.text()),
        ("POST", "/v1/responses", "{\"a\":1}".into())
    );
    assert_eq!(seen.headers["authorization"], "Bearer kunci-uji");
    assert_eq!(
        (seen.headers["x-versi"].as_str(), seen.headers["content-type"].as_str()),
        ("1", "application/json")
    );
}

#[tokio::test]
async fn a_changed_parcel_never_leaves_the_device() {
    let provider = Fake::answering([Script::json(200, "")]);
    let egress = ProviderEgress::reaching(provider.base(), false, LIMITS).unwrap();
    let key = key();
    let approved = permit(parcel("yang disetujui").digest());
    let result = egress.send(approved, &parcel("yang lain"), bearer(&key)).await;
    assert_eq!(result.unwrap_err(), EgressError::NotApproved);
    assert_eq!(provider.connections(), 0);
}

#[tokio::test]
async fn forced_offline_closes_every_provider() {
    let provider = Fake::answering([Script::json(200, "")]);
    let egress = ProviderEgress::reaching(provider.base(), true, LIMITS).unwrap();
    let (parcel, key) = (parcel("isi"), key());
    let sent = egress.send(permit(parcel.digest()), &parcel, bearer(&key)).await;
    assert_eq!(sent.unwrap_err(), EgressError::Offline);
    let asked = egress.look_up(openai(), "/v1/models/a", &[], bearer(&key)).await;
    assert_eq!(asked.unwrap_err(), EgressError::Offline);
    assert_eq!(provider.connections(), 0);
}

/// T41.
#[tokio::test]
async fn a_look_up_carries_no_content() {
    let provider = Fake::answering([Script::json(200, "{}")]);
    let egress = ProviderEgress::reaching(provider.base(), false, LIMITS).unwrap();
    let key = key();
    egress.look_up(openai(), "/v1/models/gpt-6-luna", &[("x-versi", "1")], bearer(&key)).await.unwrap();
    let seen = &provider.seen()[0];
    assert_eq!((seen.method.as_str(), seen.target.as_str()), ("GET", "/v1/models/gpt-6-luna"));
    assert!(seen.body.is_empty());
}

/// Proxy dari environment akan melihat alamat, dan pada HTTP juga isinya. Dijalankan di proses sendiri karena
/// environment dibaca dari proses.
#[test]
#[expect(clippy::disallowed_types, reason = "menjalankan tes ini lagi dengan environment lain")]
fn a_proxy_from_the_environment_is_ignored() {
    const BASE: &str = "COSMUS_TES_PENYEDIA";
    if let Ok(base) = std::env::var(BASE) {
        let egress = ProviderEgress::reaching(base.parse().unwrap(), false, LIMITS).unwrap();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let key = key();
        let answer = runtime.block_on(egress.look_up(openai(), "/v1/models/a", &[], bearer(&key)));
        assert_eq!(answer.unwrap().status(), 200);
        return;
    }
    let (provider, proxy) =
        (Fake::answering([Script::json(200, "{}")]), Fake::answering([Script::json(502, "{}")]));
    let mut again = std::process::Command::new(std::env::current_exe().unwrap());
    again.args(["--exact", "a_proxy_from_the_environment_is_ignored"]).env(BASE, provider.base().as_str());
    for name in ["HTTP_PROXY", "http_proxy", "HTTPS_PROXY", "ALL_PROXY", "all_proxy"] {
        again.env(name, proxy.base().as_str());
    }
    let passed = again.env_remove("NO_PROXY").env_remove("no_proxy").output().unwrap().status.success();
    assert_eq!((passed, provider.connections(), proxy.connections()), (true, 1, 0));
}

#[tokio::test]
async fn a_redirect_does_not_carry_the_key_elsewhere() {
    let elsewhere = Fake::answering([Script::json(200, "tercuri")]);
    let redirect = Script::json(307, "").header("location", elsewhere.base().as_str());
    let provider = Fake::answering([redirect]);
    let egress = ProviderEgress::reaching(provider.base(), false, LIMITS).unwrap();
    let (parcel, key) = (parcel("isi"), key());
    let answer = egress.send(permit(parcel.digest()), &parcel, bearer(&key)).await.unwrap();
    assert_eq!((answer.status(), elsewhere.connections()), (307, 0));
}

/// T37, T79. Nama provider atau alamat dasar yang diarahkan ke perangkat ini atau jaringan kantor.
#[tokio::test]
async fn a_provider_name_that_leads_to_a_private_address_is_refused() {
    let trap = TcpListener::bind("127.0.0.1:0").unwrap();
    trap.set_nonblocking(true).unwrap();
    let here = trap.local_addr().unwrap();
    let public = "203.1.113.9:443".parse().unwrap();
    for addresses in [vec![here], vec![public, here], vec![]] {
        let egress = ProviderEgress::resolving(addresses.clone(), LIMITS).unwrap();
        let (parcel, key) = (parcel("isi"), key());
        let result = egress.send(permit(parcel.digest()), &parcel, bearer(&key)).await;
        let expected = if addresses.is_empty() { EgressError::NotSent } else { EgressError::Blocked };
        assert_eq!(result.unwrap_err(), expected, "{addresses:?}");
        for to in [openai(), compatible("https://ai.contoh.com/v1"), compatible("https://ai.contoh.com:8443")]
        {
            let asked = egress.look_up(to, "/v1/models/a", &[], bearer(&key)).await;
            assert_eq!(asked.unwrap_err(), expected);
        }
    }
    assert!(trap.accept().is_err(), "tidak ada koneksi yang dibuka");
}

#[test]
fn only_public_addresses_count_as_a_provider() {
    for (address, expected) in [
        ("104.18.7.192", true),
        ("2606:4700::6812:7c0", true),
        ("64:ff9b::6812:7c0", true),
        ("0.0.0.0", false),
        ("10.0.0.5", false),
        ("100.64.0.1", false),
        ("127.0.0.1", false),
        ("169.254.169.254", false),
        ("172.16.0.1", false),
        ("192.0.0.8", false),
        ("192.0.2.1", false),
        ("192.168.0.10", false),
        ("198.18.0.1", false),
        ("198.51.100.1", false),
        ("203.0.113.1", false),
        ("224.0.0.1", false),
        ("240.0.0.1", false),
        ("255.255.255.255", false),
        ("::", false),
        ("::1", false),
        ("::ffff:127.0.0.1", false),
        ("::ffff:104.18.7.192", true),
        ("64:ff9b::7f00:1", false),
        ("2002:7f00:1::", false),
        ("2001:0:4136:e378:8000:63bf:3fff:fdd2", false),
        ("2001:db8::1", false),
        ("fc00::1", false),
        ("fe80::1", false),
        ("ff02::1", false),
    ] {
        assert_eq!(is_public(address.parse::<IpAddr>().unwrap()), expected, "{address}");
    }
}

/// T38.
#[tokio::test]
async fn an_endless_or_oversized_answer_is_cut_off() {
    let (parcel, key) = (parcel("isi"), key());
    let ask = async |script: Script| {
        let provider = Fake::answering([script]);
        let egress = ProviderEgress::reaching(provider.base(), false, LIMITS).unwrap();
        let mut answer = egress.send(permit(parcel.digest()), &parcel, bearer(&key)).await?;
        let mut size = 0;
        while let Some(chunk) = answer.chunk().await? {
            size += chunk.len();
        }
        Ok::<_, EgressError>(size)
    };
    let hundred = "x".repeat(100);
    assert_eq!(ask(Script::stream(&[&*hundred; 10])).await, Ok(1000));
    assert_eq!(ask(Script::stream(&[&*hundred; 11])).await, Err(EgressError::TooLarge));

    let started = Instant::now();
    let slow = Script::stream(&["x"; 100]).slow(Duration::from_millis(100));
    assert_eq!(ask(slow).await, Err(EgressError::TimedOut));
    assert!(started.elapsed() < Duration::from_secs(3));
    assert_eq!(ask(Script::stream(&["x"]).cut()).await, Err(EgressError::Uncertain));
}

#[tokio::test]
async fn an_unreachable_provider_received_nothing() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let base = format!("http://{closed}").parse().unwrap();
    let egress = ProviderEgress::reaching(base, false, LIMITS).unwrap();
    let (parcel, key) = (parcel("isi"), key());
    let result = egress.send(permit(parcel.digest()), &parcel, bearer(&key)).await;
    assert_eq!(result.unwrap_err(), EgressError::NotSent);
}

/// Kunci dengan baris baru bisa menyisipkan header lain.
#[tokio::test]
async fn a_key_that_does_not_fit_in_a_header_is_refused() {
    let provider = Fake::answering([Script::json(200, "")]);
    let egress = ProviderEgress::reaching(provider.base(), false, LIMITS).unwrap();
    let (parcel, key) = (parcel("isi"), SecretString::from("a\r\nx: b"));
    let result = egress.send(permit(parcel.digest()), &parcel, bearer(&key)).await;
    assert_eq!(result.unwrap_err(), EgressError::NotAllowed);
    assert_eq!(provider.connections(), 0);
}
