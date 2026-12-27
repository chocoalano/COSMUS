//! Isi paket: folder dan berkas biasa, tanpa tautan. Bentuknya sengaja lebih sempit daripada ZIP atau tar.

use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

use miniz_oxide::{deflate::compress_to_vec, inflate::decompress_to_vec_with_limit};

use crate::UpdateError;

const END: u8 = 0;
const FOLDER: u8 = 1;
const FILE: u8 = 2;
const PROGRAM: u8 = 3;
const MOST_ENTRIES: usize = 10_000;
const LEVEL: u8 = 8;

/// Isi sebuah folder dalam urutan yang selalu sama, dan ukurannya sesudah dibuka.
pub fn write(root: &Path) -> Result<(Vec<u8>, u64), UpdateError> {
    let (mut out, mut total) = (Vec::new(), 0);
    let mut waiting = vec![PathBuf::new()];
    while let Some(folder) = waiting.pop() {
        let entries = fs::read_dir(root.join(&folder))?.map(|entry| Ok(entry?.file_name()));
        let mut names = entries.collect::<Result<Vec<_>, std::io::Error>>()?;
        names.sort_unstable();
        for name in names {
            let path = folder.join(name);
            let about = fs::symlink_metadata(root.join(&path))?;
            // Tautan bisa menunjuk keluar dari bundelnya, jadi tidak pernah ikut dipaketkan.
            if !about.is_dir() && !about.is_file() {
                return Err(UpdateError::Damaged);
            }
            let kind = if about.is_dir() { FOLDER } else { kind_of(&about) };
            let text = path.to_str().ok_or(UpdateError::Damaged)?;
            out.push(kind);
            out.extend(u16::try_from(text.len()).map_err(|_| UpdateError::Damaged)?.to_le_bytes());
            out.extend(text.as_bytes());
            if about.is_dir() {
                waiting.push(path);
                continue;
            }
            let raw = fs::read(root.join(&path))?;
            let packed = compress_to_vec(&raw, LEVEL);
            total += raw.len() as u64;
            out.extend((raw.len() as u64).to_le_bytes());
            out.extend((packed.len() as u64).to_le_bytes());
            out.extend(packed);
        }
    }
    out.push(END);
    Ok((out, total))
}

/// Membuka isi paket ke folder yang belum ada. `packed_bytes` dan `unpacked_bytes` adalah batas dari keterangannya.
pub fn read(
    from: &mut impl Read,
    packed_bytes: u64,
    unpacked_bytes: u64,
    root: &Path,
) -> Result<(), UpdateError> {
    let (mut packed_left, mut unpacked_left) = (packed_bytes, unpacked_bytes);
    folder(root)?;
    for _ in 0..MOST_ENTRIES {
        let [kind] = bytes(from)?;
        if kind == END {
            return Ok(());
        }
        let mut name = vec![0; usize::from(u16::from_le_bytes(bytes(from)?))];
        fill(from, &mut name)?;
        let path = root.join(inside(&name)?);
        if kind == FOLDER {
            folder(&path)?;
            continue;
        }
        if kind != FILE && kind != PROGRAM {
            return Err(UpdateError::Damaged);
        }
        let (raw, packed) = (u64::from_le_bytes(bytes(from)?), u64::from_le_bytes(bytes(from)?));
        unpacked_left = unpacked_left.checked_sub(raw).ok_or(UpdateError::Damaged)?;
        packed_left = packed_left.checked_sub(packed).ok_or(UpdateError::Damaged)?;
        let size = |size: u64| usize::try_from(size).map_err(|_| UpdateError::Damaged);
        let mut content = vec![0; size(packed)?];
        fill(from, &mut content)?;
        let content = decompress_to_vec_with_limit(&content, size(raw)?).map_err(|_| UpdateError::Damaged)?;
        if content.len() as u64 != raw {
            return Err(UpdateError::Damaged);
        }
        let mut file = create(&path, kind == PROGRAM)?;
        file.write_all(&content)?;
        settle(&file)?;
    }
    Err(UpdateError::Damaged)
}

/// Nama yang tidak bisa keluar dari foldernya, dan hanya punya satu cara tulis.
fn inside(name: &[u8]) -> Result<&Path, UpdateError> {
    let text = std::str::from_utf8(name).map_err(|_| UpdateError::Damaged)?;
    let path = Path::new(text);
    let is_plain = path.components().all(|part| matches!(part, Component::Normal(_)));
    let is_single = text.split('/').all(|part| !part.is_empty() && part != ".");
    if is_plain && is_single && !text.contains(['\\', '\0']) { Ok(path) } else { Err(UpdateError::Damaged) }
}

fn bytes<const N: usize>(from: &mut impl Read) -> Result<[u8; N], UpdateError> {
    let mut out = [0; N];
    fill(from, &mut out)?;
    Ok(out)
}

fn fill(from: &mut impl Read, out: &mut [u8]) -> Result<(), UpdateError> {
    from.read_exact(out).map_err(|error| match error.kind() {
        std::io::ErrorKind::UnexpectedEof => UpdateError::Damaged,
        _ => error.into(),
    })
}

/// Nama yang sudah ada berarti isi paketnya menyebutnya dua kali.
fn once(error: std::io::Error) -> UpdateError {
    if error.kind() == std::io::ErrorKind::AlreadyExists { UpdateError::Damaged } else { error.into() }
}

fn folder(path: &Path) -> Result<(), UpdateError> {
    fs::create_dir(path).map_err(once)
}

fn create(path: &Path, is_program: bool) -> Result<File, UpdateError> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, if is_program { 0o755 } else { 0o644 });
    #[cfg(not(unix))]
    let _ = is_program;
    options.open(path).map_err(once)
}

#[cfg(unix)]
fn kind_of(about: &fs::Metadata) -> u8 {
    if std::os::unix::fs::PermissionsExt::mode(&about.permissions()) & 0o111 == 0 { FILE } else { PROGRAM }
}

#[cfg(not(unix))]
fn kind_of(_: &fs::Metadata) -> u8 {
    FILE
}

/// Menyerahkan isinya ke disk. Pengosongan cache disk yang lambat dilakukan sekali oleh pemanggil.
#[cfg(unix)]
fn settle(file: &File) -> Result<(), UpdateError> {
    Ok(rustix::fs::fsync(file).map_err(std::io::Error::from)?)
}

#[cfg(not(unix))]
fn settle(file: &File) -> Result<(), UpdateError> {
    Ok(file.sync_all()?)
}
