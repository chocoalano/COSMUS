//! Profil perangkat untuk model lokal. Yang tidak bisa dibaca dibiarkan kosong, tidak ditebak.

use std::path::Path;

use cosmus_domain::model::Device;

/// `folder` adalah tempat model disimpan. Di Linux baru ruang disknya yang terbaca.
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
    #[cfg(windows)]
    {
        let (ram_total, ram_available) = crate::windows::ram().unzip();
        Device {
            ram_total,
            ram_available,
            disk_free: disk_free(folder),
            chip: crate::windows::chip(),
            is_memory_shared: false,
        }
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    Device { disk_free: disk_free(folder), ..Device::default() }
}

/// Memori yang sedang dipakai satu proses. `None` bila prosesnya tidak ada atau tidak bisa dibaca. Di Windows angkanya
/// adalah memori yang dijanjikan kepadanya, sama dengan yang dibatasi job object.
pub fn memory_of(pid: u32) -> Option<u64> {
    #[cfg(target_os = "macos")]
    return crate::macos::memory_of(pid);
    #[cfg(windows)]
    return crate::windows::memory_of(pid);
    #[cfg(not(any(target_os = "macos", windows)))]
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

#[cfg(windows)]
fn disk_free(folder: &Path) -> Option<u64> {
    crate::windows::disk_free(folder)
}
