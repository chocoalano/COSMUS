//! Unduhan model dan jalur ke runtime lokal. Server di sini palsu. AC-09, AC-39, T42, T43.

#[path = "common/penyedia.rs"]
mod common;

use std::time::Duration;

use common::{Provider as Fake, Script};
use cosmus_egress::{EgressError, HubEgress, HubError, HubFile, is_hub};
use url::Url;

const REVISION: &str = "0123456789abcdef0123456789abcdef01234567";
const DIGEST: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
const PATH: &str = "/uji/model-GGUF/resolve/0123456789abcdef0123456789abcdef01234567/model.gguf";
const SILENCE: Duration = Duration::from_millis(400);

fn file() -> HubFile {
    HubFile::new("uji/model-GGUF", REVISION, "model.gguf", DIGEST, 10).unwrap()
}

/// Jawaban pertama Hugging Face: alamat unduhan, ukuran, dan hash filenya.
fn pointer(location: &str) -> Script {
    Script { status: 302, parts: vec![], ..Script::stream(&[]) }
        .header("location", location)
        .header("x-linked-etag", &format!("\"{DIGEST}\""))
        .header("x-linked-size", "10")
}

fn content(parts: &[&str]) -> Script {
    Script::stream(parts)
}

fn part(parts: &[&str], range: &str) -> Script {
    Script { status: 206, ..content(parts) }.header("content-range", range)
}

fn hub(fake: &Fake) -> HubEgress {
    HubEgress::reaching(fake.base(), false, SILENCE).unwrap()
}

async fn fetch(fake: &Fake, from: u64) -> Result<(u64, String), HubError> {
    let mut download = hub(fake).open(&file(), from).await?;
    let mut text = Vec::new();
    while let Some(chunk) = download.chunk().await? {
        text.extend(chunk);
    }
    Ok((download.starts_at(), String::from_utf8(text).unwrap()))
}

#[tokio::test]
async fn a_known_file_is_fetched_without_telling_who_asks() {
    let fake = Fake::answering([pointer("/isi?tanda=1"), content(&["01234", "56789"])]);
    assert_eq!(fetch(&fake, 0).await, Ok((0, "0123456789".into())));
    let seen = fake.seen();
    assert_eq!(seen.iter().map(|seen| seen.target.as_str()).collect::<Vec<_>>(), [PATH, "/isi?tanda=1"]);
    for request in seen {
        assert_eq!((request.method.as_str(), request.body.len()), ("GET", 0));
        let mut headers: Vec<_> = request.headers.keys().map(String::as_str).collect();
        headers.sort_unstable();
        assert_eq!(headers, ["accept", "host", "user-agent"]);
        assert!(request.headers["user-agent"].starts_with("COSMUS/"));
    }
}

#[tokio::test]
async fn an_interrupted_download_continues_where_it_stopped() {
    let fake = Fake::answering([pointer("/isi"), part(&["6789"], "bytes 6-9/10")]);
    assert_eq!(fetch(&fake, 6).await, Ok((6, "6789".into())));
    assert_eq!(fake.seen()[1].headers["range"], "bytes=6-");
}

/// Server yang mengabaikan Range mengirim semuanya. Menyambungnya di belakang file lama akan merusak isinya.
#[tokio::test]
async fn a_server_that_cannot_continue_starts_over() {
    let fake = Fake::answering([pointer("/isi"), content(&["0123456789"])]);
    assert_eq!(fetch(&fake, 6).await, Ok((0, "0123456789".into())));
}

#[tokio::test]
async fn a_file_that_differs_from_the_catalog_is_never_fetched() {
    let other = DIGEST.replace('e', "a");
    let bare = Script { status: 302, ..Script::stream(&[]) }.header("location", "/isi");
    for (what, first, expected) in [
        (
            "hash lain",
            bare.clone().header("x-linked-etag", &other).header("x-linked-size", "10"),
            HubError::Changed,
        ),
        (
            "ukuran lain",
            bare.clone().header("x-linked-etag", DIGEST).header("x-linked-size", "11"),
            HubError::Changed,
        ),
        ("tanpa hash", bare.header("x-linked-size", "10"), HubError::Unexpected),
    ] {
        let fake = Fake::answering([first, content(&["0123456789"])]);
        assert_eq!(fetch(&fake, 0).await, Err(expected), "{what}");
        assert_eq!(fake.seen().len(), 1, "{what}: isinya tidak boleh diminta");
    }
}

#[tokio::test]
async fn refusals_from_the_hub_are_told_apart() {
    for (status, expected) in [
        (401, HubError::Gated),
        (403, HubError::Gated),
        (404, HubError::Missing),
        (429, HubError::Busy),
        (503, HubError::Busy),
        (200, HubError::Unexpected),
    ] {
        let fake = Fake::answering([Script { status, ..Script::stream(&["<html>"]) }]);
        assert_eq!(fetch(&fake, 0).await, Err(expected), "{status}");
    }
}

#[tokio::test]
async fn a_redirect_elsewhere_is_not_followed() {
    let trap = Fake::answering([content(&["0123456789"])]);
    for location in [
        format!("{}isi", trap.base()),
        "http://us.aws.cdn.hf.co/isi".into(),
        "https://hf.co.contoh.com/isi".into(),
        "https://169.254.169.254/latest".into(),
        "file:///etc/passwd".into(),
    ] {
        let fake = Fake::answering([pointer(&location)]);
        let refused = Err(HubError::Egress(EgressError::NotAllowed));
        assert_eq!(fetch(&fake, 0).await, refused, "{location}");
    }
    assert_eq!(trap.connections(), 0);

    let circle = Fake::answering([pointer("/lagi")]);
    assert_eq!(fetch(&circle, 0).await, Err(HubError::Unexpected));
    assert!(circle.seen().len() < 6, "{}", circle.seen().len());
}

#[test]
fn only_hugging_face_over_plain_https_is_a_hub() {
    let is = |text: &str| is_hub(&Url::parse(text).unwrap());
    for good in
        ["https://huggingface.co/x", "https://us.aws.cdn.hf.co/x?y=1", "https://cdn-lfs.huggingface.co/x"]
    {
        assert!(is(good), "{good}");
    }
    for bad in [
        "http://huggingface.co/x",
        "https://huggingface.co:8443/x",
        "https://kunci@huggingface.co/x",
        "https://huggingface.co@contoh.com/x",
        "https://xhuggingface.co/x",
        "https://xhf.co/x",
        "https://huggingface.co.contoh.com/x",
        "https://127.0.0.1/x",
    ] {
        assert!(!is(bad), "{bad}");
    }
}

#[tokio::test]
async fn a_wrong_range_or_size_is_refused() {
    let fake = Fake::answering([pointer("/isi"), part(&["6789"], "bytes 5-9/10")]);
    assert_eq!(fetch(&fake, 6).await, Err(HubError::Unexpected));
    let fake = Fake::answering([pointer("/isi"), content(&["01234"]).header("content-length", "5")]);
    assert_eq!(fetch(&fake, 0).await, Err(HubError::Changed));
    let fake = Fake::answering([pointer("/isi"), content(&["0123456789", "lebih"])]);
    assert_eq!(fetch(&fake, 0).await, Err(HubError::Egress(EgressError::TooLarge)));
}

/// Potongan yang hilang tidak boleh dianggap selesai.
#[tokio::test]
async fn a_short_or_silent_download_is_an_error() {
    let fake = Fake::answering([pointer("/isi"), content(&["01234"])]);
    assert_eq!(fetch(&fake, 0).await, Err(HubError::Egress(EgressError::Uncertain)));
    let fake = Fake::answering([pointer("/isi"), content(&["01234"]).cut()]);
    assert_eq!(fetch(&fake, 0).await, Err(HubError::Egress(EgressError::Uncertain)));
    let fake = Fake::answering([pointer("/isi"), content(&["01234", "56789"]).slow(SILENCE * 3)]);
    assert_eq!(fetch(&fake, 0).await, Err(HubError::Egress(EgressError::TimedOut)));
}

#[tokio::test]
async fn forced_offline_opens_no_connection() {
    let fake = Fake::answering([pointer("/isi")]);
    let hub = HubEgress::reaching(fake.base(), true, SILENCE).unwrap();
    assert_eq!(hub.open(&file(), 0).await.unwrap_err(), HubError::Egress(EgressError::Offline));
    assert_eq!(fake.connections(), 0);
}

#[test]
fn a_file_that_is_not_pinned_cannot_be_named() {
    let new = |repo, revision, file, digest, size| HubFile::new(repo, revision, file, digest, size);
    assert!(new("uji/model", REVISION, "m.gguf", DIGEST, 1).is_ok());
    for (what, bad) in [
        ("cabang", new("uji/model", "main", "m.gguf", DIGEST, 1)),
        ("tanpa pemilik", new("model", REVISION, "m.gguf", DIGEST, 1)),
        ("naik folder", new("../model", REVISION, "m.gguf", DIGEST, 1)),
        ("path di nama", new("uji/model", REVISION, "a/m.gguf", DIGEST, 1)),
        ("query di nama", new("uji/model", REVISION, "m.gguf?x=1", DIGEST, 1)),
        ("hash pendek", new("uji/model", REVISION, "m.gguf", "ab", 1)),
        ("kosong", new("uji/model", REVISION, "m.gguf", DIGEST, 0)),
    ] {
        assert_eq!(bad, Err(EgressError::NotAllowed), "{what}");
    }
}

#[cfg(unix)]
mod runtime {
    use std::sync::{Arc, atomic::AtomicBool};

    use cosmus_egress::RuntimeEgress;
    use secrecy::SecretString;

    use super::*;

    #[tokio::test]
    async fn the_runtime_is_reached_only_through_its_socket() {
        let dir = tempfile::tempdir().unwrap();
        let socket = dir.path().join("r.sock");
        let egress = RuntimeEgress::new(&socket, &SecretString::from("kunci-uji")).unwrap();
        assert_eq!(egress.get("/health").await.unwrap_err(), EgressError::NotSent);

        let fake = Fake::on_socket(&socket, Arc::new(AtomicBool::new(true)));
        fake.route("/health", Script::json(200, "{}"));
        fake.route("/isi", Script::json(200, "halo"));
        assert_eq!(egress.get("/health").await.unwrap().status(), 200);
        let mut answer = egress.post("/isi", "{\"a\":1}".into()).await.unwrap();
        assert_eq!(answer.chunk().await.unwrap().unwrap(), b"halo");
        let seen = &fake.seen()[1];
        assert_eq!((seen.method.as_str(), seen.text().as_str()), ("POST", "{\"a\":1}"));
        assert_eq!(seen.headers["authorization"], "Bearer kunci-uji");
    }
}
