//! Belum ada adapter untuk platform ini, jadi tidak ada aplikasi yang bisa dilihat atau dikendalikan.

pub use crate::nothing::{Nothing as NativeDesktop, Nothing as NativeAgenda};

/// Belum ada menu atau pintasan global di platform ini.
#[derive(Debug)]
pub enum StopSwitch {}

impl StopSwitch {
    pub fn install(_: impl Fn() + 'static) -> Option<Self> {
        None
    }

    #[must_use]
    pub fn offering_talk(self, _: impl Fn() + 'static) -> Self {
        self
    }

    pub fn show(&self, _: bool) {}

    pub fn has_shortcut(&self) -> bool {
        false
    }

    pub fn has_talk_shortcut(&self) -> bool {
        false
    }
}
