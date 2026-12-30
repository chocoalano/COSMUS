use std::path::Path;

use http::Request;
use reqwest::{Body, Client, Response};

use super::CONNECT_TIME;
use crate::{EgressError, provider::broken};

pub struct Line(Client);

impl Line {
    pub fn to(socket: &Path) -> Result<Self, EgressError> {
        let client = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .no_proxy()
            .pool_max_idle_per_host(0)
            .connect_timeout(CONNECT_TIME)
            .unix_socket(socket)
            .build()
            .map_err(|_| EgressError::Setup)?;
        Ok(Self(client))
    }

    pub async fn send(&self, request: Request<Body>) -> Result<Response, EgressError> {
        let request = request.try_into().map_err(|_| EgressError::NotAllowed)?;
        let answer = self.0.execute(request).await;
        answer.map_err(|error| if error.is_connect() { EgressError::NotSent } else { broken(&error) })
    }
}
