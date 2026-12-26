//! Perlindungan proses COSMUS sendiri, dipasang sebelum data apa pun dibuka.

#[cfg(unix)]
pub fn is_elevated() -> bool {
    rustix::process::geteuid().is_root()
}

/// Batas atasnya juga nol, sehingga proses ini tidak bisa menaikkannya lagi.
#[cfg(unix)]
pub fn forbid_core_dumps() -> std::io::Result<()> {
    use rustix::process::{Resource, Rlimit, setrlimit};
    Ok(setrlimit(Resource::Core, Rlimit { current: Some(0), maximum: Some(0) })?)
}

#[cfg(windows)]
pub use crate::windows::{forbid_core_dumps, is_elevated};
