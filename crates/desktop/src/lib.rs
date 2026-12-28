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
mod check_up;
mod connections;
mod consent;
mod control;
mod conversation;
mod costs;
mod crew;
mod desk;
mod feed;
mod film;
mod float;
mod flows;
mod guests;
mod guide;
mod history;
mod inbox;
mod intro;
mod jobs;
mod knowledge;
mod missions;
mod models;
mod office;
mod phrases;
mod picker;
#[cfg(feature = "pilot")]
mod pilot;
mod preferences;
mod queue;
mod rain;
mod recovery;
mod removal;
mod review;
mod root;
mod safekeeping;
mod schedules;
mod screens;
mod sending;
mod services;
mod setup;
mod shell;
mod sprites;
mod stages;
mod start;
mod tasks;
mod telegram;
pub mod text;
mod text_field;
pub mod theme;
mod tour;
mod updates;
mod usage;
mod vigils;
mod voice;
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
    tour::bind_keys(cx);
    review::bind_keys(cx);
    text_field::bind_keys(cx);
}
