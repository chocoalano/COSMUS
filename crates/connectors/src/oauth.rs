//! Masuk ke server connector lewat browser: OAuth 2.1 dengan PKCE. Di sini hanya dokumen, alamat, dan formulirnya. Yang
//! menghubungi servernya `cosmus_egress`, yang menolak alamat di luar internet publik.

use cosmus_domain::address::BaseUrl;
use serde::Deserialize;
use serde_json::{Value, json};
use thiserror::Error;
use url::Url;

const CLIENT_NAME: &str = "COSMUS";
const SCOPE_CHARS: usize = 2_000;
const STAYS: &str = "offline_access";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum OauthError {
    #[error("keterangan masuk dari servernya tidak bisa dibaca")]
    Unreadable,
    #[error("keterangan masuknya milik alamat lain")]
    Foreign,
    #[error("halaman masuknya tidak mendukung PKCE")]
    NoPkce,
    #[error("servernya menolak permintaan masuk")]
    Refused,
}

/// Isi `WWW-Authenticate` saat servernya meminta orangnya masuk.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Challenge {
    pub resource_metadata: Option<String>,
    pub scope: Option<String>,
    /// Sudah masuk, tetapi izinnya kurang.
    pub needs_more: bool,
}

impl Challenge {
    pub fn read(header: &str) -> Self {
        let mut read = Self::default();
        let Some((scheme, mut rest)) = header.trim().split_once(' ') else { return read };
        if !scheme.eq_ignore_ascii_case("bearer") {
            return read;
        }
        while let Some((name, after)) = rest.split_once('=') {
            let (value, after) = value_of(after);
            match name.trim_matches([' ', ',', '\t']).to_ascii_lowercase().as_str() {
                "resource_metadata" => read.resource_metadata = Some(value),
                "scope" => read.scope = scope_of(&value),
                "error" => read.needs_more = value == "insufficient_scope",
                _ => {}
            }
            rest = after;
        }
        read
    }
}

/// Nilai dalam tanda kutip boleh memuat koma dan karakter yang didahului `\`.
fn value_of(text: &str) -> (String, &str) {
    let Some(quoted) = text.trim_start().strip_prefix('"') else {
        let end = text.find(',').unwrap_or(text.len());
        return (text[..end].trim().to_owned(), &text[end..]);
    };
    let (mut value, mut is_escaped) = (String::new(), false);
    for (at, c) in quoted.char_indices() {
        match c {
            _ if is_escaped => {
                value.push(c);
                is_escaped = false;
            }
            '\\' => is_escaped = true,
            '"' => return (value, &quoted[at + 1..]),
            _ => value.push(c),
        }
    }
    (value, "")
}

fn scope_of(text: &str) -> Option<String> {
    let is_token = |c: char| matches!(c, '\u{21}' | '\u{23}'..='\u{5B}' | '\u{5D}'..='\u{7E}');
    let is_scope = !text.is_empty()
        && text.len() <= SCOPE_CHARS
        && text.split(' ').all(|part| part.chars().all(is_token));
    is_scope.then(|| text.to_owned())
}

/// Server yang dilindungi, menurut keterangannya sendiri.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resource {
    /// Nilai `resource` di permintaan masuk dan token, supaya tokennya hanya berlaku di sini.
    pub id: String,
    pub issuer: String,
    pub scopes: Vec<String>,
}

#[derive(Deserialize)]
struct ResourceDocument {
    #[serde(default)]
    resource: Option<String>,
    #[serde(default)]
    authorization_servers: Vec<String>,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

/// Tempat keterangannya, menurut urutan mencobanya.
pub fn resource_documents(address: &BaseUrl, challenge: &Challenge) -> Vec<String> {
    const KNOWN: &str = "/.well-known/oauth-protected-resource";
    let (host, path) = (address.host(), address.path());
    let mut documents: Vec<_> = challenge.resource_metadata.iter().cloned().collect();
    documents.push(format!("https://{host}{KNOWN}{path}"));
    documents.push(format!("https://{host}{KNOWN}"));
    documents.dedup();
    documents
}

impl Resource {
    pub fn read(document: &Value, address: &BaseUrl) -> Result<Self, OauthError> {
        let ResourceDocument { resource, authorization_servers, scopes_supported } =
            ResourceDocument::deserialize(document).map_err(|_| OauthError::Unreadable)?;
        let id = resource.unwrap_or_else(|| address.to_string());
        // Token untuk alamat lain tidak pernah diminta.
        let covers = Url::parse(&id).is_ok_and(|id| {
            let origin = format!("https://{}", address.host());
            let path = id.path().trim_end_matches('/');
            let inside = address.path().strip_prefix(path);
            Url::parse(&origin).is_ok_and(|own| own.origin() == id.origin())
                && inside.is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
        });
        if !covers {
            return Err(OauthError::Foreign);
        }
        let issuer = authorization_servers.into_iter().next().ok_or(OauthError::Unreadable)?;
        Ok(Self { id, issuer, scopes: scopes_supported })
    }

    /// Server versi lama tanpa keterangan: penerbitnya di alamat yang sama.
    pub fn of_origin(address: &BaseUrl) -> Self {
        let issuer = format!("https://{}", address.host());
        Self { id: address.to_string(), issuer, scopes: Vec::new() }
    }

    /// Yang diminta saat masuk: menurut penolakan servernya, atau menurut keterangannya.
    pub fn scope(&self, challenge: &Challenge, issuer: &Issuer) -> Option<String> {
        let mut scope = challenge.scope.clone().or_else(|| scope_of(&self.scopes.join(" ")));
        let can_stay = issuer.scopes.iter().any(|known| known == STAYS);
        if let Some(scope) =
            scope.as_mut().filter(|scope| can_stay && !scope.split(' ').any(|one| one == STAYS))
        {
            scope.push(' ');
            scope.push_str(STAYS);
        }
        scope
    }
}

/// Penerbit token.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issuer {
    pub id: String,
    pub authorize: String,
    pub token: String,
    pub register: Option<String>,
    /// Penerbit ini selalu menyertakan `iss` saat browser kembali.
    pub names_itself: bool,
    scopes: Vec<String>,
}

#[derive(Deserialize)]
struct IssuerDocument {
    issuer: String,
    authorization_endpoint: String,
    token_endpoint: String,
    #[serde(default)]
    registration_endpoint: Option<String>,
    #[serde(default)]
    code_challenge_methods_supported: Vec<String>,
    #[serde(default)]
    authorization_response_iss_parameter_supported: bool,
    #[serde(default)]
    scopes_supported: Vec<String>,
}

/// Tempat keterangan penerbitnya, menurut urutan mencobanya. Kosong bila alamatnya tidak bisa dibaca.
pub fn issuer_documents(issuer: &str) -> Vec<String> {
    const OAUTH: &str = "/.well-known/oauth-authorization-server";
    const OPENID: &str = "/.well-known/openid-configuration";
    let Some(url) = Url::parse(issuer).ok().filter(|url| url.has_host()) else { return Vec::new() };
    let (origin, path) = (url.origin().ascii_serialization(), url.path().trim_end_matches('/'));
    if path.is_empty() {
        return vec![format!("{origin}{OAUTH}"), format!("{origin}{OPENID}")];
    }
    vec![
        format!("{origin}{OAUTH}{path}"),
        format!("{origin}{OPENID}{path}"),
        format!("{origin}{path}{OPENID}"),
    ]
}

impl Issuer {
    /// `expected` adalah penerbit yang dipakai menyusun alamat dokumennya.
    pub fn read(document: &Value, expected: &str) -> Result<Self, OauthError> {
        let document = IssuerDocument::deserialize(document).map_err(|_| OauthError::Unreadable)?;
        if document.issuer.trim_end_matches('/') != expected.trim_end_matches('/') {
            return Err(OauthError::Foreign);
        }
        if !document.code_challenge_methods_supported.iter().any(|method| method == "S256") {
            return Err(OauthError::NoPkce);
        }
        Ok(Self {
            id: document.issuer,
            authorize: document.authorization_endpoint,
            token: document.token_endpoint,
            register: document.registration_endpoint,
            names_itself: document.authorization_response_iss_parameter_supported,
            scopes: document.scopes_supported,
        })
    }
}

/// COSMUS menurut penerbitnya.
#[derive(Clone, PartialEq, Eq)]
pub struct Client {
    pub id: String,
    pub secret: Option<String>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Client({}, rahasia: {})", self.id, self.secret.is_some())
    }
}

impl Client {
    /// Jawaban pendaftaran.
    pub fn read(document: &Value) -> Result<Self, OauthError> {
        let text = |key: &str| document.get(key).and_then(Value::as_str).filter(|text| !text.is_empty());
        let id = text("client_id").ok_or(OauthError::Unreadable)?;
        Ok(Self { id: id.into(), secret: text("client_secret").map(Into::into) })
    }
}

pub fn registration(redirect_uri: &str, scope: Option<&str>) -> Value {
    let mut body = json!({
        "client_name": CLIENT_NAME,
        "redirect_uris": [redirect_uri],
        "grant_types": ["authorization_code", "refresh_token"],
        "response_types": ["code"],
        "token_endpoint_auth_method": "none",
        "application_type": "native",
    });
    if let Some(scope) = scope {
        body["scope"] = scope.into();
    }
    body
}

/// Alamat yang dibuka di browser. `challenge` adalah sidik S256 dari rahasia PKCE.
pub fn authorize_url(
    issuer: &Issuer,
    client: &Client,
    redirect_uri: &str,
    (state, challenge): (&str, &str),
    resource: &Resource,
    scope: Option<&str>,
) -> Result<String, OauthError> {
    let mut url = Url::parse(&issuer.authorize).map_err(|_| OauthError::Unreadable)?;
    let own =
        ["response_type", "client_id", "redirect_uri", "state", "code_challenge", "code_challenge_method"];
    // Nilai milik COSMUS tidak boleh sudah diisi servernya.
    if url.query_pairs().any(|(name, _)| own.contains(&&*name) || matches!(&*name, "resource" | "scope")) {
        return Err(OauthError::Unreadable);
    }
    let mut query = url.query_pairs_mut();
    query
        .append_pair("response_type", "code")
        .append_pair("client_id", &client.id)
        .append_pair("redirect_uri", redirect_uri)
        .append_pair("state", state)
        .append_pair("code_challenge", challenge)
        .append_pair("code_challenge_method", "S256")
        .append_pair("resource", &resource.id);
    if let Some(scope) = scope {
        query.append_pair("scope", scope);
    }
    drop(query);
    Ok(url.into())
}

type Form = Vec<(&'static str, String)>;

pub fn exchange_form(
    client: &Client,
    code: &str,
    verifier: &str,
    redirect_uri: &str,
    resource: &str,
) -> Form {
    let form = vec![
        ("grant_type", "authorization_code".into()),
        ("code", code.into()),
        ("code_verifier", verifier.into()),
        ("redirect_uri", redirect_uri.into()),
        ("resource", resource.into()),
    ];
    signed(form, client)
}

pub fn refresh_form(client: &Client, refresh_token: &str, resource: &str) -> Form {
    let form = vec![
        ("grant_type", "refresh_token".into()),
        ("refresh_token", refresh_token.into()),
        ("resource", resource.into()),
    ];
    signed(form, client)
}

fn signed(mut form: Form, client: &Client) -> Form {
    form.push(("client_id", client.id.clone()));
    form.extend(client.secret.clone().map(|secret| ("client_secret", secret)));
    form
}

/// Token yang baru diterbitkan. Tidak pernah ditulis ke log.
#[derive(Clone, PartialEq, Eq)]
pub struct Tokens {
    pub access: String,
    pub refresh: Option<String>,
    /// Umur token aksesnya dalam detik, bila disebutkan.
    pub lasts_s: Option<i64>,
}

impl std::fmt::Debug for Tokens {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Tokens(refresh: {}, {:?} detik)", self.refresh.is_some(), self.lasts_s)
    }
}

impl Tokens {
    pub fn read(status: u16, document: &Value) -> Result<Self, OauthError> {
        if document.get("error").is_some() || status != 200 {
            return Err(OauthError::Refused);
        }
        let text = |key: &str| document.get(key).and_then(Value::as_str).filter(|text| !text.is_empty());
        let is_bearer = text("token_type").is_some_and(|kind| kind.eq_ignore_ascii_case("bearer"));
        let access = text("access_token").filter(|_| is_bearer).ok_or(OauthError::Unreadable)?;
        let lasts_s = document.get("expires_in").and_then(Value::as_i64).filter(|lasts| *lasts > 0);
        Ok(Self { access: access.into(), refresh: text("refresh_token").map(Into::into), lasts_s })
    }
}
