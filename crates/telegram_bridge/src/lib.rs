//! Bahasa bot Telegram: update yang masuk, perintah yang dikenal, dan pesan yang boleh keluar. Aturannya di
//! `docs/06-security.md` bagian "Notifikasi dan Telegram".
//!
//! Di sini tidak ada jaringan atau database. Update hanya menjadi salah satu perintah di [`Command`], dan yang keluar
//! hanya salah satu jenis di [`Report`].

mod command;
mod report;
pub mod steps;
pub mod team;
mod update;

pub use command::{Command, Misread, reference};
pub use report::{Counts, Report, RunLine, TEXT_CHARS, TITLES_SHOWN, TaskLine, Why, safe_title};
pub use team::Team;
pub use update::{Bot, Event, Refusal, Sender, Update, answer, read_bot, read_sent, read_updates};

/// Bentuk nama bot dan nama pengguna Telegram.
fn is_username(text: &str) -> bool {
    (1..=64).contains(&text.len()) && text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
