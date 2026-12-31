//! Lifecycle runtime GGUF di dalam sandbox.
//!
//! File model berasal dari luar dan parser-nya ditulis dalam C++, jadi runtime diperlakukan sebagai proses yang
//! sudah dikuasai penyerang. Sandbox-nya baru ada di macOS dan Windows. Linux menolak menjalankan runtime.
//!
//! macOS: COSMUS → penjaga ([`guard`]) → `sandbox-exec` → `llama-server`. Windows: COSMUS → penjaga → `llama-server.exe`
//! di dalam AppContainer dan job object milik `platform_bridge`. Perintah proses selain yang terakhir itu dibuat di
//! berkas ini.

pub mod catalog;
pub mod gguf;
pub mod guard;
pub mod launch;
pub mod manifest;

#[cfg(unix)]
use std::ffi::OsString;
use std::{
    io,
    path::{Path, PathBuf},
};

#[cfg(unix)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SandboxError {
    #[error("sandbox belum tersedia di platform ini")]
    Unsupported,
    #[error("path runtime atau model bukan path absolut yang sah")]
    InvalidPath,
}

#[cfg(unix)]
pub struct Launch<'a> {
    pub binary: &'a Path,
    pub model: &'a Path,
    /// Unix socket tempat runtime menerima permintaan. Runtime tidak mendapat akses jaringan IP sama sekali,
    /// karena sandbox macOS menganggap alamat LAN sebagai `localhost`.
    pub socket: &'a Path,
    pub arguments: &'a [OsString],
}

/// Perintah yang menjalankan `binary` di dalam sandbox dengan environment kosong.
#[cfg(target_os = "macos")]
#[expect(clippy::disallowed_types, reason = "satu-satunya tempat COSMUS menjalankan runtime GGUF")]
pub fn sandboxed(launch: &Launch<'_>) -> Result<std::process::Command, SandboxError> {
    // Sandbox mencocokkan path asli. Path relatif atau yang melewati symlink akan membuat aturannya tidak berlaku.
    let real = |path: &Path| match path.canonicalize() {
        Ok(real) if real == path => Ok(real),
        _ => Err(SandboxError::InvalidPath),
    };
    let parameter = |name: &str, value: &Path| {
        let mut text = OsString::from(format!("{name}="));
        text.push(value);
        text
    };
    let binary = real(launch.binary)?;
    let folder = binary.parent().ok_or(SandboxError::InvalidPath)?;
    let (Some(socket_folder), Some(socket_name)) = (launch.socket.parent(), launch.socket.file_name()) else {
        return Err(SandboxError::InvalidPath);
    };
    let socket = real(socket_folder)?.join(socket_name);

    let mut command = std::process::Command::new("/usr/bin/sandbox-exec");
    command
        .env_clear()
        .current_dir("/")
        .arg("-D")
        .arg(parameter("BINARY", &binary))
        .arg("-D")
        .arg(parameter("RUNTIME", folder))
        .arg("-D")
        .arg(parameter("MODEL", &real(launch.model)?))
        .arg("-D")
        .arg(parameter("SOCKET", &socket))
        .args(["-p", include_str!("runtime.sb")])
        .arg(&binary)
        .args(launch.arguments);
    Ok(command)
}

#[cfg(all(unix, not(target_os = "macos")))]
#[expect(clippy::disallowed_types, reason = "tanda tangan yang sama dengan platform yang didukung")]
pub fn sandboxed(_: &Launch<'_>) -> Result<std::process::Command, SandboxError> {
    Err(SandboxError::Unsupported)
}

/// Perintah yang menjalankan `program` sebagai penjaga untuk satu start.
#[expect(clippy::disallowed_types, reason = "penjaga adalah satu-satunya yang menjalankan runtime")]
fn guarded(program: &Path, plan: &guard::Plan) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    command.env_clear().args(plan.arguments());
    #[cfg(unix)]
    {
        command.current_dir("/");
        // Penjaga dan runtime menjadi satu kelompok, sehingga keduanya bisa dimatikan sekaligus.
        std::os::unix::process::CommandExt::process_group(&mut command, 0);
    }
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        // Folder kerja COSMUS bisa saja milik pengguna, dan folder kerja sebuah proses tidak bisa dihapus.
        command.current_dir(program.parent().unwrap_or(program));
        std::os::windows::process::CommandExt::creation_flags(&mut command, CREATE_NO_WINDOW);
    }
    command
}

/// Path asli, tanpa symlink.
#[cfg(not(windows))]
fn real(path: &Path) -> io::Result<PathBuf> {
    path.canonicalize()
}

/// Path asli, tanpa symlink. Bentuknya `C:\...` tanpa awalan `\\?\`, yang memakan panjang path soket dan tidak dikenali
/// semua program. Folder di jaringan ditolak, karena izinnya diatur komputer lain.
#[cfg(windows)]
fn real(path: &Path) -> io::Result<PathBuf> {
    use std::path::{Component, Prefix};
    let real = path.canonicalize()?;
    let mut parts = real.components();
    match parts.next() {
        Some(Component::Prefix(prefix)) => match prefix.kind() {
            Prefix::VerbatimDisk(letter) => {
                Ok(Path::new(&format!("{}:", char::from(letter))).join(parts.as_path()))
            }
            _ => Err(io::ErrorKind::InvalidInput.into()),
        },
        _ => Err(io::ErrorKind::InvalidInput.into()),
    }
}
