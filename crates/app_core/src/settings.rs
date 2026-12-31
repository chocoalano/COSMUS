//! Konfigurasi build. Aturannya ada di `docs/08-sso-integration.md` bagian "Konfigurasi".

use std::{
    collections::HashMap,
    ops::RangeInclusive,
    path::{Path, PathBuf},
};

use cosmus_egress::{Build, Issuer};
use cosmus_local_runtime::manifest::FOLDER;
use secrecy::SecretString;

use crate::cloud::KEY_BYTES;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SettingsError {
    #[error("{0} belum diisi")]
    Missing(&'static str),
    #[error("alamat SSO-AUTH tidak sah")]
    InvalidIssuer,
    #[error("build ini tidak memuat alamat SSO-AUTH")]
    NotEmbedded,
    #[error("folder data pengguna tidak ditemukan")]
    NoDataFolder,
    #[error("nilai {0} tidak sah")]
    Invalid(&'static str),
}

/// `OPENAI_API_KEY` dan `OPENAI_API_BASE` dari environment atau dari file yang ditunjuk orangnya. Ini hanya tawaran untuk mengisi kolom koneksi, dan
/// pengguna tetap melihat alamatnya sebelum menghubungkan.
#[derive(Debug, Clone)]
pub struct Offered {
    /// `None` berarti OpenAI sendiri.
    pub base: Option<String>,
    pub key: SecretString,
}

#[derive(Debug, Clone)]
pub struct Settings {
    pub issuer: Issuer,
    pub client_id: String,
    pub data_dir: PathBuf,
    /// Nama entri vault, terlihat pengguna di Keychain atau Credential Manager.
    pub vault_service: &'static str,
    pub force_offline: bool,
    pub is_development: bool,
    /// Tugas boleh dijawab dengan contoh tetap. Hanya di build pengembangan, dan hanya bila diminta.
    pub is_simulated: bool,
    /// Bobot model dan unduhan yang belum selesai.
    pub model_cache: PathBuf,
    /// Runtime GGUF sesuai manifest.
    pub runtime_dir: PathBuf,
    /// Konteks terbesar untuk model lokal.
    pub max_context: u32,
    pub offered: Option<Offered>,
    /// Hanya terisi di build uji coba.
    #[cfg(feature = "pilot")]
    pub pilot: Option<crate::pilot::PilotConfig>,
}

const CONTEXT: RangeInclusive<u32> = 256..=32_768;
const DEFAULT_CONTEXT: u32 = 8_192;
pub(crate) const KEY_NAME: &str = "OPENAI_API_KEY";
/// Nama kedua dipakai SDK OpenAI yang lebih baru.
pub(crate) const BASE_NAMES: [&str; 2] = ["OPENAI_API_BASE", "OPENAI_BASE_URL"];

impl Settings {
    pub fn load() -> Result<Self, SettingsError> {
        let base = dirs::data_local_dir().ok_or(SettingsError::NoDataFolder)?;
        #[cfg(feature = "pilot")]
        return Self::resolve_pilot(Build::CURRENT, &environment(), &base);
        #[cfg(not(feature = "pilot"))]
        {
            let embedded = match (option_env!("COSMUS_SSO_ISSUER"), option_env!("COSMUS_SSO_CLIENT_ID")) {
                (Some(issuer), Some(client_id)) => Some((issuer, client_id)),
                _ => None,
            };
            Self::resolve(Build::CURRENT, embedded, &environment(), &base)
        }
    }

    /// Build rilis hanya memakai nilai yang tertanam. Selain itu, satu variabel cukup untuk mengarahkan login ke
    /// server palsu.
    pub fn resolve(
        build: Build,
        embedded: Option<(&str, &str)>,
        env: &HashMap<String, String>,
        base: &Path,
    ) -> Result<Self, SettingsError> {
        let given = |name: &'static str| {
            env.get(name).filter(|value| !value.is_empty()).ok_or(SettingsError::Missing(name))
        };
        let is_development = build == Build::Development;
        let (issuer, client_id, data_dir) = if is_development {
            let data_dir = given("COSMUS_DEV_DATA_DIR").map(PathBuf::from);
            let issuer = given("COSMUS_DEV_SSO_ISSUER")?.as_str();
            let client_id = given("COSMUS_DEV_SSO_CLIENT_ID")?.as_str();
            (issuer, client_id, data_dir.unwrap_or_else(|_| base.join("COSMUS Pengembangan")))
        } else {
            let (issuer, client_id) =
                embedded.filter(|(_, client_id)| !client_id.is_empty()).ok_or(SettingsError::NotEmbedded)?;
            (issuer, client_id, base.join("COSMUS"))
        };
        // Satu alamat publik tanpa TLS yang diizinkan pemilik. Build rilis menolaknya, juga bila tertanam.
        let plain = given("COSMUS_DEV_SSO_PLAIN_HTTP").ok().filter(|_| is_development).map(String::as_str);
        // Folder pilihan hanya berlaku saat pengembangan.
        let folder = |name: &'static str| match given(name).ok().filter(|_| is_development).map(PathBuf::from)
        {
            Some(path) if !path.is_absolute() => Err(SettingsError::Invalid(name)),
            path => Ok(path),
        };
        let max_context = match given("COSMUS_MAX_CONTEXT_TOKENS") {
            Ok(value) => value.parse().ok().filter(|context| CONTEXT.contains(context)),
            Err(_) => Some(DEFAULT_CONTEXT),
        };
        let base_address = BASE_NAMES.into_iter().find_map(|name| given(name).ok()).cloned();
        let key = given(KEY_NAME).ok().filter(|key| key.len() <= *KEY_BYTES.end());
        Ok(Self {
            offered: key.map(|key| Offered { base: base_address, key: key.as_str().into() }),
            model_cache: folder("COSMUS_DEV_MODEL_CACHE_DIR")?.unwrap_or_else(|| data_dir.join("cache")),
            runtime_dir: folder("COSMUS_DEV_RUNTIME_DIR")?.unwrap_or_else(|| bundled_runtime(is_development)),
            max_context: max_context.ok_or(SettingsError::Invalid("COSMUS_MAX_CONTEXT_TOKENS"))?,
            issuer: Issuer::parse_allowing(issuer, build, plain).map_err(|_| SettingsError::InvalidIssuer)?,
            client_id: client_id.to_owned(),
            data_dir,
            vault_service: if is_development { "COSMUS Pengembangan" } else { "COSMUS" },
            force_offline: env.get("COSMUS_FORCE_OFFLINE").is_some_and(|value| value == "true"),
            is_simulated: is_development && given("COSMUS_DEV_SIMULATOR").is_ok_and(|value| value == "true"),
            is_development,
            #[cfg(feature = "pilot")]
            pilot: None,
        })
    }

    /// Profil uji coba punya folder data dan entri vault sendiri, sehingga tidak pernah menyentuh data build SSO.
    #[cfg(feature = "pilot")]
    pub fn resolve_pilot(
        build: Build,
        env: &HashMap<String, String>,
        base: &Path,
    ) -> Result<Self, SettingsError> {
        let is_development = build == Build::Development;
        let folder =
            env.get("COSMUS_DEV_PILOT_DATA_DIR").filter(|_| is_development).filter(|dir| !dir.is_empty());
        let folder = folder.map_or_else(
            || base.join(if is_development { "COSMUS Pilot Pengembangan" } else { "COSMUS Pilot" }),
            PathBuf::from,
        );
        let mut env = env.clone();
        let own = [
            ("COSMUS_DEV_SSO_ISSUER", crate::pilot::PILOT_ISSUER.to_owned()),
            ("COSMUS_DEV_SSO_CLIENT_ID", "cosmus-pilot".to_owned()),
            ("COSMUS_DEV_DATA_DIR", folder.to_string_lossy().into_owned()),
        ];
        env.extend(own.map(|(name, value)| (name.to_owned(), value)));
        let mut settings =
            Self::resolve(build, Some((crate::pilot::PILOT_ISSUER, "cosmus-pilot")), &env, base)?;
        settings.data_dir = folder;
        settings.model_cache = settings.data_dir.join("cache");
        settings.vault_service = if is_development { "COSMUS Pilot Pengembangan" } else { "COSMUS Pilot" };
        settings.pilot = Some(crate::pilot::PilotConfig::load(is_development, &env)?);
        Ok(settings)
    }
}

/// Saat pengembangan, tempat `scripts/runtime.sh` memasangnya. Di build rilis, bersama aplikasinya. Di bundel macOS,
/// folder `MacOS` hanya boleh berisi kode, sedangkan runtime juga membawa lisensinya.
fn bundled_runtime(is_development: bool) -> PathBuf {
    // `cfg!` membuat jalur komputer perakit tidak ikut ke build rilis.
    if cfg!(debug_assertions) && is_development {
        return Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime").join(FOLDER);
    }
    let program = std::env::current_exe().unwrap_or_default();
    let beside = program.parent().unwrap_or(Path::new("/"));
    match beside.parent().filter(|_| cfg!(target_os = "macos")) {
        Some(contents) => contents.join("Resources/runtime"),
        None => beside.join("runtime"),
    }
}

fn environment() -> HashMap<String, String> {
    #[cfg(debug_assertions)]
    let mut env = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.env"))
        .map(|text| parse_env(&text))
        .unwrap_or_default();
    #[cfg(all(debug_assertions, feature = "pilot"))]
    if let Ok(text) = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../../.env.pilot")) {
        env.extend(parse_env(&text));
    }
    #[cfg(not(debug_assertions))]
    let mut env = HashMap::new();
    env.extend(
        std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?))),
    );
    env
}

/// Baris `NAMA=nilai`. Tanpa perluasan variabel, sehingga yang tertulis itulah nilainya.
pub fn parse_env(text: &str) -> HashMap<String, String> {
    let lines = text.lines().map(str::trim).filter(|line| !line.starts_with('#'));
    let pairs = lines.filter_map(|line| line.split_once('='));
    pairs.map(|(name, value)| (name.trim().to_owned(), value.trim().trim_matches('"').to_owned())).collect()
}
