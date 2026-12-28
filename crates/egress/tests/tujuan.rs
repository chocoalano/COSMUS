//! Bagian "Jaringan" di docs/06-security.md untuk tujuan pertama, yaitu issuer ESAS.

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpListener},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use cosmus_egress::{Build, Egress, EgressError, Issuer, Limits};
use http::Request;

/// Server HTTP satu jawaban. `None` berarti koneksi ditutup setelah permintaan diterima.
struct Server {
    addr: SocketAddr,
    connections: Arc<AtomicUsize>,
}

fn serve(answer: Option<String>, delay: Duration) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let connections = Arc::new(AtomicUsize::new(0));
    let seen = connections.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.unwrap();
            seen.fetch_add(1, Ordering::SeqCst);
            let _ = stream.read(&mut [0; 4096]);
            thread::sleep(delay);
            if let Some(answer) = &answer {
                let _ = stream.write_all(answer.as_bytes());
            }
        }
    });
    Server { addr, connections }
}

fn ok(body: &str) -> Option<String> {
    Some(format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()))
}

fn get(url: impl AsRef<str>) -> Request<Vec<u8>> {
    Request::get(url.as_ref()).body(Vec::new()).unwrap()
}

fn egress(server: &Server, offline: bool) -> Egress {
    let issuer = Issuer::parse(&format!("http://{}", server.addr), Build::Development).unwrap();
    let limits =
        Limits { connect: Duration::from_millis(300), total: Duration::from_millis(600), body: 1000 };
    Egress::new(issuer, offline, limits).unwrap()
}

#[test]
fn a_release_build_accepts_only_an_https_issuer() {
    for (url, accepted) in [
        ("https://esas.contoh", true),
        ("https://esas.contoh:8443", true),
        ("http://esas.contoh", false),
        ("http://localhost:8000", false),
        ("http://127.0.0.1:8000", false),
        ("https://pengguna:sandi@esas.contoh", false),
        ("https://esas.contoh/?a=1", false),
        ("https://esas.contoh/#a", false),
        ("https://esas.contoh/", false),
        ("ftp://esas.contoh", false),
        ("file:///etc/passwd", false),
        ("", false),
    ] {
        assert_eq!(Issuer::parse(url, Build::Release).is_ok(), accepted, "{url}");
    }
}

#[test]
fn a_development_build_accepts_plain_http_only_inside_the_local_network() {
    for (url, accepted) in [
        ("http://localhost:8000", true),
        ("http://127.0.0.1:8000", true),
        ("http://[::1]:8000", true),
        ("http://192.168.0.10:8000", true),
        ("http://10.0.0.5", true),
        ("http://172.16.0.1", true),
        ("http://172.32.0.1", false),
        ("http://8.8.8.8", false),
        ("http://esas.contoh", false),
        ("http://localhost.contoh:8000", false),
        ("http://192.168.0.10.contoh", false),
        ("http://169.254.169.254", false),
        ("https://esas.contoh", true),
    ] {
        assert_eq!(Issuer::parse(url, Build::Development).is_ok(), accepted, "{url}");
    }
}

/// Pemilik bisa mengizinkan satu alamat publik tanpa TLS. Alamat lain, juga yang mirip, tetap ditolak.
#[test]
fn a_development_build_accepts_the_one_public_http_issuer_the_owner_named() {
    let named = "http://203.0.113.7:30005";
    for (url, accepted) in [
        (named, true),
        ("http://203.0.113.7:30006", false),
        ("http://203.0.113.7", false),
        ("http://203.0.113.70:30005", false),
        ("http://esas.contoh:30005", false),
        ("https://esas.contoh", true),
        ("http://localhost:8000", true),
    ] {
        assert_eq!(Issuer::parse_allowing(url, Build::Development, Some(named)).is_ok(), accepted, "{url}");
    }
}

/// Menyebutkan alamat hanya membuka `http`. Bentuk alamat dan skema lain tidak ikut longgar.
#[test]
fn naming_an_issuer_does_not_excuse_its_shape() {
    for url in [
        "http://203.0.113.7:30005/",
        "http://203.0.113.7:30005/masuk",
        "http://pengguna:sandi@203.0.113.7:30005",
        "ftp://203.0.113.7",
        "",
    ] {
        assert!(Issuer::parse_allowing(url, Build::Development, Some(url)).is_err(), "{url}");
    }
}

#[test]
fn a_release_build_refuses_plain_http_even_when_named() {
    let named = "http://203.0.113.7:30005";
    assert!(Issuer::parse_allowing(named, Build::Release, Some(named)).is_err());
}

#[tokio::test]
async fn a_request_to_the_issuer_is_answered() {
    let server = serve(ok("halo"), Duration::ZERO);
    let answer =
        egress(&server, false).to_issuer(get(format!("http://{}/a?b=c", server.addr))).await.unwrap();
    assert_eq!((answer.status().as_u16(), answer.body().as_slice()), (200, b"halo".as_slice()));
}

#[tokio::test]
async fn any_other_destination_is_refused_without_connecting() {
    let issuer = serve(ok(""), Duration::ZERO);
    let other = serve(ok(""), Duration::ZERO);
    let egress = egress(&issuer, false);
    for url in [
        format!("http://{}/", other.addr),
        format!("http://localhost:{}/", issuer.addr.port()),
        format!("https://{}/", issuer.addr),
        format!("http://x@{}/", issuer.addr),
        "http://169.254.169.254/latest/meta-data".to_owned(),
        "/relatif".to_owned(),
    ] {
        assert_eq!(egress.to_issuer(get(&url)).await.unwrap_err(), EgressError::NotAllowed, "{url}");
    }
    assert_eq!(issuer.connections.load(Ordering::SeqCst) + other.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn forced_offline_closes_even_the_issuer() {
    let server = serve(ok(""), Duration::ZERO);
    let result = egress(&server, true).to_issuer(get(format!("http://{}/", server.addr))).await;
    assert_eq!(result.unwrap_err(), EgressError::Offline);
    assert_eq!(server.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn a_redirect_is_returned_and_never_followed() {
    let elsewhere = serve(ok("tercuri"), Duration::ZERO);
    let redirect = format!(
        "HTTP/1.1 302 Found\r\nLocation: http://{}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        elsewhere.addr
    );
    let server = serve(Some(redirect), Duration::ZERO);
    let answer = egress(&server, false).to_issuer(get(format!("http://{}/", server.addr))).await.unwrap();
    assert_eq!(answer.status().as_u16(), 302);
    assert_eq!(elsewhere.connections.load(Ordering::SeqCst), 0);
}

#[tokio::test]
async fn an_oversized_answer_is_dropped() {
    let exact = serve(ok(&"x".repeat(1000)), Duration::ZERO);
    let too_big = serve(ok(&"x".repeat(1001)), Duration::ZERO);
    let ask = |server: &Server| (egress(server, false), get(format!("http://{}/", server.addr)));
    let (client, request) = ask(&exact);
    assert_eq!(client.to_issuer(request).await.unwrap().body().len(), 1000);
    let (client, request) = ask(&too_big);
    assert_eq!(client.to_issuer(request).await.unwrap_err(), EgressError::TooLarge);
}

/// Refresh token dan kode login hanya boleh dikirim ulang bila pasti belum terkirim.
#[tokio::test]
async fn a_failure_says_whether_the_request_may_have_arrived() {
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    let nobody = Server { addr: closed, connections: Arc::default() };
    let result = egress(&nobody, false).to_issuer(get(format!("http://{closed}/"))).await;
    assert_eq!(result.unwrap_err(), EgressError::NotSent);

    let hangs_up = serve(None, Duration::ZERO);
    let result = egress(&hangs_up, false).to_issuer(get(format!("http://{}/", hangs_up.addr))).await;
    assert_eq!(result.unwrap_err(), EgressError::Uncertain);

    let started = Instant::now();
    let silent = serve(ok(""), Duration::from_secs(5));
    let result = egress(&silent, false).to_issuer(get(format!("http://{}/", silent.addr))).await;
    assert_eq!(result.unwrap_err(), EgressError::Uncertain);
    assert!(started.elapsed() < Duration::from_secs(3));
}

/// Koneksi yang disimpan bisa mati saat laptop tidur. Permintaan lewat koneksi mati tampak "tidak pasti", dan
/// refresh token yang tidak pasti memaksa login ulang.
#[tokio::test]
async fn every_request_opens_a_new_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let connections = Arc::new(AtomicUsize::new(0));
    let seen = connections.clone();
    thread::spawn(move || {
        for stream in listener.incoming() {
            seen.fetch_add(1, Ordering::SeqCst);
            let mut stream = stream.unwrap();
            thread::spawn(move || {
                // Server menawarkan koneksi tetap terbuka.
                while stream.read(&mut [0; 4096]).is_ok_and(|n| n > 0) {
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok");
                }
            });
        }
    });
    let egress = egress(&Server { addr, connections: connections.clone() }, false);
    for _ in 0..3 {
        egress.to_issuer(get(format!("http://{addr}/a"))).await.unwrap();
    }
    assert_eq!(connections.load(Ordering::SeqCst), 3);
}
