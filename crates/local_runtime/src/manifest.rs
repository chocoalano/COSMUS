//! Daftar file runtime yang boleh dijalankan. Daftarnya tertanam di aplikasi, jadi letak foldernya tidak perlu
//! dipercaya.

use std::{
    fs::{self, File},
    io::{self, BufReader, Read},
    path::Path,
};

use sha2::{Digest, Sha256};

/// Rilis llama.cpp yang dikunci di `docs/02-architecture.md`.
pub const BUILD: &str = "b13706";
pub const SERVER: &str = if cfg!(windows) { "llama-server.exe" } else { "llama-server" };

/// Folder tempat `scripts/runtime.sh` memasangnya, di dalam `runtime/`.
pub const FOLDER: &str = if cfg!(windows) { "windows-x64" } else { "macos-arm64" };

/// Isi rilis itu untuk platform ini.
#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const LOCKED: Option<&str> = Some(include_str!("../runtime/macos-arm64.sha256"));
#[cfg(all(windows, target_arch = "x86_64"))]
const LOCKED: Option<&str> = Some(include_str!("../runtime/windows-x64.sha256"));
#[cfg(not(any(all(target_os = "macos", target_arch = "aarch64"), all(windows, target_arch = "x86_64"))))]
const LOCKED: Option<&str> = None;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// Nama file dan SHA-256-nya.
    files: Vec<(String, String)>,
}

impl Manifest {
    /// `None` bila platform ini belum punya runtime yang terbukti.
    pub fn embedded() -> Option<Self> {
        // Tanda tangan untuk notarisasi mengubah isi filenya, dan paket Windows membawa pustaka C++ milik Microsoft.
        // Skrip rilisnya mencocokkan filenya dulu dengan hash yang dikunci di sini, lalu menanam hash yang baru.
        LOCKED.and_then(|locked| Self::parse(option_env!("COSMUS_SIGNED_RUNTIME").unwrap_or(locked)))
    }

    /// Bentuk keluaran `shasum -a 256`. Satu baris yang tidak sah menggagalkan semuanya.
    pub fn parse(text: &str) -> Option<Self> {
        let files = text.lines().map(|line| {
            let (digest, name) = line.split_once("  ")?;
            let is_digest = digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit());
            let is_name = !name.is_empty() && !name.contains('/');
            (is_digest && is_name).then(|| (name.to_owned(), digest.to_ascii_lowercase()))
        });
        let files: Vec<_> = files.collect::<Option<_>>()?;
        files.iter().any(|(name, _)| name == SERVER).then_some(Self { files })
    }

    /// Benar bila folder berisi tepat file yang tercatat, dengan isi yang sama. File tambahan juga ditolak, karena
    /// runtime memuat library `ggml-*` apa pun yang ada di foldernya.
    pub fn matches(&self, folder: &Path) -> bool {
        self.check(folder).unwrap_or(false)
    }

    fn check(&self, folder: &Path) -> io::Result<bool> {
        if !fs::symlink_metadata(folder)?.is_dir() {
            return Ok(false);
        }
        let mut found = 0;
        for item in fs::read_dir(folder)? {
            let item = item?;
            let known = self.files.iter().find(|(name, _)| item.file_name() == name.as_str());
            let Some((_, digest)) = known.filter(|_| item.file_type().is_ok_and(|kind| kind.is_file()))
            else {
                return Ok(false);
            };
            if digest_of(File::open(item.path())?)? != *digest {
                return Ok(false);
            }
            found += 1;
        }
        Ok(found == self.files.len())
    }
}

/// SHA-256 dalam heksadesimal.
pub fn digest_of(file: impl Read) -> io::Result<String> {
    let mut digest = Sha256::new();
    io::copy(&mut BufReader::with_capacity(1 << 20, file), &mut Writer(&mut digest))?;
    Ok(hex(&digest.finalize()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

struct Writer<'a>(&'a mut Sha256);

impl io::Write for Writer<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.update(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
