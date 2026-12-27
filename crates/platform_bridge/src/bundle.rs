//! Paket aplikasi COSMUS sendiri di disk, untuk pembaruan. Baru ada di macOS.

use std::path::{Path, PathBuf};

#[cfg(target_os = "macos")]
use crate::macos_apps;

/// Keterangan sebuah paket `.app`, dari `Info.plist` di dalamnya.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub path: PathBuf,
    pub id: String,
    pub version: String,
    pub build: String,
}

impl Bundle {
    /// Paket tempat proses ini berjalan. Kosong bila programnya dijalankan di luar paket.
    pub fn own() -> Option<Self> {
        #[cfg(target_os = "macos")]
        return macos_apps::own_bundle();
        #[cfg(not(target_os = "macos"))]
        None
    }

    pub fn at(path: &Path) -> Option<Self> {
        #[cfg(target_os = "macos")]
        return macos_apps::bundle_at(path);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = path;
            None
        }
    }

    /// Tanda tangannya utuh sampai ke kode di dalamnya, dan pembuatnya sama dengan `current`. Paket ad-hoc tidak punya
    /// pembuat, jadi di sana hanya keutuhan dan pengenalnya yang bisa diperiksa.
    pub fn is_from_same_maker(&self, current: &Self) -> bool {
        #[cfg(target_os = "macos")]
        return macos_apps::is_from_same_maker(self, current);
        #[cfg(not(target_os = "macos"))]
        {
            let _ = current;
            false
        }
    }
}

/// Versi sistem operasi, seperti `27.2.1`. `0.0` bila tidak diketahui.
pub fn os_version() -> String {
    #[cfg(target_os = "macos")]
    return macos_apps::os_version();
    #[cfg(not(target_os = "macos"))]
    "0.0".into()
}
