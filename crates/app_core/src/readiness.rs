//! Kesiapan otomasi: izin OS, dan bukti bahwa pengenal tulisan milik OS benar-benar bekerja di perangkat ini.

use std::{
    sync::PoisonError,
    time::{Duration, Instant},
};

use cosmus_platform_bridge::{BridgeError, Clarity, Permission};
use tokio::task::spawn_blocking;

use crate::{AppService, Part};

const RETRY: Duration = Duration::from_secs(30);
const LONGEST_RETRY: Duration = Duration::from_secs(600);

/// Pengenal tulisan milik OS, yang dipakai semua langkah lewat layar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Reader {
    /// Belum diperiksa. Pemeriksaannya baru berguna setelah COSMUS boleh melihat layar.
    #[default]
    Unchecked,
    Checking,
    Works,
    /// Hanya pengenal cadangannya yang bekerja, dan itu hanya dipakai untuk membaca.
    ReadsOnly,
    Broken,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Readiness {
    /// Platform ini bisa membaca dan mengendalikan aplikasi lain. Tanpa itu, izin di bawah tidak akan pernah ada.
    pub is_supported: bool,
    /// Izin membaca dan menekan kontrol aplikasi lain.
    pub controls: bool,
    /// Izin mengirim klik dan ketikan.
    pub input: bool,
    /// Izin melihat jendela aplikasi lain.
    pub screen: bool,
    pub reader: Reader,
}

#[derive(Default)]
pub(crate) struct ReaderCheck {
    reader: Reader,
    failures: u32,
    not_before: Option<Instant>,
}

impl ReaderCheck {
    fn is_due(&self) -> bool {
        self.reader != Reader::Works && self.not_before.is_none_or(|at| Instant::now() >= at)
    }

    /// Diperiksa lagi nanti, dengan jeda yang makin panjang.
    fn fell_to(&mut self, reader: Reader) {
        let wait = RETRY.saturating_mul(1 << self.failures.min(5)).min(LONGEST_RETRY);
        *self = Self { reader, failures: self.failures + 1, not_before: Some(Instant::now() + wait) };
    }
}

impl AppService {
    pub fn readiness(&self) -> Readiness {
        let is_granted = |permission| permission == Permission::Granted;
        Readiness {
            is_supported: self.desktop.is_supported(),
            controls: is_granted(self.desktop.permission()),
            input: is_granted(self.desktop.input_permission()),
            screen: is_granted(self.desktop.screen_permission()),
            reader: self.with_reader(|check| check.reader),
        }
    }

    /// Memeriksa pengenalnya lagi sekarang, tanpa menunggu jeda percobaan berikutnya.
    pub fn check_reader_again(&self) {
        self.with_reader(|check| {
            if matches!(check.reader, Reader::Broken | Reader::ReadsOnly) {
                *check = ReaderCheck::default();
            }
        });
    }

    /// Satu pemeriksaan bila sudah waktunya. Pengenal yang lolos tidak diperiksa lagi sampai sebuah langkah gagal
    /// membaca layar.
    pub(crate) async fn tend_reader(&self, on_change: &(dyn Fn() + Send + Sync)) {
        if !self.offers(Part::Apps) || self.desktop.screen_permission() != Permission::Granted {
            self.with_reader(|check| *check = ReaderCheck::default());
            return;
        }
        if !self.with_reader(|check| check.is_due()) {
            return;
        }
        // Selama membaca masih bisa, pemeriksaan ulangnya tidak perlu terlihat.
        self.with_reader(|check| {
            if check.reader != Reader::ReadsOnly {
                check.reader = Reader::Checking;
            }
        });
        on_change();
        let desktop = self.desktop.clone();
        let found = spawn_blocking(move || desktop.check_reader()).await;
        self.with_reader(|check| match found {
            Ok(Ok(Clarity::Full)) => {
                *check = ReaderCheck { reader: Reader::Works, ..ReaderCheck::default() };
            }
            Ok(Ok(Clarity::ReadingOnly)) => check.fell_to(Reader::ReadsOnly),
            _ => check.fell_to(Reader::Broken),
        });
        on_change();
    }

    /// Kegagalan pada layar yang sebenarnya mengalahkan hasil pemeriksaan sebelumnya.
    pub(crate) fn note_unreadable(&self, error: BridgeError) {
        // Yang sudah diketahui rusak tidak menunda pemeriksaan berikutnya.
        if error == BridgeError::Unreadable {
            self.with_reader(|check| {
                if !matches!(check.reader, Reader::Broken | Reader::ReadsOnly) {
                    check.fell_to(Reader::Broken);
                }
            });
        }
    }

    fn with_reader<T>(&self, act: impl FnOnce(&mut ReaderCheck) -> T) -> T {
        act(&mut self.reader.lock().unwrap_or_else(PoisonError::into_inner))
    }
}
