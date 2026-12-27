//! Listener loopback yang menunggu browser kembali dari ESAS, atau dari halaman masuk sebuah connector.
//!
//! Program lokal lain dapat mengirim apa saja ke port ini. Permintaan yang salah dijawab 400 dan login yang sah
//! tetap menunggu, sehingga tebakan tidak bisa membatalkannya. Aturannya di `docs/08-sso-integration.md`.

use std::{net::Ipv4Addr, sync::Arc, time::Duration};

use subtle::ConstantTimeEq;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::{Instant, sleep_until, timeout},
};
use url::form_urlencoded;

use crate::LoginError;

const MAX_REQUEST: usize = 8 * 1024;
const MAX_CONNECTIONS: usize = 20;
const CONNECTION_TIME: Duration = Duration::from_secs(5);

const PAGE: &str = "<!doctype html><html lang=\"id\"><meta charset=\"utf-8\"><title>COSMUS</title>\
<h1>Kembali ke COSMUS</h1><p>Hasil login tampil di sana. Tab ini boleh ditutup.</p></html>";

pub struct Callback {
    listener: TcpListener,
    host: String,
}

/// Penerbit yang menjawab, di `iss`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Named {
    /// Harus disebut.
    Always(String),
    /// Boleh tidak disebut, karena penerbitnya tidak berjanji menyebutnya. Bila disebut, harus sama.
    IfGiven(String),
}

struct Expected {
    host: String,
    state: String,
    issuer: Named,
}

type Answer = Result<String, LoginError>;

impl Callback {
    /// Mencoba port berurutan, hanya pada `127.0.0.1`.
    pub async fn listen(ports: &[u16]) -> Result<Self, LoginError> {
        for port in ports {
            if let Ok(listener) = TcpListener::bind((Ipv4Addr::LOCALHOST, *port)).await
                && let Ok(address) = listener.local_addr()
            {
                return Ok(Self { listener, host: address.to_string() });
            }
        }
        Err(LoginError::CallbackPortBusy)
    }

    pub fn redirect_uri(&self) -> String {
        format!("http://{}/callback", self.host)
    }

    /// Menunggu callback yang sah dan mengembalikan kodenya. Listener tertutup begitu fungsi ini selesai.
    pub async fn wait(self, state: String, issuer: String, limit: Duration) -> Answer {
        self.wait_for(state, Named::Always(issuer), limit).await
    }

    /// Seperti [`Self::wait`], untuk penerbit token connector.
    pub async fn wait_for(self, state: String, issuer: Named, limit: Duration) -> Answer {
        let expected = Arc::new(Expected { host: self.host, state, issuer });
        let deadline = Instant::now() + limit;
        let mut accepted = 0;
        let mut open = JoinSet::new();
        loop {
            if accepted == MAX_CONNECTIONS && open.is_empty() {
                return Err(LoginError::TooManyCallbacks);
            }
            tokio::select! {
                () = sleep_until(deadline) => return Err(LoginError::TimedOut),
                connection = self.listener.accept(), if accepted < MAX_CONNECTIONS => {
                    if let Ok((stream, _)) = connection {
                        accepted += 1;
                        open.spawn(serve(stream, expected.clone()));
                    }
                }
                Some(served) = open.join_next() => {
                    if let Ok(Some(answer)) = served {
                        return answer;
                    }
                }
            }
        }
    }
}

/// `None` berarti permintaan itu bukan callback untuk percobaan ini.
async fn serve(mut stream: TcpStream, expected: Arc<Expected>) -> Option<Answer> {
    timeout(CONNECTION_TIME, async {
        let answer = read_head(&mut stream).await.and_then(|head| parse(&head, &expected));
        let (status, page) = if answer.is_some() { ("200 OK", PAGE) } else { ("400 Bad Request", "") };
        let response = format!(
            "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
             Content-Security-Policy: default-src 'none'\r\nReferrer-Policy: no-referrer\r\n\
             Cache-Control: no-store\r\nConnection: close\r\n\r\n{page}",
            page.len()
        );
        // Callback yang sah tetap berlaku walaupun browser sudah menutup koneksinya.
        let _ = stream.write_all(response.as_bytes()).await;
        let _ = stream.shutdown().await;
        answer
    })
    .await
    .ok()
    .flatten()
}

async fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut bytes = Vec::new();
    loop {
        if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
            bytes.truncate(end);
            return String::from_utf8(bytes).ok();
        }
        let mut chunk = [0; 1024];
        let read = stream.read(&mut chunk).await.ok()?;
        if read == 0 || bytes.len() + read > MAX_REQUEST {
            return None;
        }
        bytes.extend_from_slice(&chunk[..read]);
    }
}

fn parse(head: &str, expected: &Expected) -> Option<Answer> {
    let mut lines = head.split("\r\n");
    let query = lines.next()?.strip_prefix("GET /callback?")?.strip_suffix(" HTTP/1.1")?;

    let mut hosts = lines.filter_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("host").then(|| value.trim())
    });
    if hosts.next() != Some(&expected.host) || hosts.next().is_some() {
        return None;
    }

    let [mut state, mut issuer, mut code, mut error] = [None, None, None, None];
    for (name, value) in form_urlencoded::parse(query.as_bytes()) {
        let slot = match &*name {
            "state" => &mut state,
            "iss" => &mut issuer,
            "code" => &mut code,
            "error" => &mut error,
            _ => continue,
        };
        if slot.replace(value.into_owned()).is_some() {
            return None;
        }
    }
    let same_state = bool::from(state?.as_bytes().ct_eq(expected.state.as_bytes()));
    let same_issuer = match &expected.issuer {
        Named::Always(own) => issuer? == *own,
        Named::IfGiven(own) => issuer.is_none_or(|issuer| issuer == *own),
    };
    if !same_state || !same_issuer {
        return None;
    }
    match (code, error) {
        (Some(code), None) => Some(Ok(code)),
        (None, Some(error)) if error == "access_denied" => Some(Err(LoginError::NoAccess)),
        (None, Some(_)) => Some(Err(LoginError::Refused)),
        _ => None,
    }
}
