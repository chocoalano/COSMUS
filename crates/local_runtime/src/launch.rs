//! Memulai dan menghentikan runtime dari sisi COSMUS.

use std::{
    fs, io,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, ExitStatus, Stdio},
    thread,
};

use secrecy::{ExposeSecret, SecretString};

use crate::{
    guard::{Ending, Plan, remove_socket},
    guarded,
    manifest::{Manifest, hex},
    real,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum LaunchError {
    #[error("runtime model belum tersedia untuk platform ini")]
    Unsupported,
    #[error("runtime model tidak bisa dimulai")]
    Failed,
}

/// Runtime yang sedang hidup. Melepasnya menghentikan prosesnya.
pub trait Process: Send {
    /// `None` selama masih hidup.
    fn ending(&mut self) -> Option<Ending>;
    /// Menunggu sampai prosesnya benar-benar hilang, sehingga memorinya sudah kembali.
    fn stop(self: Box<Self>);
}

pub trait Launcher: Send + Sync {
    /// Apakah platform ini punya runtime yang terbukti.
    fn is_supported(&self) -> bool;
    fn launch(&self, plan: &Plan, key: &SecretString) -> Result<Box<dyn Process>, LaunchError>;
}

/// Menjalankan COSMUS sekali lagi sebagai penjaga.
pub struct Guarded {
    program: PathBuf,
}

impl Guarded {
    pub fn new(program: PathBuf) -> Self {
        Self { program }
    }
}

impl Launcher for Guarded {
    fn is_supported(&self) -> bool {
        Manifest::embedded().is_some()
    }

    fn launch(&self, plan: &Plan, key: &SecretString) -> Result<Box<dyn Process>, LaunchError> {
        if !self.is_supported() {
            return Err(LaunchError::Unsupported);
        }
        let mut child = guarded(&self.program, plan)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| LaunchError::Failed)?;
        let pipe = child.stdin.as_mut().ok_or(LaunchError::Failed)?;
        let line = SecretString::from(format!("{}\n", key.expose_secret()));
        let is_sent = pipe.write_all(line.expose_secret().as_bytes()).is_ok();
        let guard = Guard { child: Some(child), ending: None, socket: plan.socket.clone() };
        if is_sent { Ok(Box::new(guard)) } else { Err(LaunchError::Failed) }
    }
}

struct Guard {
    /// `None` setelah prosesnya berakhir.
    child: Option<Child>,
    ending: Option<Ending>,
    socket: PathBuf,
}

impl Process for Guard {
    fn ending(&mut self) -> Option<Ending> {
        let Some(child) = &mut self.child else { return self.ending };
        self.ending = Some(match child.try_wait() {
            Ok(None) => return None,
            Ok(Some(status)) => {
                clean_up(child.id(), status, &self.socket);
                Ending::of(status)
            }
            Err(_) => Ending::NotStarted,
        });
        self.child = None;
        self.ending
    }

    fn stop(mut self: Box<Self>) {
        if let Some(child) = self.child.take() {
            finish(child, &self.socket);
        }
    }
}

impl Drop for Guard {
    fn drop(&mut self) {
        if let Some(child) = self.child.take() {
            let socket = std::mem::take(&mut self.socket);
            // Pemiliknya bisa layar, yang tidak boleh menunggu.
            thread::spawn(move || finish(child, &socket));
        }
    }
}

/// Menutup pipanya. Penjaga lalu mematikan runtime dan keluar.
fn finish(mut child: Child, socket: &Path) {
    drop(child.stdin.take());
    if let Ok(status) = child.wait() {
        clean_up(child.id(), status, socket);
    }
}

/// Penjaga tanpa kode keluar miliknya sendiri dimatikan paksa dan tidak sempat membereskan apa pun. Dipanggil begitu
/// statusnya terbaca, sebelum nomor prosesnya bisa dipakai proses lain.
fn clean_up(guard: u32, status: ExitStatus, socket: &Path) {
    if Ending::known(status).is_none() {
        end_group(guard);
        remove_socket(socket);
    }
}

#[cfg(unix)]
fn end_group(id: u32) {
    use rustix::process::{Pid, Signal, kill_process_group};
    if let Some(group) = i32::try_from(id).ok().and_then(Pid::from_raw) {
        let _ = kill_process_group(group, Signal::KILL);
    }
}

/// Job object-nya sudah mematikan runtime begitu penjaganya hilang.
#[cfg(not(unix))]
fn end_group(_: u32) {}

/// Kunci baru untuk satu start.
pub fn fresh_key() -> Result<SecretString, LaunchError> {
    random().map(SecretString::from)
}

/// Letak socket di folder baru di bawah `base`, yang hanya bisa dibuka pengguna ini. Path Unix socket paling panjang 103
/// byte di macOS dan 107 di Windows, jadi foldernya tidak diletakkan di folder data.
pub fn fresh_socket(base: &Path) -> Result<PathBuf, LaunchError> {
    let base = real(base).map_err(|_| LaunchError::Failed)?;
    let folder = base.join(format!("cosmus-{}", &random()?[..16]));
    private_folder(&folder).map_err(|_| LaunchError::Failed)?;
    Ok(folder.join("r.sock"))
}

fn random() -> Result<String, LaunchError> {
    let mut bytes = [0; 32];
    getrandom::fill(&mut bytes).map_err(|_| LaunchError::Failed)?;
    Ok(hex(&bytes))
}

#[cfg(unix)]
fn private_folder(folder: &Path) -> io::Result<()> {
    std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700).create(folder)
}

/// Izinnya diwarisi dari folder sementara milik pengguna.
#[cfg(not(unix))]
fn private_folder(folder: &Path) -> io::Result<()> {
    fs::create_dir(folder)
}
