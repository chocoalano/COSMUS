//! Pintu untuk agen coding. `cosmus-mcp` berbicara Model Context Protocol dengan agennya lewat stdin dan stdout, lalu
//! meneruskan permintaannya ke COSMUS yang sedang terbuka lewat soket milik akun OS yang sama.
//!
//! Tidak ada pesan di jalur ini yang menyetujui sesuatu. Keduanya tidak saling percaya: yang diterima COSMUS dari sini
//! dinilai seperti masukan dari luar. Aturannya di `docs/06-security.md` bagian "Agen coding".

mod ask;
#[cfg(unix)]
mod door;
mod mcp;
#[cfg(unix)]
mod relay;

pub use ask::{Answer, Ask, Call, Hello};
#[cfg(unix)]
pub use door::{Door, Ear, Mouth};
pub use mcp::{Heard, Server};
#[cfg(unix)]
pub use relay::relay;

/// Nama soketnya di folder data.
pub const SOCKET: &str = "agen.sock";
/// Nama programnya di samping aplikasinya.
pub const PROGRAM: &str = "cosmus-mcp";
