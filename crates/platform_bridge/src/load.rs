//! Pencacah CPU dan memori untuk monitoring. Semuanya kumulatif, jadi persentase dihitung pemanggil dari dua
//! pembacaan. Di Windows dan Linux belum ada yang terbaca.

/// Waktu CPU seluruh inti sejak perangkat menyala, dalam nanodetik.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CpuTime {
    pub busy_ns: u64,
    pub total_ns: u64,
}

/// COSMUS beserta proses yang dijalankannya, misalnya runtime model lokal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct OwnLoad {
    /// Kumulatif, dari semua inti.
    pub cpu_ns: u64,
    pub memory: u64,
    pub processes: u32,
}

pub fn cpu_time() -> Option<CpuTime> {
    #[cfg(target_os = "macos")]
    return crate::macos_load::cpu_time();
    #[cfg(not(target_os = "macos"))]
    None
}

pub fn own_load() -> Option<OwnLoad> {
    #[cfg(target_os = "macos")]
    return crate::macos_load::own_load();
    #[cfg(not(target_os = "macos"))]
    None
}
