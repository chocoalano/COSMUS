//! Profil perangkat untuk model lokal. Yang tidak bisa dibaca dibiarkan kosong, tidak ditebak.

use std::path::Path;

use cosmus_domain::model::Device;

/// `folder` adalah tempat model disimpan. Di Windows dan Linux baru ruang disk Linux yang terbaca.
pub fn device(folder: &Path) -> Device {
    #[cfg(target_os = "macos")]
    {
        let ram_total = crate::macos::ram_total();
        let free = crate::macos::ram_free_percent();
        Device {
            ram_total,
            ram_available: ram_total.zip(free).map(|(total, percent)| total / 100 * percent),
            disk_free: disk_free(folder),
            chip: crate::macos::chip(),
            // COSMUS di macOS hanya untuk Apple Silicon.
            is_memory_shared: true,
        }
    }
    #[cfg(not(target_os = "macos"))]
    Device { disk_free: disk_free(folder), ..Device::default() }
}

/// Memori fisik yang sedang dipakai satu proses. `None` bila prosesnya tidak ada atau tidak bisa dibaca.
pub fn memory_of(pid: u32) -> Option<u64> {
    #[cfg(target_os = "macos")]
    return crate::macos::memory_of(pid);
    #[cfg(not(target_os = "macos"))]
    {
        let _ = pid;
        None
    }
}

#[cfg(unix)]
fn disk_free(folder: &Path) -> Option<u64> {
    let volume = rustix::fs::statvfs(folder).ok()?;
    volume.f_bavail.checked_mul(volume.f_frsize)
}

#[cfg(not(unix))]
fn disk_free(_: &Path) -> Option<u64> {
    None
}
