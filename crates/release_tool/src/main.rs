//! `cosmus-paket`: merakit berkas pembaruan dari bundel yang sudah ditandatangani dan dinotarisasi.

use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};

use cosmus_secure_store::{OsVault, Vault, Zeroizing};
use cosmus_updater::{Installed, Release, SigningKey, Version, pack, stage};

const HELP: &str = "\
Perakit berkas pembaruan COSMUS. Hanya untuk pemilik produk.

  cosmus-paket kunci-baru
      Membuat kunci rilis di Keychain, lalu mencetak kunci publik untuk build aplikasi.
  cosmus-paket kunci-publik
      Mencetak kunci publik yang sudah ada.
  cosmus-paket buat --bundel COSMUS.app --id id.cosmus.desktop --versi 0.2.0+20270101.900 --sistem 14.0
      --keluar COSMUS-0.2.0.cosmusupdate
      Merakit berkasnya, lalu memeriksanya lagi seperti COSMUS memeriksanya.

Lingkungan:
  COSMUS_UPDATE_PUBLIC_KEY    kunci publik yang ditanam di aplikasinya. Bila diisi, harus cocok dengan kuncinya
  COSMUS_UPDATE_KEY_FILE      berkas kunci 32 byte untuk pengujian, menggantikan Keychain";

const VAULT: OsVault = OsVault::new("COSMUS Penerbit Rilis");
const KEY: &str = "kunci-rilis";
const PUBLIC: &str = "COSMUS_UPDATE_PUBLIC_KEY";

type Failure = Box<dyn std::error::Error>;

fn main() -> ExitCode {
    match run(&std::env::args().skip(1).collect::<Vec<_>>()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("GAGAL: {error}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<(), Failure> {
    match args.split_first().map(|(command, rest)| (command.as_str(), rest)) {
        Some(("kunci-baru", [])) => {
            if stored_key()?.is_some() {
                let why = "kunci rilis sudah ada. COSMUS yang sudah terpasang hanya menerima kunci itu";
                return Err(why.into());
            }
            let key = SigningKey::generate()?;
            match key_file() {
                Some(path) => write_new(&path, &*key.seed())?,
                None => VAULT.write(KEY, &*key.seed())?,
            }
            println!("{PUBLIC}={}", key.public());
        }
        Some(("kunci-publik", [])) => println!("{PUBLIC}={}", needed_key()?.public()),
        Some(("buat", rest)) => make(&options(rest)?)?,
        _ => println!("{HELP}"),
    }
    Ok(())
}

fn make(options: &HashMap<String, String>) -> Result<(), Failure> {
    let needed = |name: &str| options.get(name).ok_or_else(|| format!("--{name} harus diisi"));
    let key = needed_key()?;
    let public = key.public();
    if std::env::var(PUBLIC).is_ok_and(|embedded| embedded.trim() != public.to_string()) {
        return Err(
            "kunci rilis ini bukan pasangan kunci publik di aplikasinya. COSMUS akan menolaknya".into()
        );
    }
    let release = Release {
        id: needed("id")?.clone(),
        version: needed("versi")?.parse()?,
        target: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
        system: needed("sistem")?.parse()?,
        schemas: cosmus_storage_sqlite::schemas(),
    };
    let out = Path::new(needed("keluar")?);
    write_new(out, &pack(Path::new(needed("bundel")?), &release, &key)?)?;

    // Dibaca ulang seperti COSMUS versi sebelumnya membacanya. Yang tidak lolos tidak ditinggalkan.
    let earlier = Installed {
        id: &release.id,
        version: "0.0.0".parse::<Version>()?,
        target: &release.target,
        system: release.system,
        schemas: release.schemas.clone(),
    };
    let folder = out.with_added_extension("periksa");
    match stage(out, &public, &earlier, &folder) {
        Ok(staged) => staged.discard(),
        Err(error) => {
            fs::remove_file(out)?;
            return Err(error.into());
        }
    }
    println!("{} {}", release.id, release.version);
    Ok(())
}

fn options(args: &[String]) -> Result<HashMap<String, String>, Failure> {
    let (mut found, mut args) = (HashMap::new(), args.iter());
    while let Some(arg) = args.next() {
        let name = arg.strip_prefix("--").ok_or_else(|| format!("{arg} tidak dikenal"))?;
        if !["bundel", "id", "versi", "sistem", "keluar"].contains(&name) {
            return Err(format!("--{name} tidak dikenal").into());
        }
        let value = args.next().ok_or_else(|| format!("--{name} butuh nilai"))?;
        found.insert(name.to_owned(), value.clone());
    }
    Ok(found)
}

fn key_file() -> Option<PathBuf> {
    std::env::var_os("COSMUS_UPDATE_KEY_FILE").map(PathBuf::from)
}

fn stored_key() -> Result<Option<SigningKey>, Failure> {
    let seed = match key_file() {
        Some(path) if path.exists() => Some(Zeroizing::new(fs::read(path)?)),
        Some(_) => None,
        None => VAULT.read(KEY)?,
    };
    let Some(seed) = seed else { return Ok(None) };
    let seed: &[u8; 32] = seed.as_slice().try_into().map_err(|_| "isi kunci rilis rusak")?;
    Ok(Some(SigningKey::from_seed(seed)))
}

fn needed_key() -> Result<SigningKey, Failure> {
    Ok(stored_key()?.ok_or("kunci rilis belum ada. Jalankan `cosmus-paket kunci-baru` dulu")?)
}

/// Berkas yang sudah ada tidak pernah ditimpa, dan hanya pemiliknya yang bisa membacanya.
fn write_new(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(content)
}
