//! Kata dan batas untuk Telegram. Aturannya ada di `docs/06-security.md` bagian "Notifikasi dan Telegram".

const MINUTE_MS: i64 = 60 * 1000;
const DAY_MS: i64 = 24 * 60 * MINUTE_MS;

/// Umur kode pairing.
pub const CODE_MS: i64 = 3 * MINUTE_MS;
pub const CODE_ATTEMPTS: u8 = 5;
/// Perintah yang lebih tua dari ini dibuang.
pub const COMMAND_AGE_MS: i64 = 2 * MINUTE_MS;
pub const COMMANDS_PER_MINUTE: usize = 20;
/// Run dari Telegram yang boleh menunggu persetujuan bersamaan.
pub const WAITING_MAX: usize = 5;
/// Pesan yang belum terkirim selama ini tidak berguna lagi.
pub const MESSAGE_LIFE_MS: i64 = 15 * MINUTE_MS;
pub const MESSAGE_ATTEMPTS: u32 = 5;
/// Catatan update dan pesan disimpan selama ini.
pub const HISTORY_MS: i64 = 30 * DAY_MS;
/// Telegram bisa mengacak nomor update setelah seminggu tanpa update, jadi letak baca yang lama tidak dipakai lagi.
pub const OFFSET_LIFE_MS: i64 = 6 * DAY_MS;

keyed! {
    ConnectionState {
        /// Dipulihkan dari cadangan. Tokennya perlu dimasukkan lagi.
        Disabled = "disabled",
        /// Terhubung, tetapi belum ada chat yang dipasangkan.
        Pairing = "pairing",
        Active = "active",
        Revoked = "revoked",
        Blocked = "blocked",
    }
    /// Mengapa integrasinya berhenti sendiri.
    BlockReason {
        /// Telegram menolak tokennya.
        Token = "token",
        /// Proses lain membaca bot yang sama.
        Conflict = "conflict",
    }
    UpdateEnd {
        Accepted = "accepted",
        Rejected = "rejected",
        Ignored = "ignored",
    }
    Delivery {
        Queued = "queued",
        Sending = "sending",
        Sent = "sent",
        /// Mungkin sudah sampai. Hanya orang yang boleh mengirimnya lagi.
        Unknown = "unknown",
        Failed = "failed",
        Cancelled = "cancelled",
    }
}
