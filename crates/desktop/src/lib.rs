//! Antarmuka GPUI COSMUS dan komposisi layanannya.

/// Cmd di macOS, Ctrl di OS lain.
macro_rules! shortcut {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
    };
}

#[cfg(all(feature = "pilot", not(target_os = "macos")))]
compile_error!("profil uji coba hanya untuk macOS");

mod attention;
mod builder;
mod connections;
mod consent;
mod crew;
mod desk;
mod feed;
mod flows;
mod history;
mod inbox;
mod intro;
mod knowledge;
mod models;
mod office;
mod picker;
#[cfg(feature = "pilot")]
mod pilot;
mod preferences;
mod rain;
mod recovery;
mod removal;
mod review;
mod root;
mod safekeeping;
mod schedules;
mod screens;
mod sending;
mod setup;
mod shell;
mod sprites;
mod tasks;
mod telegram;
pub mod text;
mod text_field;
pub mod theme;
mod usage;
mod watch;
mod widgets;

pub use feed::System;
pub use recovery::{Choice, Failure, Rescue};
pub use root::{run, window_options};
pub use shell::{About, FarStop, Screen, Services, Shell};

/// Semua pintasan papan ketik aplikasi.
pub fn bind_keys(cx: &mut gpui::App) {
    screens::bind_keys(cx);
    office::bind_keys(cx);
    intro::bind_keys(cx);
    review::bind_keys(cx);
    text_field::bind_keys(cx);
}
