//! Beban COSMUS dan perangkatnya, serta keadaan pekerjaan latar. Diukur di pekerjaan latar, dan layar hanya membaca
//! hasilnya. Semuanya tetap di memori perangkat ini.

use std::{
    collections::{BTreeMap, VecDeque},
    path::Path,
    sync::{
        Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use cosmus_platform_bridge::{CpuTime, OwnLoad, cpu_time, device, own_load};

use crate::AppService;

/// Selama kartu monitoringnya terlihat.
const SEEN_EVERY_MS: i64 = 2_000;
const UNSEEN_EVERY_MS: i64 = 15_000;
const KEPT: usize = 60;
/// Pekerja yang melewati waktu istirahatnya selama ini dianggap tidak menjawab.
const LATE_MS: i64 = 30_000;
/// Giliran yang lebih singkat dari ini tidak ditampilkan sebagai pekerjaan.
const BUSY_MS: i64 = 3_000;

/// Satu pembacaan mentah. Yang tidak terbaca dibiarkan kosong.
#[derive(Debug, Clone, Copy, Default)]
pub struct Meters {
    pub cpu: Option<CpuTime>,
    pub own: Option<OwnLoad>,
    pub ram_total: Option<u64>,
    pub ram_available: Option<u64>,
    pub disk_free: Option<u64>,
}

pub fn native_meters(data_dir: &Path) -> Meters {
    let device = device(data_dir);
    Meters {
        cpu: cpu_time(),
        own: own_load(),
        ram_total: device.ram_total,
        ram_available: device.ram_available,
        disk_free: device.disk_free,
    }
}

/// CPU dalam per seribu dari seluruh kemampuan perangkat, dirata-rata sejak cuplikan sebelumnya.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sample {
    pub at_ms: i64,
    pub own_cpu: Option<u16>,
    pub own_ram: Option<u64>,
    pub device_cpu: Option<u16>,
    pub ram_used: Option<u64>,
    pub ram_total: Option<u64>,
    pub disk_free: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkerState {
    Ready,
    /// Sedang mengerjakan sesuatu yang lama.
    Busy,
    /// Menunggu ruang disk.
    Paused,
    /// Gagal, dan sedang menunggu dimulai lagi.
    Restarting,
    /// Tidak memberi kabar melewati waktunya.
    Silent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Worker {
    pub name: &'static str,
    pub state: WorkerState,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Load {
    /// Yang tertua lebih dulu, paling banyak 60.
    pub samples: Vec<Sample>,
    pub workers: Vec<Worker>,
    /// Usia cuplikan terakhir dalam detik, dibulatkan ke bawah per sepuluh detik.
    pub age_s: i64,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum Beat {
    Working,
    /// Beserta lama istirahatnya dalam milidetik.
    Resting(i64),
    Paused,
    Restarting,
}

type Read = Box<dyn Fn() -> Meters + Send + Sync>;

pub(crate) struct Monitor {
    read: Read,
    is_seen: AtomicBool,
    book: Mutex<Book>,
}

#[derive(Default)]
struct Book {
    last: Meters,
    samples: VecDeque<Sample>,
    beats: BTreeMap<(&'static str, u8), (Beat, i64)>,
}

impl Monitor {
    pub fn new(read: Read) -> Self {
        Self { read, is_seen: AtomicBool::new(false), book: Mutex::default() }
    }

    /// Mengukur bila sudah waktunya.
    pub fn sample(&self, now_ms: i64) -> bool {
        let every = if self.is_seen.load(Ordering::Acquire) { SEEN_EVERY_MS } else { UNSEEN_EVERY_MS };
        // Jam yang mundur tidak menghentikan pengukuran.
        let is_early = |last: &Sample| (0..every).contains(&(now_ms - last.at_ms));
        if self.book().samples.back().is_some_and(is_early) {
            return false;
        }
        let now = (self.read)();
        let mut book = self.book();
        let before = std::mem::replace(&mut book.last, now);
        let elapsed = now.cpu.zip(before.cpu).and_then(|(now, before)| {
            let total = now.total_ns.checked_sub(before.total_ns).filter(|total| *total > 0)?;
            Some((total, now.busy_ns.checked_sub(before.busy_ns)?))
        });
        // Runtime yang baru berhenti membawa pergi waktunya, jadi selisihnya bisa negatif.
        let worked = now.own.zip(before.own).and_then(|(now, before)| now.cpu_ns.checked_sub(before.cpu_ns));
        let share = |part: u64, total: u64| u16::try_from(part.min(total) * 1_000 / total).unwrap_or(1_000);
        book.samples.push_back(Sample {
            at_ms: now_ms,
            own_cpu: elapsed.zip(worked).map(|((total, _), worked)| share(worked, total)),
            own_ram: now.own.map(|own| own.memory),
            device_cpu: elapsed.map(|(total, busy)| share(busy, total)),
            ram_used: now.ram_total.zip(now.ram_available).map(|(total, free)| total.saturating_sub(free)),
            ram_total: now.ram_total,
            disk_free: now.disk_free,
        });
        if book.samples.len() > KEPT {
            book.samples.pop_front();
        }
        true
    }

    /// `lane` membedakan dua jalur dengan nama yang sama.
    pub fn beat(&self, name: &'static str, lane: u8, beat: Beat, now_ms: i64) {
        self.book().beats.insert((name, lane), (beat, now_ms));
    }

    pub fn load(&self, now_ms: i64) -> Load {
        let book = self.book();
        let workers = book.beats.iter().map(|((name, _), (beat, at_ms))| {
            let since = now_ms - at_ms;
            let state = match beat {
                Beat::Working if since > BUSY_MS => WorkerState::Busy,
                Beat::Resting(rest) if since > rest + LATE_MS => WorkerState::Silent,
                Beat::Working | Beat::Resting(_) => WorkerState::Ready,
                Beat::Paused => WorkerState::Paused,
                Beat::Restarting => WorkerState::Restarting,
            };
            Worker { name, state }
        });
        let age_s = book.samples.back().map_or(0, |last| (now_ms - last.at_ms).max(0) / 10_000 * 10);
        Load { workers: workers.collect(), samples: book.samples.iter().copied().collect(), age_s }
    }

    fn book(&self) -> MutexGuard<'_, Book> {
        self.book.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl AppService {
    /// Kantor sedang terlihat, jadi angkanya diperbarui lebih sering.
    pub fn watch_load(&self, is_seen: bool) {
        self.monitor.is_seen.store(is_seen, Ordering::Release);
    }

    pub fn load(&self) -> Load {
        self.monitor.load(self.now_ms())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    const SECOND: u64 = 1_000_000_000;

    fn at(cpu_s: u64, busy_s: u64, own_s: u64) -> Meters {
        Meters {
            cpu: Some(CpuTime { busy_ns: busy_s * SECOND, total_ns: cpu_s * SECOND }),
            own: Some(OwnLoad { cpu_ns: own_s * SECOND, memory: 300, processes: 1 }),
            ram_total: Some(1_000),
            ram_available: Some(400),
            disk_free: None,
        }
    }

    fn monitor() -> (Monitor, Arc<Mutex<Meters>>) {
        let now = Arc::new(Mutex::new(at(100, 50, 10)));
        let shown = now.clone();
        (Monitor::new(Box::new(move || *shown.lock().unwrap())), now)
    }

    #[test]
    fn the_share_of_the_cpu_comes_from_two_readings() {
        let (monitor, now) = monitor();
        assert!(monitor.sample(0));
        let first = monitor.load(0).samples[0];
        assert_eq!((first.own_cpu, first.device_cpu), (None, None), "satu pembacaan belum cukup");
        assert_eq!((first.own_ram, first.ram_used, first.disk_free), (Some(300), Some(600), None));
        *now.lock().unwrap() = at(200, 90, 15);
        monitor.is_seen.store(true, Ordering::Release);
        assert!(!monitor.sample(1_999));
        assert!(monitor.sample(2_000));
        let second = monitor.load(2_000).samples[1];
        assert_eq!((second.own_cpu, second.device_cpu), (Some(50), Some(400)));

        // Pencacah yang mundur atau tidak terbaca menjadi kosong, bukan nol.
        *now.lock().unwrap() = Meters { own: None, ..at(150, 10, 0) };
        assert!(monitor.sample(4_000));
        let third = monitor.load(4_000).samples[2];
        assert_eq!((third.own_cpu, third.own_ram, third.device_cpu), (None, None, None));
    }

    #[test]
    fn an_unseen_office_is_measured_less_often_and_history_stays_short() {
        let (monitor, _) = monitor();
        let taken = (0..200).filter(|second| monitor.sample(second * 1_000)).count();
        assert_eq!(taken, 14, "tiap 15 detik");
        monitor.is_seen.store(true, Ordering::Release);
        for second in 200..500 {
            monitor.sample(second * 1_000);
        }
        let load = monitor.load(500_000);
        assert_eq!((load.samples.len(), load.age_s), (KEPT, 0));
        assert_eq!(monitor.load(544_000).age_s, 40, "cuplikan lama menyebutkan usianya");
        assert!(monitor.sample(0), "jam yang mundur tidak menghentikan pengukuran");
    }

    #[test]
    fn a_worker_that_stops_answering_is_noticed() {
        let (monitor, _) = monitor();
        monitor.beat("local", 0, Beat::Working, 0);
        monitor.beat("cloud", 0, Beat::Resting(1_000), 0);
        monitor.beat("cloud", 1, Beat::Restarting, 0);
        let states = |now| monitor.load(now).workers.iter().map(|worker| worker.state).collect::<Vec<_>>();
        assert_eq!(states(1_000), [WorkerState::Ready, WorkerState::Restarting, WorkerState::Ready]);
        assert_eq!(states(60_000), [WorkerState::Silent, WorkerState::Restarting, WorkerState::Busy]);
    }
}
