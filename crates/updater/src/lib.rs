//! Pembaruan COSMUS dari berkas yang dipilih orangnya. Tidak ada alamat yang dihubungi: yang membuat sebuah berkas
//! bisa dipercaya hanyalah tanda tangan kunci rilisnya.

mod archive;
mod key;
mod package;
mod version;

use std::io::ErrorKind;

pub use key::{NoRandomness, PublicKey, SigningKey};
pub use package::{Installed, Release, Staged, pack, payload_start, seal, stage};
pub use version::{NotAVersion, Version};

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UpdateError {
    #[error("ini bukan paket pembaruan COSMUS")]
    NotAPackage,
    #[error("tanda tangan paket ini bukan milik penerbit COSMUS")]
    Forged,
    #[error("isi paket ini rusak atau terpotong")]
    Damaged,
    #[error("paket ini untuk aplikasi lain")]
    OtherApp,
    #[error("paket ini untuk jenis prosesor lain")]
    OtherMachine,
    #[error("paket ini membutuhkan sistem operasi yang lebih baru")]
    OldSystem,
    #[error("paket ini tidak lebih baru dari yang terpasang")]
    NotNewer,
    #[error("paket ini tidak mengenal data yang sudah dipakai di perangkat ini")]
    OlderData,
    #[error("aplikasi di tempat ini tidak bisa diganti")]
    NotReplaceable,
    #[error("aplikasi dan datanya berada di disk yang berbeda")]
    OtherDisk,
    #[error("disk penuh")]
    DiskFull,
    #[error("aplikasi di dalam paket ini tidak ditandatangani pihak yang sama")]
    OtherMaker,
    #[error("masih ada pekerjaan yang berjalan")]
    Busy,
    #[error("berkas tidak bisa dibaca atau ditulis")]
    Io,
}

impl UpdateError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::NotAPackage => "UPDATE_NOT_A_PACKAGE",
            Self::Forged => "UPDATE_FORGED",
            Self::Damaged => "UPDATE_DAMAGED",
            Self::OtherApp => "UPDATE_OTHER_APP",
            Self::OtherMachine => "UPDATE_OTHER_MACHINE",
            Self::OldSystem => "UPDATE_OLD_SYSTEM",
            Self::NotNewer => "UPDATE_NOT_NEWER",
            Self::OlderData => "UPDATE_OLDER_DATA",
            Self::NotReplaceable => "UPDATE_NOT_REPLACEABLE",
            Self::OtherDisk => "UPDATE_OTHER_DISK",
            Self::DiskFull => "UPDATE_DISK_FULL",
            Self::OtherMaker => "UPDATE_OTHER_MAKER",
            Self::Busy => "UPDATE_BUSY",
            Self::Io => "UPDATE_IO",
        }
    }
}

impl From<std::io::Error> for UpdateError {
    fn from(error: std::io::Error) -> Self {
        match error.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Self::DiskFull,
            _ => Self::Io,
        }
    }
}
