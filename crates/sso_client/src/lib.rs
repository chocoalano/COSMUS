//! Akun SSO-AUTH: login lewat browser sistem, refresh, keadaan sesi, dan kunci aplikasi.
//!
//! SSO-AUTH adalah satu-satunya sumber akun. Alur, port, dan pemeriksaannya mengikuti
//! `docs/08-sso-integration.md`.

mod callback;
mod clock;
mod lock;
mod session;
mod tokens;

use std::{fmt, pin::Pin, time::Duration};

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
use cosmus_domain::Tenant;
use cosmus_egress::{Egress, EgressError};
use cosmus_presence::Act;
use http::{Method, Request, Response, StatusCode, header};
use openidconnect::{
    AccessToken, AsyncHttpClient, AuthenticationFlow, AuthorizationCode, ClientId, CsrfToken, IssuerUrl,
    JsonWebKeySet, Nonce, OAuth2TokenResponse, PkceCodeChallenge, PkceCodeVerifier, RedirectUrl,
    RequestTokenError, Scope, TokenResponse, TokenUrl,
    core::{
        CoreAuthPrompt, CoreClient, CoreErrorResponseType, CoreIdToken, CoreIdTokenVerifier,
        CoreJsonWebKeySet, CoreJwsSigningAlgorithm, CoreResponseType, CoreTokenResponse,
    },
};
use secrecy::{ExposeSecret, SecretString};
use url::{Url, form_urlencoded};

use tokens::UserInfo;

pub use callback::{Callback, Named};
pub use clock::{Clock, SystemClock};
pub use lock::{LockReason, PinError, is_valid_pin};
pub use session::{
    Confirmation, Need, Reauthenticated, Refusal, Revocation, SessionError, Sessions, Status, VerifiedSession,
};
#[cfg(feature = "pilot")]
pub use session::{Entitlement, PILOT_ISSUER, PilotAccount};
pub use tokens::{Access, Denial, Renewal};

/// Terdaftar sebagai redirect COSMUS di ESAS, yang mencocokkannya sama persis termasuk port.
pub const CALLBACK_PORTS: [u16; 3] = [17811, 23811, 29811];
/// Batas satu percobaan login, dihitung sejak browser dibuka.
pub const LOGIN_TIME: Duration = Duration::from_secs(300);
const CLOCK_SKEW_S: i64 = 60;
const NAME_CHARS: usize = 160;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LoginError {
    #[error("semua port callback sedang dipakai program lain")]
    CallbackPortBusy,
    #[error("login tidak diselesaikan dalam batas waktu")]
    TimedOut,
    #[error("terlalu banyak permintaan ke alamat callback")]
    TooManyCallbacks,
    #[error("akun ini belum diberi akses ke COSMUS")]
    NoAccess,
    #[error("ESAS menolak permintaan login")]
    Refused,
    #[error("ESAS menolak kode login")]
    CodeRefused,
    #[error("COSMUS dinonaktifkan oleh pengelola ESAS")]
    ClientDisabled,
    #[error("COSMUS belum dihubungkan ke katalog aplikasi ESAS")]
    ClientMisconfigured,
    #[error("ID token tidak lolos pemeriksaan")]
    TokenRejected,
    #[error("jawaban ESAS menunjuk akun atau aplikasi lain")]
    AccountMismatch,
    #[error("login ulang tidak terbukti baru saja dilakukan")]
    NotReauthenticated,
    #[error("jawaban ESAS tidak dikenali")]
    UnexpectedAnswer,
    #[error("aplikasi sedang dipaksa offline")]
    Offline,
    #[error("ESAS tidak bisa dihubungi")]
    Unreachable,
    /// Kode mungkin sudah terpakai. Login diulang dari awal, bukan dikirim ulang.
    #[error("jawaban ESAS tidak diterima")]
    Uncertain,
    #[error("sumber acak OS gagal")]
    NoRandomness,
}

impl From<EgressError> for LoginError {
    fn from(error: EgressError) -> Self {
        match error {
            EgressError::Offline => Self::Offline,
            EgressError::NotSent | EgressError::Setup => Self::Unreachable,
            EgressError::Uncertain => Self::Uncertain,
            EgressError::TooLarge
            | EgressError::NotAllowed
            | EgressError::InvalidIssuer
            | EgressError::TimedOut
            | EgressError::NotApproved
            | EgressError::Blocked => Self::UnexpectedAnswer,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    SignIn,
    /// Masuk dengan akun yang ditanyakan lagi, walaupun browser masih masuk ke ESAS. Layar kunci juga menawarkannya,
    /// jadi login yang tidak terbukti baru ditolak.
    SwitchAccount,
    /// Bukti kehadiran: orang yang sama harus membuktikan diri lagi di ESAS, untuk satu tujuan.
    Reauthenticate {
        subject: String,
        proves: Act,
    },
}

#[derive(Debug, Clone)]
pub struct Options {
    pub ports: Vec<u16>,
    pub wait: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self { ports: CALLBACK_PORTS.to_vec(), wait: LOGIN_TIME }
    }
}

#[derive(Debug)]
pub struct SignedIn {
    pub issuer: String,
    pub subject: String,
    pub name: Option<String>,
    pub email: Option<String>,
    pub auth_time_s: Option<i64>,
    /// Orangnya baru saja membuktikan diri di ESAS. `false` bila browser memakai login yang sudah ada.
    pub is_new_login: bool,
    pub tenants: Vec<Tenant>,
    pub access_token: SecretString,
    pub refresh_token: SecretString,
}

/// Satu percobaan login. Melepasnya menutup listener dan membuang `state`, `nonce`, serta verifier.
pub struct LoginAttempt {
    callback: Callback,
    url: Url,
    state: CsrfToken,
    nonce: Nonce,
    verifier: PkceCodeVerifier,
    purpose: Purpose,
    started_s: i64,
}

impl LoginAttempt {
    /// Alamat yang dibuka di browser sistem.
    pub fn url(&self) -> &Url {
        &self.url
    }
}

impl fmt::Debug for LoginAttempt {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoginAttempt").field("purpose", &self.purpose).finish_non_exhaustive()
    }
}

pub struct SsoClient {
    egress: Egress,
    client_id: String,
    options: Options,
}

impl SsoClient {
    pub fn new(egress: Egress, client_id: String, options: Options) -> Self {
        Self { egress, client_id, options }
    }

    pub async fn begin(&self, purpose: Purpose) -> Result<LoginAttempt, LoginError> {
        let callback = Callback::listen(&self.options.ports).await?;
        let state = CsrfToken::new(random_token()?);
        let nonce = Nonce::new(random_token()?);
        let verifier = PkceCodeVerifier::new(random_token()?);

        let client =
            CoreClient::new(ClientId::new(self.client_id.clone()), self.issuer(), JsonWebKeySet::default())
                .set_auth_uri(openidconnect::AuthUrl::from_url(self.endpoint("/oauth/authorize")))
                .set_redirect_uri(redirect(&callback)?);
        let (sent_state, sent_nonce) = (state.clone(), nonce.clone());
        let mut request = client
            .authorize_url(
                AuthenticationFlow::<CoreResponseType>::AuthorizationCode,
                move || sent_state,
                move || sent_nonce,
            )
            .add_scopes(["profile", "email"].map(|scope| Scope::new(scope.into())))
            .set_pkce_challenge(PkceCodeChallenge::from_code_verifier_sha256(&verifier));
        if purpose != Purpose::SignIn {
            request = request.add_prompt(CoreAuthPrompt::Login);
        }
        let (url, _, _) = request.url();
        Ok(LoginAttempt { callback, url, state, nonce, verifier, purpose, started_s: now_s() })
    }

    /// Menunggu browser, menukar kode satu kali, lalu memeriksa ID token dan `userinfo`.
    pub async fn complete(&self, attempt: LoginAttempt) -> Result<SignedIn, LoginError> {
        let LoginAttempt { callback, state, nonce, verifier, purpose, started_s, .. } = attempt;
        let redirect = redirect(&callback)?;
        let issuer = self.egress.issuer().as_str().to_owned();
        let code = callback.wait(state.into_secret(), issuer.clone(), self.options.wait).await?;

        let client =
            CoreClient::new(ClientId::new(self.client_id.clone()), self.issuer(), JsonWebKeySet::default())
                .set_token_uri(TokenUrl::from_url(self.endpoint("/api/oauth/token")))
                .set_redirect_uri(redirect);
        let exchange = client.exchange_code(AuthorizationCode::new(code)).set_pkce_verifier(verifier);
        let tokens =
            exchange.request_async(&IssuerHttp(&self.egress)).await.map_err(|error| match error {
                RequestTokenError::Request(error) => error.into(),
                RequestTokenError::ServerResponse(answer) => match answer.error() {
                    CoreErrorResponseType::InvalidClient => LoginError::ClientDisabled,
                    CoreErrorResponseType::InvalidGrant => LoginError::CodeRefused,
                    _ => LoginError::Refused,
                },
                RequestTokenError::Parse(..) | RequestTokenError::Other(_) => LoginError::UnexpectedAnswer,
            })?;

        let refresh = tokens.refresh_token().ok_or(LoginError::UnexpectedAnswer)?;
        let refresh = SecretString::from(refresh.secret().as_str());
        let checked = self.check_login(&tokens, &nonce, &purpose, started_s).await;
        if checked.is_err() {
            // Login ini ditolak, jadi tokennya tidak boleh tertinggal dalam keadaan berlaku.
            let _ = self.revoke(&refresh).await;
        }
        let (subject, auth_time_s, info, tenants) = checked?;
        Ok(SignedIn {
            issuer,
            subject,
            name: info.name.filter(|name| cosmus_domain::is_readable(name, NAME_CHARS)),
            email: info.email.filter(|email| cosmus_domain::is_readable(email, NAME_CHARS)),
            auth_time_s,
            is_new_login: is_new_login(auth_time_s, started_s),
            tenants,
            access_token: tokens.access_token().secret().as_str().into(),
            refresh_token: refresh,
        })
    }

    async fn check_login(
        &self,
        tokens: &CoreTokenResponse,
        nonce: &Nonce,
        purpose: &Purpose,
        started_s: i64,
    ) -> Result<(String, Option<i64>, UserInfo, Vec<Tenant>), LoginError> {
        let id_token = tokens.id_token().ok_or(LoginError::UnexpectedAnswer)?;
        let keys = self.keys().await?;
        let (subject, auth_time_s) = self.verify(id_token, nonce, keys)?;
        if matches!(purpose, Purpose::Reauthenticate { subject: expected, .. } if *expected != subject) {
            return Err(LoginError::AccountMismatch);
        }
        // Tanpa ini, parameter `prompt` yang dibuang di tengah jalan tidak ketahuan.
        if *purpose != Purpose::SignIn && !is_new_login(auth_time_s, started_s) {
            return Err(LoginError::NotReauthenticated);
        }
        let mut info = self.userinfo(tokens.access_token()).await?;
        if info.sub != subject || info.aud != self.client_id {
            return Err(LoginError::AccountMismatch);
        }
        let tenants = info.tenants().ok_or(LoginError::ClientMisconfigured)?;
        if tenants.is_empty() {
            return Err(LoginError::NoAccess);
        }
        Ok((subject, auth_time_s, info, tenants))
    }

    /// Mencabut token COSMUS di perangkat ini. Sesi ESAS dan aplikasi lain tidak berubah.
    pub async fn revoke(&self, refresh_token: &SecretString) -> Result<(), LoginError> {
        let answer = self.post("/api/oauth/revoke", &[("token", refresh_token.expose_secret())]).await?;
        if answer.status().is_success() { Ok(()) } else { Err(LoginError::Refused) }
    }

    async fn keys(&self) -> Result<CoreJsonWebKeySet, LoginError> {
        let answer = self.get("/.well-known/jwks.json", None).await?;
        if answer.status() != StatusCode::OK {
            return Err(LoginError::UnexpectedAnswer);
        }
        serde_json::from_slice(answer.body()).map_err(|_| LoginError::UnexpectedAnswer)
    }

    fn verify(
        &self,
        token: &CoreIdToken,
        nonce: &Nonce,
        keys: CoreJsonWebKeySet,
    ) -> Result<(String, Option<i64>), LoginError> {
        let now = now_s();
        let client = ClientId::new(self.client_id.clone());
        let verifier = CoreIdTokenVerifier::new_public_client(client, self.issuer(), keys)
            .set_allowed_algs([CoreJwsSigningAlgorithm::RsaSsaPkcs1V15Sha256])
            .set_time_fn(move || DateTime::from_timestamp(now - CLOCK_SKEW_S, 0).unwrap_or_default())
            .set_issue_time_verifier_fn(move |issued| {
                if issued.timestamp() <= now + CLOCK_SKEW_S { Ok(()) } else { Err("di masa depan".into()) }
            });
        let claims = token.claims(&verifier, nonce).map_err(|_| LoginError::TokenRejected)?;
        Ok((claims.subject().to_string(), claims.auth_time().map(|time| time.timestamp())))
    }

    async fn userinfo(&self, token: &AccessToken) -> Result<UserInfo, LoginError> {
        let answer = self.get("/api/oauth/userinfo", Some(token.secret())).await?;
        match answer.status() {
            StatusCode::OK => serde_json::from_slice(answer.body()).map_err(|_| LoginError::UnexpectedAnswer),
            StatusCode::UNAUTHORIZED => Err(LoginError::NoAccess),
            _ => Err(LoginError::UnexpectedAnswer),
        }
    }

    async fn get(&self, path: &'static str, token: Option<&str>) -> Result<Response<Vec<u8>>, EgressError> {
        let mut request = Request::builder().method(Method::GET).uri(self.endpoint(path).as_str());
        if let Some(token) = token {
            request = request.header(header::AUTHORIZATION, format!("Bearer {token}"));
        }
        self.egress.to_issuer(request.body(Vec::new()).map_err(|_| EgressError::NotAllowed)?).await
    }

    /// Mengirim form sebagai client publik.
    async fn post(
        &self,
        path: &'static str,
        fields: &[(&str, &str)],
    ) -> Result<Response<Vec<u8>>, EgressError> {
        let form = form_urlencoded::Serializer::new(String::new())
            .append_pair("client_id", &self.client_id)
            .extend_pairs(fields)
            .finish();
        let request = Request::post(self.endpoint(path).as_str())
            .header(header::CONTENT_TYPE, "application/x-www-form-urlencoded")
            .body(form.into_bytes())
            .map_err(|_| EgressError::NotAllowed)?;
        self.egress.to_issuer(request).await
    }

    fn endpoint(&self, path: &'static str) -> Url {
        self.egress.issuer().endpoint(path)
    }

    fn issuer(&self) -> IssuerUrl {
        IssuerUrl::new(self.egress.issuer().as_str().into()).expect("Issuer sudah diperiksa sebagai URL")
    }
}

/// Jalur HTTP untuk `openidconnect`. Jenis future-nya disebut, sehingga login bisa berjalan di thread latar.
struct IssuerHttp<'a>(&'a Egress);

impl<'c> AsyncHttpClient<'c> for IssuerHttp<'_> {
    type Error = EgressError;
    type Future = Pin<Box<dyn Future<Output = Result<Response<Vec<u8>>, EgressError>> + Send + 'c>>;

    fn call(&'c self, request: Request<Vec<u8>>) -> Self::Future {
        Box::pin(self.0.to_issuer(request))
    }
}

fn redirect(callback: &Callback) -> Result<RedirectUrl, LoginError> {
    RedirectUrl::new(callback.redirect_uri()).map_err(|_| LoginError::CallbackPortBusy)
}

/// 32 byte dari CSPRNG OS.
/// `auth_time` dari ESAS tidak lebih lama dari saat login ini dimulai.
fn is_new_login(auth_time_s: Option<i64>, started_s: i64) -> bool {
    auth_time_s.is_some_and(|time| time >= started_s - CLOCK_SKEW_S)
}

fn random_token() -> Result<String, LoginError> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| LoginError::NoRandomness)?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}

fn now_s() -> i64 {
    Utc::now().timestamp()
}
