//! `cosmus-lisensi`: menerbitkan lisensi uji coba dari bukti yang sudah diterima.

use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::{self, Write},
    path::{Path, PathBuf},
    process::ExitCode,
    time::{SystemTime, UNIX_EPOCH},
};

use cosmus_pilot::{License, SigningKey, day_start, moment};
use cosmus_pilot_issuer::{Ledger, Request, issue};
use cosmus_secure_store::{OsVault, Vault, Zeroizing};

const HELP: &str = "\
Penerbit lisensi uji coba COSMUS. Hanya untuk pemilik produk.

  cosmus-lisensi kunci-baru
      Membuat kunci penerbit di Keychain, lalu mencetak kunci publik untuk build aplikasi.
  cosmus-lisensi kunci-publik
      Mencetak kunci publik yang sudah ada.
  cosmus-lisensi terbitkan --bukti bukti.pdf --id CSM-XXXXXXXX --mulai 2027-01-09 --hari N [--keluar berkas]
      Mencocokkan PDF dengan ID dari pesan WhatsApp, lalu menerbitkan lisensinya.
      --instalasi ID   hanya berlaku di satu perangkat (ID-nya tampil di layar aktivasi peserta)
      --ganti          menerbitkan lisensi baru untuk bukti yang sudah punya lisensi
  cosmus-lisensi periksa lisensi.txt
      Menampilkan isi lisensi tanpa menampilkan kodenya.
  cosmus-lisensi daftar
      Menampilkan lisensi yang pernah diterbitkan.

Lingkungan:
  PILOT_LICENSE_REFERENCE     nilai referensi milik pemilik produk, disimpan di catatan penerbitan
  COSMUS_ISSUER_LEDGER        lokasi catatan, bila bukan folder data pengguna
  COSMUS_ISSUER_KEY_FILE      berkas kunci 32 byte untuk pengujian, menggantikan Keychain";

const VAULT: OsVault = OsVault::new("COSMUS Penerbit Lisensi");
const KEY: &str = "kunci-penerbit";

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
    let (command, rest) = args.split_first().map_or(("", args), |(command, rest)| (command.as_str(), rest));
    match command {
        "kunci-baru" => {
            if stored_key()?.is_some() {
                return Err(
                    "kunci penerbit sudah ada. Menggantinya membuat semua lisensi lama tidak berlaku".into(),
                );
            }
            let key = SigningKey::generate()?;
            match key_file() {
                Some(path) => write_private(&path, &*key.seed())?,
                None => VAULT.write(KEY, &*key.seed())?,
            }
            println!("PILOT_LICENSE_PUBLIC_KEY={}", key.public());
        }
        "kunci-publik" => println!("PILOT_LICENSE_PUBLIC_KEY={}", needed_key()?.public()),
        "terbitkan" => {
            let options = options(rest)?;
            let needed = |name: &str| options.get(name).ok_or_else(|| format!("--{name} harus diisi"));
            let reference =
                std::env::var("PILOT_LICENSE_REFERENCE").ok().filter(|value| !value.trim().is_empty());
            let request = Request {
                pdf: &fs::read(needed("bukti")?)?,
                evidence_id: needed("id")?,
                starts_at_ms: day_start(needed("mulai")?).ok_or("--mulai harus berbentuk 2027-01-09")?,
                days: needed("hari")?.parse().map_err(|_| "--hari harus berupa angka")?,
                installation_id: options.get("instalasi").map(String::as_str),
                reference: reference.as_deref(),
                may_replace: options.contains_key("ganti"),
                now_ms: now_ms(),
            };
            // Diperiksa sebelum terbit, supaya tidak ada lisensi yang tercatat tanpa kodenya sampai ke pemilik produk.
            if let Some(path) = options.get("keluar").filter(|path| Path::new(path).exists()) {
                return Err(format!("{path} sudah ada. Pilih nama berkas lain").into());
            }
            let (code, issued) = issue(&needed_key()?, &ledger()?, &request)?;
            eprintln!("Lisensi {} untuk peserta {}", issued.license_id, issued.participant_id);
            eprintln!("Berlaku {} sampai {}", moment(issued.starts_at_ms), moment(issued.expires_at_ms));
            match options.get("keluar") {
                Some(path) => write_private(Path::new(path), format!("{code}\n").as_bytes())?,
                None => println!("{code}"),
            }
        }
        "periksa" => {
            let path = rest.first().ok_or("sebutkan berkas lisensinya")?;
            let license = License::read(&fs::read_to_string(path)?, &needed_key()?.public())?;
            let claims = license.claims();
            println!("ID {}\nPeserta {}\nBukti {}", claims.id, claims.participant_id, claims.evidence_id);
            println!("Berlaku {} sampai {}", moment(claims.starts_at_ms), moment(claims.expires_at_ms));
            match license.check(now_ms()) {
                Ok(()) => println!("Status: berlaku sekarang"),
                Err(error) => println!("Status: {error}"),
            }
        }
        "daftar" => {
            for issued in ledger()?.read()? {
                println!(
                    "{}  {}  {}  sampai {}",
                    issued.license_id,
                    issued.evidence_id,
                    issued.participant_id,
                    moment(issued.expires_at_ms)
                );
            }
        }
        _ => println!("{HELP}"),
    }
    Ok(())
}

fn options(args: &[String]) -> Result<HashMap<String, String>, Failure> {
    let (mut found, mut args) = (HashMap::new(), args.iter());
    while let Some(arg) = args.next() {
        let name = arg.strip_prefix("--").ok_or_else(|| format!("{arg} tidak dikenal"))?;
        let value = match name {
            "ganti" => String::new(),
            "bukti" | "id" | "mulai" | "hari" | "instalasi" | "keluar" => {
                args.next().ok_or_else(|| format!("--{name} butuh nilai"))?.clone()
            }
            _ => return Err(format!("--{name} tidak dikenal").into()),
        };
        found.insert(name.to_owned(), value);
    }
    Ok(found)
}

fn key_file() -> Option<PathBuf> {
    std::env::var_os("COSMUS_ISSUER_KEY_FILE").map(PathBuf::from)
}

fn stored_key() -> Result<Option<SigningKey>, Failure> {
    let seed = match key_file() {
        Some(path) if path.exists() => Some(Zeroizing::new(fs::read(path)?)),
        Some(_) => None,
        None => VAULT.read(KEY)?,
    };
    let Some(seed) = seed else { return Ok(None) };
    let seed: &[u8; 32] = seed.as_slice().try_into().map_err(|_| "isi kunci penerbit rusak")?;
    Ok(Some(SigningKey::from_seed(seed)))
}

fn needed_key() -> Result<SigningKey, Failure> {
    Ok(stored_key()?.ok_or("kunci penerbit belum ada. Jalankan `cosmus-lisensi kunci-baru` dulu")?)
}

/// Kunci dan kode lisensi hanya boleh dibaca pemilik berkasnya. Berkas yang sudah ada tidak pernah ditimpa.
fn write_private(path: &Path, content: &[u8]) -> io::Result<()> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)?.write_all(content)
}

fn ledger() -> Result<Ledger, Failure> {
    let path = match std::env::var_os("COSMUS_ISSUER_LEDGER") {
        Some(path) => PathBuf::from(path),
        None => dirs::data_local_dir()
            .ok_or("folder data pengguna tidak ditemukan")?
            .join("COSMUS Penerbit/catatan.jsonl"),
    };
    Ok(Ledger::at(&path))
}

fn now_ms() -> i64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
}
