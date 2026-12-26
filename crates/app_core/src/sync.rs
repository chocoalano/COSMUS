//! Mengenali folder data yang disalin ke cloud oleh aplikasi lain.
//!
//! Isinya tetap terenkripsi, tetapi salinannya keluar dari perangkat, dan database yang disinkronkan saat terbuka bisa
//! rusak.

use std::path::Path;

/// Layanan yang menyinkronkan folder ini, menurut nama folder di atasnya.
pub fn sync_service(path: &Path) -> Option<&'static str> {
    let names: Vec<_> =
        path.components().map(|part| part.as_os_str().to_string_lossy().to_lowercase()).collect();
    names.iter().enumerate().find_map(|(index, name)| {
        let is_provider_folder = index > 0 && names[index - 1] == "cloudstorage";
        match name.as_str() {
            "mobile documents" => Some("iCloud Drive"),
            "nextcloud" => Some("Nextcloud"),
            name if name == "dropbox" || name.starts_with("dropbox (") || name.starts_with("dropbox-") => {
                Some("Dropbox")
            }
            name if name == "onedrive" || name.starts_with("onedrive -") || name.starts_with("onedrive-") => {
                Some("OneDrive")
            }
            name if name == "google drive" || name.starts_with("googledrive-") => Some("Google Drive"),
            _ => is_provider_folder.then_some("penyimpanan cloud"),
        }
    })
}
