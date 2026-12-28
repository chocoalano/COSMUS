//! Bentuk berkasnya: tanda pengenal, panjang keterangan, keterangan JSON, tanda tangan 64 byte, lalu isinya. Tanda
//! tangannya mencakup keterangan, dan keterangan mencakup sidik jari isinya.

use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Read, Seek, Write},
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{PublicKey, SigningKey, UpdateError, Version, archive};

const MAGIC: &[u8; 8] = b"COSMUSU1";
const LONGEST_MANIFEST: usize = 16 * 1024;
const SIGNATURE: usize = 64;
/// Bundel yang sah jauh lebih kecil. Batas ini menahan berkas yang salah pilih.
const LARGEST: u64 = 2 * 1024 * 1024 * 1024;
const PAYLOAD: &str = "isi";
/// Tanpa akhiran `.app`, supaya macOS tidak menawarkan salinan ini sebagai aplikasi kedua.
const BUNDLE: &str = "bundel";

/// Yang dinyatakan penerbit tentang versi di dalam paketnya.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Release {
    /// Pengenal bundel. Paket untuk build lain tidak bisa saling menggantikan.
    pub id: String,
    pub version: Version,
    /// Sistem dan prosesornya, seperti `macos-aarch64`.
    pub target: String,
    /// Versi sistem operasi terendah.
    pub system: Version,
    /// Jumlah migrasi yang dikenal versi ini untuk setiap database. Data yang lebih maju tidak akan bisa dibukanya.
    pub schemas: BTreeMap<String, usize>,
}

/// Yang sedang berjalan di perangkat ini.
#[derive(Debug, Clone)]
pub struct Installed<'a> {
    pub id: &'a str,
    pub version: Version,
    pub target: &'a str,
    pub system: Version,
    pub schemas: BTreeMap<String, usize>,
}

#[derive(Serialize, Deserialize)]
struct Manifest {
    #[serde(flatten)]
    release: Release,
    payload: Payload,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Payload {
    bytes: u64,
    sha256: String,
    unpacked_bytes: u64,
}

/// Versi baru yang sudah diperiksa dan dibuka di folder milik COSMUS sendiri. Berkas yang dipilih tidak dipakai lagi.
#[derive(Debug)]
pub struct Staged {
    release: Release,
    folder: PathBuf,
}

/// Merakit paket dari sebuah bundel. Hanya dipakai saat merilis.
pub fn pack(bundle: &Path, release: &Release, key: &SigningKey) -> Result<Vec<u8>, UpdateError> {
    let (payload, unpacked_bytes) = archive::write(bundle)?;
    seal(release, &payload, unpacked_bytes, key)
}

pub fn seal(
    release: &Release,
    payload: &[u8],
    unpacked_bytes: u64,
    key: &SigningKey,
) -> Result<Vec<u8>, UpdateError> {
    let about =
        Payload { bytes: payload.len() as u64, sha256: hex(&Sha256::digest(payload)), unpacked_bytes };
    let manifest = serde_json::to_vec(&Manifest { release: release.clone(), payload: about })
        .map_err(|_| UpdateError::Damaged)?;
    let length = u32::try_from(manifest.len()).map_err(|_| UpdateError::Damaged)?;
    Ok([&MAGIC[..], &length.to_le_bytes(), &manifest, &key.sign(&manifest), payload].concat())
}

/// Letak isi di dalam sebuah paket.
pub fn payload_start(package: &[u8]) -> Option<usize> {
    let length = package.get(MAGIC.len()..MAGIC.len() + 4)?;
    let length = u32::from_le_bytes(length.try_into().ok()?);
    Some(MAGIC.len() + 4 + usize::try_from(length).ok()? + SIGNATURE)
}

/// Memeriksa berkas pilihan orangnya, lalu menyalin dan membukanya di `folder`. Aplikasi yang terpasang belum disentuh.
///
/// Isi `folder` baru dibuang sesudah tanda tangan dan versinya diterima, karena di sana versi sebelumnya disimpan.
pub fn stage(
    file: &Path,
    key: &PublicKey,
    installed: &Installed<'_>,
    folder: &Path,
) -> Result<Staged, UpdateError> {
    let mut file = open(file)?;
    let size = file.metadata()?.len();
    let (manifest, start) = manifest(&mut file, key)?;
    let Manifest { release, payload } = manifest;
    fits(&release, installed)?;
    if payload.bytes > LARGEST || start.checked_add(payload.bytes) != Some(size) {
        return Err(UpdateError::Damaged);
    }
    clear(folder)?;
    let staged = Staged { release, folder: folder.to_owned() };
    match unpack(&mut file, &payload, folder) {
        Ok(()) => Ok(staged),
        Err(error) => {
            staged.discard();
            Err(error)
        }
    }
}

impl Staged {
    pub fn release(&self) -> &Release {
        &self.release
    }

    pub fn bundle(&self) -> PathBuf {
        self.folder.join(BUNDLE)
    }

    /// Menukar aplikasi yang terpasang dengan versi ini dalam satu langkah, lalu mengembalikan tempat versi
    /// sebelumnya. Proses yang mati di tengahnya meninggalkan salah satunya secara utuh.
    pub fn swap(self, current: &Path) -> Result<PathBuf, UpdateError> {
        let bundle = self.bundle();
        match exchange(&bundle, current) {
            Ok(()) => Ok(bundle),
            Err(error) => {
                self.discard();
                Err(error)
            }
        }
    }

    /// Yang tidak terhapus di sini dibuang oleh pemeriksaan berikutnya.
    pub fn discard(self) {
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn open(path: &Path) -> Result<File, UpdateError> {
    let mut options = File::options();
    options.read(true);
    // Pipa bernama tidak boleh menahan COSMUS menunggu penulisnya.
    #[cfg(unix)]
    {
        let flags = rustix::fs::OFlags::NONBLOCK.bits();
        std::os::unix::fs::OpenOptionsExt::custom_flags(&mut options, flags.cast_signed());
    }
    let file = options.open(path)?;
    if file.metadata()?.is_file() { Ok(file) } else { Err(UpdateError::NotAPackage) }
}

/// Keterangan yang tanda tangannya sah, dan letak isinya. Tidak ada yang diurai sebelum tanda tangannya diperiksa.
fn manifest(file: &mut File, key: &PublicKey) -> Result<(Manifest, u64), UpdateError> {
    let mut fill = |out: &mut [u8]| {
        file.read_exact(out).map_err(|error| match error.kind() {
            io::ErrorKind::UnexpectedEof => UpdateError::NotAPackage,
            _ => error.into(),
        })
    };
    let (mut magic, mut length, mut signature) = ([0; MAGIC.len()], [0; 4], [0; SIGNATURE]);
    fill(&mut magic)?;
    fill(&mut length)?;
    let length = usize::try_from(u32::from_le_bytes(length)).map_err(|_| UpdateError::NotAPackage)?;
    if magic != *MAGIC || length > LONGEST_MANIFEST {
        return Err(UpdateError::NotAPackage);
    }
    let mut text = vec![0; length];
    fill(&mut text)?;
    fill(&mut signature)?;
    if !key.has_signed(&text, &signature) {
        return Err(UpdateError::Forged);
    }
    let manifest = serde_json::from_slice(&text).map_err(|_| UpdateError::NotAPackage)?;
    Ok((manifest, (MAGIC.len() + 4 + length + SIGNATURE) as u64))
}

fn fits(release: &Release, installed: &Installed<'_>) -> Result<(), UpdateError> {
    if release.id != installed.id {
        Err(UpdateError::OtherApp)
    } else if release.target != installed.target {
        Err(UpdateError::OtherMachine)
    } else if release.system > installed.system {
        Err(UpdateError::OldSystem)
    } else if release.version <= installed.version {
        Err(UpdateError::NotNewer)
    } else if installed.schemas.iter().any(|(name, known)| release.schemas.get(name) < Some(known)) {
        Err(UpdateError::OlderData)
    } else {
        Ok(())
    }
}

/// Folder kosong yang hanya bisa dibuka pemiliknya.
fn clear(folder: &Path) -> Result<(), UpdateError> {
    match fs::remove_dir_all(folder) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    #[cfg_attr(not(unix), expect(unused_mut, reason = "hak aksesnya hanya diatur di Unix"))]
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    Ok(builder.create(folder)?)
}

/// Isinya disalin dulu dan diperiksa pada salinannya, jadi berkas asalnya tidak bisa diganti di tengah jalan.
fn unpack(file: &mut File, payload: &Payload, folder: &Path) -> Result<(), UpdateError> {
    let place = folder.join(PAYLOAD);
    let mut copy = File::options().read(true).write(true).create_new(true).open(&place)?;
    let (mut hash, mut left) = (Sha256::new(), payload.bytes);
    let mut buffer = vec![0; 256 * 1024];
    while left > 0 {
        let wanted = usize::try_from(left).map_or(buffer.len(), |left| left.min(buffer.len()));
        let read = file.read(&mut buffer[..wanted])?;
        if read == 0 {
            return Err(UpdateError::Damaged);
        }
        hash.update(&buffer[..read]);
        copy.write_all(&buffer[..read])?;
        left -= read as u64;
    }
    if hex(&hash.finalize()) != payload.sha256 {
        return Err(UpdateError::Damaged);
    }
    copy.rewind()?;
    let mut copy = io::BufReader::new(copy);
    archive::read(&mut copy, payload.bytes, payload.unpacked_bytes, &folder.join(BUNDLE))?;
    drop(copy);
    fs::remove_file(place)?;
    // Di macOS ini juga mengosongkan cache disknya, untuk semua yang ditulis sebelumnya.
    #[cfg(unix)]
    File::open(folder)?.sync_all()?;
    Ok(())
}

/// Satu operasi sistem berkas yang menukar kedua nama. Tidak pernah ada saat ketika aplikasinya tidak ada.
#[cfg(any(target_os = "macos", target_os = "linux"))]
fn exchange(new: &Path, current: &Path) -> Result<(), UpdateError> {
    use rustix::{
        fs::{CWD, RenameFlags, renameat_with},
        io::Errno,
    };

    // Yang ditukar harus aplikasinya sendiri, bukan tautan ke tempat lain.
    if !fs::symlink_metadata(current).is_ok_and(|about| about.is_dir()) {
        return Err(UpdateError::NotReplaceable);
    }
    renameat_with(CWD, new, CWD, current, RenameFlags::EXCHANGE).map_err(|error| match error {
        Errno::ACCESS | Errno::PERM | Errno::ROFS | Errno::NOENT | Errno::NOTSUP | Errno::INVAL => {
            UpdateError::NotReplaceable
        }
        Errno::XDEV => UpdateError::OtherDisk,
        error => io::Error::from(error).into(),
    })?;
    for path in [new, current] {
        if let Some(folder) = path.parent().and_then(|folder| File::open(folder).ok()) {
            let _ = folder.sync_all();
        }
    }
    Ok(())
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn exchange(_: &Path, _: &Path) -> Result<(), UpdateError> {
    Err(UpdateError::NotReplaceable)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().fold(String::with_capacity(bytes.len() * 2), |mut out, byte| {
        let _ = std::fmt::Write::write_fmt(&mut out, format_args!("{byte:02x}"));
        out
    })
}
