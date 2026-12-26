//! Jalur ke runtime GGUF di perangkat ini, hanya lewat Unix socket miliknya. Tidak ada alamat IP yang terlibat, jadi
//! paksa offline tidak menutupnya.

use std::{path::Path, time::Duration};

use http::{HeaderValue, Method, header::AUTHORIZATION};
use secrecy::{ExposeSecret, SecretString};

use crate::{
    EgressError,
    provider::{Answer, broken},
};

/// Satu jawaban terpanjang dalam bentuk SSE masih jauh di bawah ini.
const ANSWER_BYTES: usize = 16 << 20;
const CONNECT: Duration = Duration::from_secs(5);

pub struct RuntimeEgress {
    client: reqwest::Client,
    authorization: HeaderValue,
}

impl RuntimeEgress {
    pub fn new(socket: &Path, key: &SecretString) -> Result<Self, EgressError> {
        let mut authorization = HeaderValue::from_str(&format!("Bearer {}", key.expose_secret()))
            .map_err(|_| EgressError::NotAllowed)?;
        authorization.set_sensitive(true);
        let builder = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .pool_max_idle_per_host(0)
            .connect_timeout(CONNECT);
        #[cfg(unix)]
        let builder = builder.unix_socket(socket);
        #[cfg(not(unix))]
        {
            let _ = (builder, socket);
            return Err(EgressError::Setup);
        }
        #[cfg(unix)]
        Ok(Self { client: builder.build().map_err(|_| EgressError::Setup)?, authorization })
    }

    pub async fn get(&self, path: &'static str) -> Result<Answer, EgressError> {
        self.execute(Method::GET, path, String::new()).await
    }

    /// `body` adalah JSON.
    pub async fn post(&self, path: &'static str, body: String) -> Result<Answer, EgressError> {
        self.execute(Method::POST, path, body).await
    }

    async fn execute(&self, method: Method, path: &str, body: String) -> Result<Answer, EgressError> {
        // Namanya tidak pernah dicari di DNS, karena sambungannya selalu ke socket.
        let request = self
            .client
            .request(method, format!("http://runtime.invalid{path}"))
            .header(AUTHORIZATION, self.authorization.clone())
            .header(http::header::CONTENT_TYPE, "application/json")
            .body(body);
        let answer = request
            .send()
            .await
            .map_err(|error| if error.is_connect() { EgressError::NotSent } else { broken(&error) })?;
        Ok(Answer::limited(answer, ANSWER_BYTES))
    }
}
