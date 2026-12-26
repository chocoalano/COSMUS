//! Waktu untuk aturan sesi. Jam dinding bisa diubah siapa saja, dan jam monotonik berhenti saat perangkat tidur,
//! jadi keduanya dipakai bersama dan yang lebih maju yang menentukan.

use std::{
    sync::Arc,
    time::{Instant, SystemTime, UNIX_EPOCH},
};

pub trait Clock: Send + Sync {
    fn wall_ms(&self) -> i64;
    /// Tidak pernah mundur selama proses hidup.
    fn monotonic_ms(&self) -> i64;
}

pub struct SystemClock(Instant);

impl Default for SystemClock {
    fn default() -> Self {
        Self(Instant::now())
    }
}

impl Clock for SystemClock {
    fn wall_ms(&self) -> i64 {
        let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        i64::try_from(since.as_millis()).unwrap_or(i64::MAX)
    }

    fn monotonic_ms(&self) -> i64 {
        i64::try_from(self.0.elapsed().as_millis()).unwrap_or(i64::MAX)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Moment {
    pub wall_ms: i64,
    pub monotonic_ms: i64,
    /// Tidak pernah mundur, dan ikut menghitung waktu tidur.
    pub now_ms: i64,
}

pub(crate) struct Timeline {
    clock: Arc<dyn Clock>,
    started: (i64, i64),
    latest_ms: i64,
}

impl Timeline {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        let started = (clock.wall_ms(), clock.monotonic_ms());
        Self { clock, started, latest_ms: started.0 }
    }

    pub fn now(&mut self) -> Moment {
        let (wall_ms, monotonic_ms) = (self.clock.wall_ms(), self.clock.monotonic_ms());
        let elapsed = monotonic_ms - self.started.1;
        self.latest_ms = self.latest_ms.max(wall_ms).max(self.started.0 + elapsed);
        Moment { wall_ms, monotonic_ms, now_ms: self.latest_ms }
    }

    /// Memakai jam dinding sekarang sebagai acuan baru, setelah ESAS membenarkan sesi pada jam yang sempat mundur.
    pub fn restart(&mut self) {
        *self = Self::new(self.clock.clone());
    }
}
