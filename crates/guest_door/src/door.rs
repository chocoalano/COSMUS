//! Soket lokal. Hanya akun OS yang sama yang bisa membukanya, dan tidak ada port jaringan.

use std::{
    fs, io,
    os::unix::fs::{FileTypeExt, PermissionsExt},
    path::{Path, PathBuf},
    string::String,
};

use serde::{Serialize, de::DeserializeOwned};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncWrite, AsyncWriteExt, BufReader},
    net::{
        UnixListener, UnixStream,
        unix::{OwnedReadHalf, OwnedWriteHalf},
    },
};

/// Pintu yang sedang terbuka di sisi COSMUS. Soketnya dihapus saat dilepas.
pub struct Door {
    listener: UnixListener,
    path: PathBuf,
}

impl Door {
    /// Folder tempatnya harus sudah hanya bisa dibuka pemiliknya. Soket yang tertinggal dari proses sebelumnya diganti,
    /// sedangkan berkas jenis lain tidak disentuh.
    pub fn open(path: &Path) -> io::Result<Self> {
        match fs::symlink_metadata(path) {
            Ok(found) if found.file_type().is_socket() => fs::remove_file(path)?,
            Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let listener = UnixListener::bind(path)?;
        let door = Self { listener, path: path.to_owned() };
        fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
        Ok(door)
    }

    pub async fn next(&self, most: usize) -> io::Result<(Ear<OwnedReadHalf>, Mouth<OwnedWriteHalf>)> {
        let (stream, _) = self.listener.accept().await?;
        Ok(halves(stream, most))
    }
}

impl Drop for Door {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

pub(crate) fn halves(stream: UnixStream, most: usize) -> (Ear<OwnedReadHalf>, Mouth<OwnedWriteHalf>) {
    let (read, write) = stream.into_split();
    (Ear::new(read, most), Mouth(write))
}

/// Membaca satu baris setiap kali. Baris yang lebih panjang dari batasnya mengakhiri sambungannya.
pub struct Ear<R> {
    from: BufReader<R>,
    held: Vec<u8>,
    most: usize,
}

impl<R: tokio::io::AsyncRead + Unpin> Ear<R> {
    pub fn new(from: R, most: usize) -> Self {
        Self { from: BufReader::new(from), held: Vec::new(), most }
    }

    /// `None` bila sambungannya berakhir. Boleh dibatalkan di tengah: yang sudah terbaca tidak hilang.
    pub async fn line(&mut self) -> io::Result<Option<String>> {
        loop {
            let (taken, is_whole) = {
                let chunk = fill(&mut self.from).await?;
                if chunk.is_empty() {
                    return Ok(None);
                }
                let end = chunk.iter().position(|byte| *byte == b'\n');
                let taken = end.map_or(chunk.len(), |end| end + 1);
                if self.held.len() + taken > self.most {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                self.held.extend_from_slice(&chunk[..taken]);
                (taken, end.is_some())
            };
            self.from.consume(taken);
            if is_whole {
                let line = std::mem::take(&mut self.held);
                return String::from_utf8(line).map(Some).map_err(|_| io::ErrorKind::InvalidData.into());
            }
        }
    }

    /// Satu pesan. Yang tidak dikenal bentuknya mengakhiri sambungannya, karena keduanya berasal dari paket yang sama.
    pub async fn hear<T: DeserializeOwned>(&mut self) -> io::Result<Option<T>> {
        let Some(line) = self.line().await? else { return Ok(None) };
        serde_json::from_str(&line).map(Some).map_err(|_| io::ErrorKind::InvalidData.into())
    }
}

async fn fill<R: AsyncBufRead + Unpin>(from: &mut R) -> io::Result<&[u8]> {
    from.fill_buf().await
}

pub struct Mouth<W>(W);

impl<W: AsyncWrite + Unpin> Mouth<W> {
    pub const fn new(to: W) -> Self {
        Self(to)
    }

    /// JSON yang ditulis tanpa spasi tidak pernah memuat baris baru.
    pub async fn say(&mut self, message: &impl Serialize) -> io::Result<()> {
        let mut line = serde_json::to_vec(message)?;
        line.push(b'\n');
        self.0.write_all(&line).await?;
        self.0.flush().await
    }
}
