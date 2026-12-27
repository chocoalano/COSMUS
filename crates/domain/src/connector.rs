//! Kata dan batas connectors. Aturannya di `docs/06-security.md` bagian "Connectors".

use std::ops::RangeInclusive;

pub const CONNECTORS: usize = 20;
/// Alat yang dibaca dari satu server.
pub const TOOLS: usize = 200;
pub const TOOL_NAME_CHARS: usize = 128;
pub const TOOL_ABOUT_CHARS: usize = 4_000;
/// Batas satu pekerjaan.
pub const DOORS_PER_MISSION: usize = 3;
pub const MISSION_TOOLS: usize = 60;
pub const MISSION_CALLS: RangeInclusive<u8> = 1..=60;
pub const MISSION_MINUTES: RangeInclusive<u8> = 1..=30;
pub const USUAL_CALLS: u8 = 25;
pub const USUAL_CALL_MINUTES: u8 = 10;
/// Berapa kali modelnya ditanya, dan panggilan terbanyak di satu jawabannya.
pub const MISSION_ROUNDS: i64 = 20;
pub const CALLS_PER_ROUND: usize = 3;
/// Isian satu panggilan sebagai JSON, dalam byte.
pub const ARGUMENT_BYTES: usize = 16_000;
/// Yang dibaca dari satu jawaban, dalam karakter.
pub const REPLY_CHARS: usize = 20_000;

keyed! {
    /// Cara COSMUS dikenali server connector.
    SignIn {
        /// Token yang ditempel orangnya.
        Token = "token",
        /// Masuk lewat browser bila servernya memintanya. Tokennya diperbarui COSMUS.
        Browser = "browser",
    }
    /// Pilihan orangnya untuk satu alat.
    ToolUse {
        Off = "off",
        Ask = "ask",
        /// Tanpa ditanya, selama belum ada isi dari connector lain di pekerjaan yang sama.
        Runs = "runs",
    }
    /// Satu panggilan yang dipilih model.
    CallStatus {
        Ready = "ready",
        /// Menunggu jawaban orangnya.
        Waiting = "waiting",
        Allowed = "allowed",
        Declined = "declined",
        Sending = "sending",
        Done = "done",
        /// Servernya menolak atau menjawab dengan kesalahan, atau panggilannya pasti tidak sampai.
        Failed = "failed",
        /// Jawabannya tidak diterima, jadi tidak diketahui apakah sudah terjadi.
        Unsure = "unsure",
        Refused = "refused",
    }
}
