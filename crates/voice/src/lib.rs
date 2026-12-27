//! Suara: satu tekanan tombol untuk bicara, dan pembaca hasil. Aturannya di `docs/06-security.md` bagian "Suara".
//!
//! Crate ini tidak mengenal persetujuan, jaringan, atau penyimpanan. Yang keluar dari sini hanya tulisan, dan hanya kepada
//! pemanggilnya.

use std::sync::Arc;

#[cfg(target_os = "macos")]
mod macos;

/// Urutannya sama dengan `State` di `suara.swift`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hearing {
    /// OS atau perangkatnya tidak bisa.
    Unsupported,
    /// Mikrofonnya ditolak di pengaturan OS.
    Denied,
    /// Izinnya belum diminta, atau paket bahasanya belum ada.
    Unprepared,
    Ready,
}

/// Kabar dari satu kali mendengarkan. Sengaja tanpa `Debug`, supaya hasil dikte tidak ikut tercetak.
#[derive(Clone, PartialEq, Eq)]
pub enum Heard {
    /// Seluruh yang terdengar sejauh ini. Ekornya masih bisa berubah.
    Text(String),
    /// Mikrofonnya tidak bisa dipakai atau terputus.
    Failed,
    /// Selalu yang terakhir, dan tepat satu kali.
    Ended,
}

pub type Hears = Box<dyn FnMut(Heard) + Send>;
pub type Ends = Box<dyn FnOnce() + Send>;

pub trait Voice: Send + Sync {
    /// Bertanya kepada OS, jadi dipanggil di luar thread layar.
    fn hearing(&self) -> Hearing;
    /// Meminta izin mikrofon dan paket bahasanya. Bisa memakan waktu beberapa menit.
    fn prepare(&self) -> Hearing;
    /// `false` bila tidak bisa dimulai atau masih ada yang didengarkan. Selain itu `hears` pasti menerima
    /// [`Heard::Ended`].
    fn listen(&self, hears: Hears) -> bool;
    /// Mikrofonnya berhenti. Kata terakhir masih menyusul sebelum [`Heard::Ended`].
    fn stop(&self);
    fn can_read(&self) -> bool;
    /// `false` bila tidak ada suara bahasa Indonesia. Membacakan yang baru menghentikan yang lama. Selain itu `ends` pasti
    /// dipanggil, juga saat dihentikan.
    fn read(&self, text: &str, ends: Ends) -> bool;
    fn hush(&self);
}

/// Perangkat tanpa suara.
pub struct Nothing;

impl Voice for Nothing {
    fn hearing(&self) -> Hearing {
        Hearing::Unsupported
    }

    fn prepare(&self) -> Hearing {
        Hearing::Unsupported
    }

    fn listen(&self, _: Hears) -> bool {
        false
    }

    fn stop(&self) {}

    fn can_read(&self) -> bool {
        false
    }

    fn read(&self, _: &str, _: Ends) -> bool {
        false
    }

    fn hush(&self) {}
}

/// Suara milik perangkat ini.
pub fn system() -> Arc<dyn Voice> {
    #[cfg(target_os = "macos")]
    return Arc::new(macos::Mac);
    #[cfg(not(target_os = "macos"))]
    Arc::new(Nothing)
}

#[cfg(all(target_os = "macos", feature = "test-support"))]
pub mod testing {
    pub use crate::macos::testing::*;
}

/// Bagian yang sudah pasti, dan ekor yang masih bisa berubah. Ekor yang baru menggantikan yang lama.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[derive(Default)]
struct Said {
    settled: String,
    tentative: String,
}

#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
impl Said {
    fn settle(&mut self, text: &str) {
        self.settled = joined(&self.settled, text);
        self.tentative.clear();
    }

    fn guess(&mut self, text: &str) {
        self.tentative = text.to_owned();
    }

    fn whole(&self) -> String {
        joined(&self.settled, &self.tentative)
    }
}

/// Pengenalnya kadang menyertakan spasi di antara bagian, dan kadang tidak.
fn joined(before: &str, after: &str) -> String {
    let (before, after) = (before.trim_end(), after.trim());
    let attaches = after.starts_with(|c: char| ".,!?;:%)".contains(c));
    let gap = if before.is_empty() || after.is_empty() || attaches { "" } else { " " };
    format!("{before}{gap}{after}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_guess_is_replaced_and_never_repeated() {
        let mut said = Said::default();
        said.guess("ring");
        said.guess("ringkas lapor");
        assert_eq!(said.whole(), "ringkas lapor");
        said.settle("Ringkas laporan");
        assert_eq!(said.whole(), "Ringkas laporan");
        said.guess(" minggu");
        assert_eq!(said.whole(), "Ringkas laporan minggu");
        said.settle(" minggu ini");
        said.settle(".");
        assert_eq!(said.whole(), "Ringkas laporan minggu ini.");
        // Tebakan yang hilang tanpa pernah pasti tidak tertinggal.
        said.guess("eh");
        said.guess("");
        assert_eq!(said.whole(), "Ringkas laporan minggu ini.");
    }

    #[test]
    fn a_device_without_a_voice_never_starts() {
        let nothing = Nothing;
        assert_eq!((nothing.hearing(), nothing.prepare()), (Hearing::Unsupported, Hearing::Unsupported));
        assert!(!nothing.listen(Box::new(|_| panic!("tidak ada yang didengar"))));
        assert!(!nothing.can_read() && !nothing.read("halo", Box::new(|| panic!("tidak ada yang dibaca"))));
    }
}
