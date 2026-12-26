//! Lifecycle runtime GGUF di dalam sandbox.
//!
//! File model berasal dari luar dan parser-nya ditulis dalam C++, jadi runtime diperlakukan sebagai proses yang
//! sudah dikuasai penyerang. Saat ini baru sandbox macOS. Platform lain menolak menjalankan runtime.
//!
//! COSMUS → penjaga ([`guard`]) → `sandbox-exec` → `llama-server`. Semua perintah proses dibuat di berkas ini.

pub mod catalog;
pub mod gguf;
pub mod guard;
pub mod launch;
pub mod manifest;

use std::{ffi::OsString, path::Path};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum SandboxError {
    #[error("sandbox belum tersedia di platform ini")]
    Unsupported,
    #[error("path runtime atau model bukan path absolut yang sah")]
    InvalidPath,
}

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

#[cfg(not(target_os = "macos"))]
#[expect(clippy::disallowed_types, reason = "tanda tangan yang sama dengan platform yang didukung")]
pub fn sandboxed(_: &Launch<'_>) -> Result<std::process::Command, SandboxError> {
    Err(SandboxError::Unsupported)
}

/// Perintah yang menjalankan `program` sebagai penjaga untuk satu start.
#[expect(clippy::disallowed_types, reason = "penjaga adalah satu-satunya yang menjalankan runtime")]
fn guarded(program: &Path, plan: &guard::Plan) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    command.env_clear().current_dir("/").args(plan.arguments());
    // Penjaga dan runtime menjadi satu kelompok, sehingga keduanya bisa dimatikan sekaligus.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    command
}
