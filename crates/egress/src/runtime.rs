//! Jalur ke runtime GGUF di perangkat ini, hanya lewat Unix socket miliknya, juga di Windows. Tidak ada alamat IP yang
//! terlibat, jadi paksa offline tidak menutupnya.

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod windows;

use std::{path::Path, time::Duration};

use http::{
    HeaderValue, Method, Request,
    header::{AUTHORIZATION, CONTENT_TYPE, HOST},
};
use secrecy::{ExposeSecret, SecretString};

#[cfg(unix)]
use self::unix::Line;
#[cfg(windows)]
use self::windows::Line;
use crate::{EgressError, provider::Answer};

/// Satu jawaban terpanjang dalam bentuk SSE masih jauh di bawah ini.
const ANSWER_BYTES: usize = 16 << 20;
const CONNECT_TIME: Duration = Duration::from_secs(5);
/// Tidak pernah dicari di DNS, karena sambungannya selalu ke socket.
const NAME: &str = "runtime.invalid";

pub struct RuntimeEgress {
    line: Line,
    authorization: HeaderValue,
}

impl RuntimeEgress {
    pub fn new(socket: &Path, key: &SecretString) -> Result<Self, EgressError> {
        let mut authorization = HeaderValue::from_str(&format!("Bearer {}", key.expose_secret()))
            .map_err(|_| EgressError::NotAllowed)?;
        authorization.set_sensitive(true);
        Ok(Self { line: Line::to(socket)?, authorization })
    }

    pub async fn get(&self, path: &'static str) -> Result<Answer, EgressError> {
        self.execute(Method::GET, path, String::new()).await
    }

    /// `body` adalah JSON.
    pub async fn post(&self, path: &'static str, body: String) -> Result<Answer, EgressError> {
        self.execute(Method::POST, path, body).await
    }

    async fn execute(&self, method: Method, path: &str, body: String) -> Result<Answer, EgressError> {
        let request = Request::builder()
            .method(method)
            .uri(format!("http://{NAME}{path}"))
            .header(HOST, NAME)
            .header(AUTHORIZATION, self.authorization.clone())
            .header(CONTENT_TYPE, "application/json")
            .body(reqwest::Body::from(body))
            .map_err(|_| EgressError::NotAllowed)?;
        Ok(Answer::limited(self.line.send(request).await?, ANSWER_BYTES))
    }
}
