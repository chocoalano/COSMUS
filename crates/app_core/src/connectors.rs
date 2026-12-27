//! Mengelola connector: menghubungkan, masuk lewat browser, membaca dan memilih alatnya, lalu melepasnya. Tokennya hanya
//! ada di vault OS. Aturannya di `docs/06-security.md` bagian "Connectors".

use std::fmt;

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use cosmus_approval::Tool;
use cosmus_connectors::{
    Challenge, Client, Issuer, LEGACY, OauthError, Resource, Tokens, WireError, authorize_url, discovered,
    exchange_form, initialized, is_modern_refusal, issuer_documents, listed, refresh_form, registration,
    resource_documents, result,
};
use cosmus_domain::{
    address::BaseUrl,
    automation::{LABEL_CHARS, Purpose},
    connector::{SignIn, TOOLS},
    is_readable, new_id,
    work::Ability,
};
use cosmus_egress::{EgressError, Era, Hail, PublicUrl, Reply};
use cosmus_presence::Act;
use cosmus_secure_store::Zeroizing;
use cosmus_sso_client::{Callback, Confirmation, LOGIN_TIME, LoginError, Named, Need};
use cosmus_storage_sqlite::{Connector, NewConnector, StoreError, ToolChoice};
use secrecy::{ExposeSecret, SecretString};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::{AppError, AppService, flows::stored};

/// Token yang ditempel orangnya. Token bertanda tangan jauh lebih panjang daripada kunci API.
const TOKEN_BYTES: std::ops::RangeInclusive<usize> = 8..=8_192;
const CLIENT_ID_CHARS: usize = 500;
/// Untuk ID klien yang didaftarkan orangnya sendiri, karena alamat kembalinya harus tetap.
const OWN_CLIENT_PORT: u16 = 18_811;
/// Token diperbarui sebelum benar-benar habis.
const EARLY_MS: i64 = 60_000;
/// Halaman daftar alat yang dibaca dari satu server.
const PAGES: usize = 20;

/// Mengapa sebuah connector tidak bisa dipakai. Kodenya di `docs/04-api-contract.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ServiceError {
    #[error("server connector meminta Anda masuk lagi")]
    SignIn,
    #[error("server connector ini membutuhkan ID klien")]
    ClientNeeded,
    #[error("server connector tidak bisa dihubungi")]
    Unavailable,
    #[error("server connector ini belum didukung")]
    Unsupported,
    #[error("server connector menolak permintaannya")]
    Refused,
    /// Alamatnya, atau alamat masuk yang ditunjuknya, tidak berada di internet publik.
    #[error("alamat yang ditunjuk server connector ditolak")]
    AddressRefused,
}

impl ServiceError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::SignIn => "CONNECTOR_SIGN_IN",
            Self::ClientNeeded => "CONNECTOR_CLIENT_NEEDED",
            Self::Unavailable => "CONNECTOR_UNAVAILABLE",
            Self::Unsupported => "CONNECTOR_UNSUPPORTED",
            Self::Refused => "CONNECTOR_REFUSED",
            Self::AddressRefused => "CONNECTOR_ADDRESS_REFUSED",
        }
    }
}

impl From<EgressError> for ServiceError {
    fn from(error: EgressError) -> Self {
        match error {
            EgressError::Offline
            | EgressError::Setup
            | EgressError::NotSent
            | EgressError::Uncertain
            | EgressError::TimedOut => Self::Unavailable,
            EgressError::Blocked | EgressError::NotAllowed => Self::AddressRefused,
            EgressError::TooLarge | EgressError::NotApproved | EgressError::InvalidIssuer => {
                Self::Unsupported
            }
        }
    }
}

impl From<WireError> for ServiceError {
    fn from(error: WireError) -> Self {
        match error {
            WireError::Refused { .. } => Self::Refused,
            WireError::Unreadable | WireError::Version | WireError::NeedsInput => Self::Unsupported,
        }
    }
}

impl From<OauthError> for ServiceError {
    fn from(error: OauthError) -> Self {
        match error {
            OauthError::Refused => Self::Refused,
            OauthError::Unreadable | OauthError::Foreign | OauthError::NoPkce => Self::Unsupported,
        }
    }
}

/// Cara COSMUS dikenali servernya.
#[derive(Debug, Clone)]
pub enum Entrance {
    Token(SecretString),
    /// ID klien hanya untuk server yang tidak mendaftarkan COSMUS sendiri.
    Browser {
        client_id: Option<String>,
        client_secret: Option<SecretString>,
    },
}

/// Connector baru yang bentuknya sudah diperiksa. Belum ada yang disimpan atau dihubungi.
#[derive(Debug, Clone)]
pub struct NewService {
    id: String,
    name: String,
    address: BaseUrl,
    entrance: Entrance,
}

impl NewService {
    pub fn new(name: &str, address: &str, entrance: Entrance) -> Result<Self, AppError> {
        let name = name.trim();
        if !is_readable(name, LABEL_CHARS) {
            return Err(StoreError::InvalidTitle.into());
        }
        let is_plain = |text: &str| text.bytes().all(|byte| byte.is_ascii_graphic());
        let entrance = match entrance {
            Entrance::Token(token) => {
                let token = token.expose_secret().trim();
                if !TOKEN_BYTES.contains(&token.len()) || !is_plain(token) {
                    return Err(AppError::InvalidKey);
                }
                Entrance::Token(token.into())
            }
            Entrance::Browser { client_id, client_secret } => {
                let client_id = client_id.map(|id| id.trim().to_owned()).filter(|id| !id.is_empty());
                let secret = client_secret.filter(|secret| !secret.expose_secret().trim().is_empty());
                let is_id = |id: &String| id.len() <= CLIENT_ID_CHARS && is_plain(id);
                let is_secret = |secret: &SecretString| {
                    let secret = secret.expose_secret().trim();
                    secret.len() <= *TOKEN_BYTES.end() && is_plain(secret)
                };
                let is_paired = secret.is_none() || client_id.is_some();
                if !client_id.iter().all(is_id) || !secret.iter().all(is_secret) || !is_paired {
                    return Err(AppError::InvalidKey);
                }
                let client_secret = secret.map(|secret| secret.expose_secret().trim().into());
                Entrance::Browser { client_id, client_secret }
            }
        };
        Ok(Self { id: new_id(), name: name.into(), address: BaseUrl::parse(address.trim())?, entrance })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub const fn address(&self) -> &BaseUrl {
        &self.address
    }

    pub const fn sign_in(&self) -> SignIn {
        match self.entrance {
            Entrance::Token(_) => SignIn::Token,
            Entrance::Browser { .. } => SignIn::Browser,
        }
    }

    /// Yang dibuktikan saat menghubungkannya. Bukti untuk connector lain tidak berlaku.
    pub fn act(&self) -> Act {
        connector_act(&self.id)
    }
}

/// Yang dibuktikan orangnya untuk connector ini, juga saat alatnya boleh jalan sendiri.
pub fn connector_act(id: &str) -> Act {
    Act::on(Purpose::GrantTarget, id)
}

/// Alamat kembali yang harus didaftarkan bersama ID klien buatan sendiri.
pub fn own_client_redirect() -> String {
    format!("http://127.0.0.1:{OWN_CLIENT_PORT}/callback")
}

/// Satu percobaan masuk. Melepasnya menutup listener dan membuang rahasianya.
pub struct ServiceSignIn {
    place: Place,
    url: PublicUrl,
    callback: Callback,
    state: String,
    verifier: String,
    issuer: Issuer,
    token_url: PublicUrl,
    client: Client,
    is_own_client: bool,
    resource: String,
}

impl ServiceSignIn {
    /// Alamat yang dibuka di browser sistem.
    pub fn url(&self) -> &str {
        self.url.as_str()
    }

    /// Nama domain halaman masuknya, yang tampil sebelum browser dibuka.
    pub fn host(&self) -> &str {
        self.url.host()
    }

    pub fn connector_id(&self) -> &str {
        &self.place.id
    }
}

impl fmt::Debug for ServiceSignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ServiceSignIn").field("host", &self.host()).finish_non_exhaustive()
    }
}

/// Connector di ruang kerja tertentu.
#[derive(Clone)]
pub(crate) struct Place {
    pub(crate) workspace_id: String,
    pub(crate) id: String,
    pub(crate) address: BaseUrl,
    secret_ref: String,
}

/// Isi entri vault satu connector. Sengaja tanpa `Debug`.
#[derive(Default, Serialize, Deserialize)]
struct Pass {
    /// Kosong sebelum orangnya masuk, dan pada server yang tidak memintanya.
    #[serde(default)]
    access: Option<String>,
    #[serde(default)]
    refresh: Option<String>,
    #[serde(default)]
    expires_at_ms: Option<i64>,
    #[serde(default)]
    client: Option<KnownClient>,
    #[serde(default)]
    token_url: Option<String>,
    #[serde(default)]
    resource: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
struct KnownClient {
    id: String,
    secret: Option<String>,
    /// Ditulis orangnya, jadi dipakai lagi saat masuk berikutnya.
    is_own: bool,
}

impl KnownClient {
    fn client(&self) -> Client {
        Client { id: self.id.clone(), secret: self.secret.clone() }
    }
}

/// Jawaban pertama sebuah server.
enum Greeting {
    Open(Era),
    /// Orangnya harus masuk, atau tokennya tidak berlaku.
    Closed(Challenge),
}

impl AppService {
    /// Menyimpan tokennya ke vault, lalu mencatat connectornya. Tidak menghubungi servernya. `proof` harus untuk
    /// [`NewService::act`]. Mengembalikan ID-nya.
    pub fn add_connector(&self, new: &NewService, proof: Confirmation) -> Result<String, AppError> {
        self.confirmed(&proof, new.act())?;
        let pass = match &new.entrance {
            Entrance::Token(token) => Pass { access: Some(token.expose_secret().into()), ..Pass::default() },
            Entrance::Browser { client_id, client_secret } => {
                let client = client_id.clone().map(|id| {
                    let secret = client_secret.as_ref().map(|secret| secret.expose_secret().to_owned());
                    KnownClient { id, secret, is_own: true }
                });
                Pass { client, ..Pass::default() }
            }
        };
        self.change_now(Ability::Connect, "connector.add", |workspace, by| {
            let secret_ref = format!("connector/{}", new_id());
            self.write_pass(&secret_ref, &pass)?;
            let row = NewConnector {
                id: &new.id,
                name: &new.name,
                address: &new.address,
                sign_in: new.sign_in(),
                secret_ref: &secret_ref,
            };
            let added = workspace.connect_service(by, &row, &stored(&proof));
            added.inspect_err(|_| drop(self.vault.delete(&secret_ref)))
        })?;
        Ok(new.id.clone())
    }

    /// Menyiapkan masuk lewat browser. Kosong bila servernya tidak meminta orangnya masuk, dan daftar alatnya sudah
    /// dibaca.
    pub async fn begin_connector_sign_in(&self, id: &str) -> Result<Option<ServiceSignIn>, AppError> {
        let (place, sign_in) = self.place(Need::Fresh, "connector.sign_in", id)?;
        if sign_in != SignIn::Browser {
            return Err(StoreError::InvalidState.into());
        }
        let challenge = match self.greet(&place.address, None).await? {
            Greeting::Open(era) => {
                self.reread(&place, &era, None).await?;
                return Ok(None);
            }
            Greeting::Closed(challenge) => challenge,
        };
        let (resource, issuer) = self.issuer_of(&place.address, &challenge).await?;
        let token_url = PublicUrl::parse(&issuer.token).map_err(ServiceError::from)?;
        let scope = resource.scope(&challenge, &issuer);
        let own = self.pass(&place.secret_ref)?.client.filter(|client| client.is_own);
        let port = if own.is_some() { OWN_CLIENT_PORT } else { 0 };
        let callback = Callback::listen(&[port]).await?;
        let redirect = callback.redirect_uri();
        let is_own_client = own.is_some();
        let client = match own {
            Some(own) => own.client(),
            None => self.register(&issuer, &redirect, scope.as_deref()).await?,
        };
        let (state, verifier) = (random_word()?, random_word()?);
        let sealed = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(&verifier));
        let secrets = (state.as_str(), sealed.as_str());
        let url = authorize_url(&issuer, &client, &redirect, secrets, &resource, scope.as_deref());
        let url = PublicUrl::parse(&url.map_err(ServiceError::from)?).map_err(ServiceError::from)?;
        let resource = resource.id;
        Ok(Some(ServiceSignIn {
            place,
            url,
            callback,
            state,
            verifier,
            issuer,
            token_url,
            client,
            is_own_client,
            resource,
        }))
    }

    /// Menunggu browser, menukar kodenya satu kali, menyimpan tokennya, lalu membaca daftar alatnya. Melepas future ini
    /// membatalkan percobaannya.
    pub async fn finish_connector_sign_in(&self, attempt: ServiceSignIn) -> Result<(), AppError> {
        let ServiceSignIn {
            place,
            callback,
            state,
            verifier,
            issuer,
            token_url,
            client,
            is_own_client,
            resource,
            ..
        } = attempt;
        let redirect = callback.redirect_uri();
        let named = if issuer.names_itself { Named::Always } else { Named::IfGiven }(issuer.id);
        let code = callback.wait_for(state, named, LOGIN_TIME).await.map_err(|error| match error {
            LoginError::NoAccess | LoginError::Refused => AppError::from(ServiceError::Refused),
            error => error.into(),
        })?;
        {
            let _one = self.passes.lock().await;
            let form = exchange_form(&client, &code, &verifier, &redirect, &resource);
            let reply = self.services.exchange(&token_url, &form).await.map_err(ServiceError::from)?;
            let tokens = tokens_in(&reply)?;
            // Izin lama berakhir sebelum token akun yang baru bisa dipakai.
            self.change_now(Ability::Connect, "connector.sign_in", |workspace, by| {
                if workspace.connector_secret(&place.id)? != place.secret_ref {
                    return Err(StoreError::Missing);
                }
                workspace.connector_signed_in(by, &place.id)
            })?;
            let pass = Pass {
                expires_at_ms: self.ends_at(&tokens),
                access: Some(tokens.access),
                refresh: tokens.refresh,
                client: Some(KnownClient { id: client.id, secret: client.secret, is_own: is_own_client }),
                token_url: Some(token_url.as_str().to_owned()),
                resource: Some(resource),
            };
            if let Err(error) = self.write_pass(&place.secret_ref, &pass) {
                self.in_trouble(&place, Some(ServiceError::SignIn.code()));
                return Err(error.into());
            }
        }
        self.read_connector(&place.id).await
    }

    /// Membaca lagi daftar alatnya. Yang baru dan yang berubah mati sampai orangnya memilih.
    pub async fn read_connector(&self, id: &str) -> Result<(), AppError> {
        let (place, _) = self.place(Need::Fresh, "connector.read", id)?;
        let (era, token) = match self.line_to(&place).await {
            Ok(line) => line,
            Err(error) => {
                self.in_trouble(&place, Some(error.code()));
                return Err(error.into());
            }
        };
        self.reread(&place, &era, token.as_ref()).await
    }

    /// Menyimpan pilihan orangnya. `proof` untuk [`connector_act`], dan hanya perlu bila ada yang baru boleh jalan
    /// sendiri.
    pub fn choose_tools(
        &self,
        id: &str,
        choices: &[ToolChoice],
        proof: Option<Confirmation>,
    ) -> Result<(), AppError> {
        if let Some(proof) = &proof {
            self.confirmed(proof, connector_act(id))?;
        }
        let need = if proof.is_some() { Need::Fresh } else { Need::Local };
        self.change_with(need, Ability::Connect, "connector.tools", |workspace, by| {
            let proof = proof.as_ref().map(stored);
            workspace.choose_tools(by, id, choices, proof.as_ref())
        })
    }

    /// Menghapus tokennya dari vault, lalu melepas connectornya. Pekerjaan yang memakainya berhenti di gerbangnya.
    pub async fn remove_connector(&self, id: &str) -> Result<(), AppError> {
        let _one = self.passes.lock().await;
        self.change(Ability::Connect, "connector.remove", |workspace, by| {
            let secret_ref = workspace.connector_secret(id)?;
            // Tokennya dihapus lebih dulu. Connector tanpa token tidak berbahaya, token tanpa connector tidak terlihat.
            self.vault.delete(&secret_ref).map_err(|_| StoreError::VaultUnavailable)?;
            workspace.remove_connector(by, id)
        })
    }

    fn place(&self, need: Need, action: &str, id: &str) -> Result<(Place, SignIn), AppError> {
        self.change_open(need, Ability::Connect, action, |open, _| {
            let connector = open.workspace.connectors()?.into_iter().find(|connector| connector.id == id);
            let connector = connector.ok_or(StoreError::Missing)?;
            let sign_in = connector.sign_in;
            Ok((place_of(&open.info.id, connector, open.workspace.connector_secret(id)?), sign_in))
        })
    }

    /// Untuk pekerjaan yang sudah disetujui, juga selama aplikasinya terkunci.
    pub(crate) fn place_in(&self, workspace_id: &str, id: &str) -> Result<Place, StoreError> {
        self.within(workspace_id, |open, _| {
            let connector = open.workspace.connectors()?.into_iter().find(|connector| connector.id == id);
            let connector = connector.ok_or(StoreError::Missing)?;
            Ok(place_of(workspace_id, connector, open.workspace.connector_secret(id)?))
        })
    }

    pub(crate) fn in_trouble(&self, place: &Place, code: Option<&str>) {
        let _ = self.within(&place.workspace_id, |open, now_ms| {
            open.workspace.trouble_connector(&place.id, code, now_ms)?;
            let _ = self.refresh(open);
            Ok(())
        });
    }

    // Percakapan dengan servernya

    /// Cara bicara dengan servernya dan tokennya, yang diperbarui satu kali bila ditolak.
    pub(crate) async fn line_to(&self, place: &Place) -> Result<(Era, Option<SecretString>), ServiceError> {
        let token = self.token_for(place, None).await?;
        if let Greeting::Open(era) = self.greet(&place.address, token.as_ref()).await? {
            return Ok((era, token));
        }
        let refused = token.ok_or(ServiceError::SignIn)?;
        let token = self.token_for(place, Some(&refused)).await?;
        match self.greet(&place.address, token.as_ref()).await? {
            Greeting::Open(era) => Ok((era, token)),
            Greeting::Closed(_) => Err(ServiceError::SignIn),
        }
    }

    /// Menanyakan versi baru lebih dulu. Server yang tidak mengenalnya disapa dengan cara lama.
    async fn greet(&self, address: &BaseUrl, token: Option<&SecretString>) -> Result<Greeting, ServiceError> {
        let reply = self.services.hail(address, &Era::Modern, token, Hail::Discover).await?;
        if let Some(challenge) = closed(&reply) {
            return Ok(Greeting::Closed(challenge));
        }
        if is_modern_refusal(&reply.body) {
            return Err(ServiceError::Unsupported);
        }
        if let (200, Ok(found)) = (reply.status, result(&reply.body)) {
            discovered(&found)?;
            return Ok(Greeting::Open(Era::Modern));
        }
        let era = Era::Legacy { version: LEGACY[0], session: None };
        let reply = self.services.hail(address, &era, token, Hail::Initialize).await?;
        if let Some(challenge) = closed(&reply) {
            return Ok(Greeting::Closed(challenge));
        }
        let version = initialized(&answered(&reply)?)?;
        let era = Era::Legacy { version, session: reply.session };
        let reply = self.services.hail(address, &era, token, Hail::Initialized).await?;
        if (200..300).contains(&reply.status) {
            Ok(Greeting::Open(era))
        } else {
            Err(ServiceError::Unsupported)
        }
    }

    /// Membaca seluruh daftar alatnya dan menyimpannya.
    pub(crate) async fn read_tools(
        &self,
        place: &Place,
        era: &Era,
        token: Option<&SecretString>,
    ) -> Result<(), AppError> {
        let (mut tools, mut left_out, mut cursor) = (Vec::<Tool>::new(), 0, None::<String>);
        for _ in 0..PAGES {
            let hail = Hail::Tools { cursor: cursor.as_deref() };
            let reply =
                self.services.hail(&place.address, era, token, hail).await.map_err(ServiceError::from)?;
            let page = listed(&answered(&reply)?).map_err(ServiceError::from)?;
            left_out += page.left_out;
            for tool in page.tools {
                if tools.iter().any(|known| known.name == tool.name) {
                    left_out += 1;
                } else {
                    tools.push(tool);
                }
            }
            cursor = page.next;
            if cursor.is_none() || tools.len() >= TOOLS {
                break;
            }
        }
        self.within(&place.workspace_id, |open, now_ms| {
            open.workspace.save_connector_tools(&place.id, &tools, left_out, now_ms)?;
            let _ = self.refresh(open);
            Ok(())
        })?;
        Ok(())
    }

    async fn reread(&self, place: &Place, era: &Era, token: Option<&SecretString>) -> Result<(), AppError> {
        let read = self.read_tools(place, era, token).await;
        read.inspect_err(|error| self.in_trouble(place, Some(error.code())))
    }

    // Masuk

    /// Alamat yang ditunjuk servernya ditolak bila tidak berada di internet publik, bukan dilewati.
    async fn issuer_of(
        &self,
        address: &BaseUrl,
        challenge: &Challenge,
    ) -> Result<(Resource, Issuer), ServiceError> {
        let mut resource = None;
        for document in resource_documents(address, challenge) {
            if let Some(found) = self.document(&document).await? {
                resource = Some(Resource::read(&found, address)?);
                break;
            }
        }
        let resource = resource.unwrap_or_else(|| Resource::of_origin(address));
        for document in issuer_documents(&resource.issuer) {
            if let Some(found) = self.document(&document).await? {
                let issuer = Issuer::read(&found, &resource.issuer)?;
                return Ok((resource, issuer));
            }
        }
        Err(ServiceError::Unsupported)
    }

    async fn document(&self, url: &str) -> Result<Option<Value>, ServiceError> {
        let reply = self.services.document(&PublicUrl::parse(url)?).await?;
        Ok(if reply.status == 200 { serde_json::from_slice(&reply.body).ok() } else { None })
    }

    async fn register(
        &self,
        issuer: &Issuer,
        redirect: &str,
        scope: Option<&str>,
    ) -> Result<Client, ServiceError> {
        let url = PublicUrl::parse(issuer.register.as_ref().ok_or(ServiceError::ClientNeeded)?)?;
        let reply = self.services.register(&url, &registration(redirect, scope)).await?;
        match reply.status {
            200 | 201 => Ok(Client::read(&json(&reply)?)?),
            // Penerbitnya hanya menerima klien yang didaftarkan sendiri oleh orangnya.
            400..=499 => Err(ServiceError::ClientNeeded),
            _ => Err(ServiceError::Unavailable),
        }
    }

    // Tokennya

    /// Token yang masih berlaku, atau kosong untuk server yang tidak memintanya. `refused` adalah token yang baru ditolak
    /// servernya. Penukaran berjalan satu per satu, karena refresh token hanya berlaku satu kali.
    pub(crate) async fn token_for(
        &self,
        place: &Place,
        refused: Option<&SecretString>,
    ) -> Result<Option<SecretString>, ServiceError> {
        let _one = self.passes.lock().await;
        let pass = self.pass(&place.secret_ref).map_err(|_| ServiceError::SignIn)?;
        let Some(access) = &pass.access else {
            return if refused.is_some() { Err(ServiceError::SignIn) } else { Ok(None) };
        };
        let left_ms = pass.expires_at_ms.map_or(i64::MAX, |ends| ends - self.now_ms());
        let is_refused = refused.is_some_and(|refused| refused.expose_secret() == access);
        if !is_refused && left_ms > EARLY_MS {
            return Ok(Some(access.as_str().into()));
        }
        let (Some(refresh), Some(client), Some(token_url), Some(resource)) =
            (&pass.refresh, &pass.client, &pass.token_url, &pass.resource)
        else {
            let is_usable = !is_refused && left_ms > 0;
            return if is_usable { Ok(Some(access.as_str().into())) } else { Err(ServiceError::SignIn) };
        };
        let form = refresh_form(&client.client(), refresh, resource);
        let reply = self.services.exchange(&PublicUrl::parse(token_url)?, &form).await?;
        let tokens = match tokens_in(&reply) {
            Err(ServiceError::Refused) => return Err(ServiceError::SignIn),
            tokens => tokens?,
        };
        let renewed = Pass {
            expires_at_ms: self.ends_at(&tokens),
            access: Some(tokens.access.clone()),
            refresh: tokens.refresh.or_else(|| pass.refresh.clone()),
            client: pass.client.clone(),
            token_url: pass.token_url.clone(),
            resource: pass.resource.clone(),
        };
        // Token lamanya sudah tidak berlaku, jadi yang baru tetap dipakai sekarang walaupun belum tersimpan.
        if self.write_pass(&place.secret_ref, &renewed).is_err() {
            self.in_trouble(place, Some(ServiceError::SignIn.code()));
        }
        Ok(Some(tokens.access.into()))
    }

    fn ends_at(&self, tokens: &Tokens) -> Option<i64> {
        tokens.lasts_s.map(|lasts| self.now_ms().saturating_add(lasts.saturating_mul(1_000)))
    }

    fn pass(&self, secret_ref: &str) -> Result<Pass, AppError> {
        let kept = self.vault.read(secret_ref).map_err(|_| StoreError::VaultUnavailable)?;
        kept.and_then(|kept| serde_json::from_slice(&kept).ok()).ok_or(AppError::KeyMissing)
    }

    fn write_pass(&self, secret_ref: &str, pass: &Pass) -> Result<(), StoreError> {
        let text = Zeroizing::new(serde_json::to_vec(pass).expect("hanya berisi teks dan angka"));
        self.vault.write(secret_ref, &text).map_err(|_| StoreError::VaultUnavailable)
    }
}

fn place_of(workspace_id: &str, connector: Connector, secret_ref: String) -> Place {
    Place { workspace_id: workspace_id.into(), id: connector.id, address: connector.address, secret_ref }
}

/// Servernya meminta orangnya masuk, atau izin tokennya kurang.
fn closed(reply: &Reply) -> Option<Challenge> {
    let challenge = reply.challenge.as_deref().map(Challenge::read).unwrap_or_default();
    match reply.status {
        401 => Some(challenge),
        403 if challenge.needs_more => Some(challenge),
        _ => None,
    }
}

/// `result` dari jawaban yang berhasil.
fn answered(reply: &Reply) -> Result<Value, ServiceError> {
    match reply.status {
        200 => Ok(result(&reply.body)?),
        401 => Err(ServiceError::SignIn),
        300..=499 => Err(ServiceError::Refused),
        _ => Err(ServiceError::Unavailable),
    }
}

fn json(reply: &Reply) -> Result<Value, ServiceError> {
    serde_json::from_slice(&reply.body).map_err(|_| ServiceError::Unsupported)
}

fn tokens_in(reply: &Reply) -> Result<Tokens, ServiceError> {
    match reply.status {
        200 => Ok(Tokens::read(reply.status, &json(reply)?)?),
        300..=499 => Err(ServiceError::Refused),
        _ => Err(ServiceError::Unavailable),
    }
}

/// 32 byte dari sumber acak OS.
fn random_word() -> Result<String, LoginError> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| LoginError::NoRandomness)?;
    Ok(BASE64_URL_SAFE_NO_PAD.encode(bytes))
}
