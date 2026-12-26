//! Jalur ke provider cloud. Isi hanya keluar bersama [`EgressPermit`] yang digest-nya cocok.

use std::{
    error::Error,
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use cosmus_approval::EgressPermit;
use cosmus_domain::{
    address::BaseUrl,
    work::{Provider, Region},
};
use http::{HeaderMap, HeaderValue, Method, header::CONTENT_TYPE};
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use secrecy::{ExposeSecret, SecretString};
use sha2::{Digest, Sha256};
use url::Url;

use crate::{EgressError, Limits};

/// Satu provider di alamatnya yang tertanam, atau satu layanan yang kompatibel di alamat dasar pilihan pengguna.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Destination {
    host: String,
}

impl Destination {
    pub fn new(
        provider: Provider,
        region: Option<Region>,
        base: Option<BaseUrl>,
    ) -> Result<Self, EgressError> {
        if !provider.accepts(region, base.as_ref()) {
            return Err(EgressError::NotAllowed);
        }
        let host = provider.host(region).or_else(|| base.map(|base| base.host().to_owned()));
        host.map(|host| Self { host }).ok_or(EgressError::NotAllowed)
    }

    /// Nama domain, dengan port bila bukan 443.
    pub fn host(&self) -> &str {
        &self.host
    }
}

/// Satu permintaan, persis seperti yang akan dikirim. Kuncinya baru ditambahkan saat pengiriman.
#[derive(Clone, PartialEq, Eq)]
pub struct Parcel {
    destination: Destination,
    path: String,
    query: Option<&'static str>,
    headers: Vec<(&'static str, &'static str)>,
    body: String,
}

impl Parcel {
    pub fn new(
        destination: Destination,
        path: impl Into<String>,
        query: Option<&'static str>,
        headers: &[(&'static str, &'static str)],
        body: String,
    ) -> Self {
        Self { destination, path: path.into(), query, headers: headers.to_vec(), body }
    }

    /// `egress_digest` di `docs/03-database.md`. Panjang tiap bagian ikut dihitung, sehingga batasnya tidak bisa
    /// digeser.
    pub fn digest(&self) -> [u8; 32] {
        let mut digest = Sha256::new_with_prefix(b"cosmus-egress/1");
        let mut add = |part: &str| {
            digest.update((part.len() as u64).to_be_bytes());
            digest.update(part.as_bytes());
        };
        for part in [self.destination.host(), &self.path, self.query.unwrap_or_default(), &self.body] {
            add(part);
        }
        for (name, value) in &self.headers {
            add(name);
            add(value);
        }
        digest.finalize().into()
    }
}

/// Isinya adalah pekerjaan pengguna, jadi tidak pernah ditulis ke log.
impl fmt::Debug for Parcel {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Parcel({}, {} byte)", self.destination.host(), self.body.len())
    }
}

/// Kunci API dan header tempatnya. Tidak pernah berada di alamat.
#[derive(Clone, Copy)]
pub struct Credential<'a> {
    pub header: &'static str,
    pub prefix: &'static str,
    pub secret: &'a SecretString,
}

pub struct ProviderEgress {
    client: reqwest::Client,
    is_offline: bool,
    limits: Limits,
    #[cfg(feature = "test-support")]
    base: Option<Url>,
}

impl ProviderEgress {
    /// `limits.total` mencakup seluruh jawaban sampai byte terakhir.
    pub fn new(is_offline: bool, limits: Limits) -> Result<Self, EgressError> {
        Self::with(is_offline, limits, Lookup::System)
    }

    /// Semua provider diarahkan ke satu server palsu.
    #[cfg(feature = "test-support")]
    pub fn reaching(base: Url, is_offline: bool, limits: Limits) -> Result<Self, EgressError> {
        Ok(Self { base: Some(base), ..Self::new(is_offline, limits)? })
    }

    /// DNS selalu menjawab `addresses`. Pemeriksaan alamatnya tetap berjalan.
    #[cfg(feature = "test-support")]
    pub fn resolving(addresses: Vec<SocketAddr>, limits: Limits) -> Result<Self, EgressError> {
        Self::with(false, limits, Lookup::Fixed(addresses))
    }

    fn with(is_offline: bool, limits: Limits, lookup: Lookup) -> Result<Self, EgressError> {
        let client = client(limits.connect, lookup).timeout(limits.total);
        let client = client.build().map_err(|_| EgressError::Setup)?;
        Ok(Self {
            client,
            is_offline,
            limits,
            #[cfg(feature = "test-support")]
            base: None,
        })
    }

    /// Mengirim isi yang disetujui, satu kali. Izinnya habis di sini.
    pub async fn send(
        &self,
        permit: EgressPermit,
        parcel: &Parcel,
        credential: Credential<'_>,
    ) -> Result<Answer, EgressError> {
        if *permit.digest() != parcel.digest() {
            return Err(EgressError::NotApproved);
        }
        let url = self.url(&parcel.destination, &parcel.path, parcel.query)?;
        let mut headers = headers(&parcel.headers, credential)?;
        headers.insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
        self.execute(self.client.request(Method::POST, url).headers(headers).body(parcel.body.clone())).await
    }

    /// Membaca keterangan sebuah model. Tidak membawa isi, jadi tidak memerlukan izin per run.
    pub async fn look_up(
        &self,
        destination: Destination,
        path: &str,
        extra: &[(&'static str, &'static str)],
        credential: Credential<'_>,
    ) -> Result<Answer, EgressError> {
        let url = self.url(&destination, path, None)?;
        self.execute(self.client.request(Method::GET, url).headers(headers(extra, credential)?)).await
    }

    fn url(&self, destination: &Destination, path: &str, query: Option<&str>) -> Result<Url, EgressError> {
        let own = Url::parse(&format!("https://{}", destination.host())).map_err(|_| EgressError::NotAllowed);
        #[cfg(feature = "test-support")]
        let own = self.base.clone().map_or(own, Ok);
        let mut url = own?;
        url.set_path(path);
        url.set_query(query);
        Ok(url)
    }

    async fn execute(&self, request: reqwest::RequestBuilder) -> Result<Answer, EgressError> {
        if self.is_offline {
            return Err(EgressError::Offline);
        }
        let answer = request.send().await.map_err(|error| refused(&error))?;
        Ok(Answer::limited(answer, self.limits.body))
    }
}

/// Klien untuk alamat di internet publik.
pub(crate) fn client(connect: Duration, lookup: Lookup) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .retry(reqwest::retry::never())
        // Proxy dari environment akan memilih alamat akhirnya sendiri, di luar pemeriksaan di bawah.
        .no_proxy()
        .pool_max_idle_per_host(0)
        .connect_timeout(connect)
        .dns_resolver(Arc::new(PublicOnly(Arc::new(lookup))))
        .user_agent(concat!("COSMUS/", env!("CARGO_PKG_VERSION")))
}

/// Permintaan yang tidak memperoleh jawaban.
pub(crate) fn refused(error: &reqwest::Error) -> EgressError {
    if !error.is_connect() {
        broken(error)
    } else if is_blocked(error) {
        EgressError::Blocked
    } else {
        EgressError::NotSent
    }
}

fn headers(
    extra: &[(&'static str, &'static str)],
    credential: Credential<'_>,
) -> Result<HeaderMap, EgressError> {
    let mut headers = HeaderMap::new();
    for (name, value) in extra {
        headers.insert(*name, HeaderValue::from_static(value));
    }
    let secret = format!("{}{}", credential.prefix, credential.secret.expose_secret());
    let mut secret = HeaderValue::from_str(&secret).map_err(|_| EgressError::NotAllowed)?;
    secret.set_sensitive(true);
    headers.insert(credential.header, secret);
    Ok(headers)
}

/// Permintaannya mungkin sudah diterima. Isi error tidak diteruskan karena bisa memuat alamat.
pub(crate) fn broken(error: &reqwest::Error) -> EgressError {
    if error.is_timeout() { EgressError::TimedOut } else { EgressError::Uncertain }
}

/// Jawaban yang dibaca sepotong demi sepotong. Melepasnya memutus koneksi.
#[derive(Debug)]
pub struct Answer {
    answer: reqwest::Response,
    left: usize,
}

impl Answer {
    /// `most` adalah ukuran isi terbesar dalam byte.
    pub(crate) fn limited(answer: reqwest::Response, most: usize) -> Self {
        Self { answer, left: most }
    }

    pub fn status(&self) -> u16 {
        self.answer.status().as_u16()
    }

    pub fn header(&self, name: &str) -> Option<&str> {
        self.answer.headers().get(name)?.to_str().ok()
    }

    /// `None` bila jawabannya sudah lengkap.
    pub async fn chunk(&mut self) -> Result<Option<Vec<u8>>, EgressError> {
        let Some(chunk) = self.answer.chunk().await.map_err(|error| broken(&error))? else {
            return Ok(None);
        };
        self.left = self.left.checked_sub(chunk.len()).ok_or(EgressError::TooLarge)?;
        Ok(Some(chunk.to_vec()))
    }
}

pub(crate) enum Lookup {
    System,
    #[cfg(feature = "test-support")]
    Fixed(Vec<SocketAddr>),
}

/// DNS yang menolak nama bila salah satu alamatnya bukan alamat publik.
struct PublicOnly(Arc<Lookup>);

#[derive(Debug, thiserror::Error)]
#[error("alamatnya tidak berada di internet publik")]
struct NotPublic;

impl Resolve for PublicOnly {
    fn resolve(&self, name: Name) -> Resolving {
        let lookup = self.0.clone();
        Box::pin(async move {
            let found: Vec<SocketAddr> = match &*lookup {
                Lookup::System => tokio::net::lookup_host((name.as_str(), 0)).await?.collect(),
                #[cfg(feature = "test-support")]
                Lookup::Fixed(addresses) => addresses.clone(),
            };
            if !found.iter().all(|address| is_public(address.ip())) {
                return Err(NotPublic.into());
            }
            Ok(Box::new(found.into_iter()) as Addrs)
        })
    }
}

fn is_blocked(error: &(dyn Error + 'static)) -> bool {
    error.is::<NotPublic>() || error.source().is_some_and(is_blocked)
}

/// Alamat unicast global. Alamat IPv6 yang membungkus IPv4 dinilai dari IPv4-nya.
pub fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => is_public_v6(address),
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    let is_special = address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_documentation()
        || a == 0
        || (a == 100 && (64..128).contains(&b))
        || (a, b, c) == (192, 0, 0)
        || (a == 198 && (b == 18 || b == 19))
        || a >= 224;
    !is_special
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    let embedded = |high: u16, low: u16| {
        let ([a, b], [c, d]) = (high.to_be_bytes(), low.to_be_bytes());
        is_public_v4(Ipv4Addr::new(a, b, c, d))
    };
    match address.segments() {
        // IPv4-mapped dan NAT64.
        [0, 0, 0, 0, 0, 0xffff, high, low] | [0x64, 0xff9b, 0, 0, 0, 0, high, low] => embedded(high, low),
        // 6to4.
        [0x2002, high, low, ..] => embedded(high, low),
        // Teredo dan alamat contoh.
        [0x2001, 0 | 0x0db8, ..] => false,
        [first, ..] => first & 0xe000 == 0x2000,
    }
}
