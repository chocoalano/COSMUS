//! Batas rekaman sesi Kendali AI. Aturannya di `docs/06-security.md` bagian "Rekam layar".

use std::time::Duration;

/// Jarak dua gambar. Yang sama dengan sebelumnya tidak disimpan.
pub const FRAME_EVERY: Duration = Duration::from_secs(2);
/// Cukup untuk sesi terpanjang.
pub const FRAMES: usize = 900;
pub const FRAME_BYTES: usize = 512 * 1024;
/// Untuk seluruh rekaman satu sesi.
pub const FILM_BYTES: usize = 64 * 1024 * 1024;
/// Sisi terpanjang sebuah gambar, dalam piksel.
pub const FRAME_SIDE: u32 = 1_280;
