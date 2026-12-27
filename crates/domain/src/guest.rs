//! Batas agen coding yang bekerja lewat COSMUS. Aturannya di `docs/06-security.md` bagian "Agen coding".

/// Sambungan yang aktif di satu ruang kerja.
pub const GUESTS: usize = 5;
pub const GUEST_NAME_CHARS: usize = 40;
/// Sesudah ditolak orangnya, agen yang sama menunggu selama ini sebelum meminta lagi.
pub const REST_MS: i64 = 30_000;
/// Agen yang tidak memanggil apa pun selama ini dianggap sudah pergi.
pub const SILENT_MS: i64 = 5 * 60 * 1000;
/// Pesan terbesar yang diterima dari agennya, dalam byte.
pub const MESSAGE_BYTES: usize = 64 * 1024;
/// Program `cosmus-mcp` yang bisa tersambung bersamaan.
pub const DOORS_OPEN: usize = 8;
