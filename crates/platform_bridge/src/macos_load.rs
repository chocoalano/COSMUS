#![expect(unsafe_code, reason = "Pencacah CPU dan daftar anak proses hanya tersedia lewat C")]

use std::{ffi::c_int, ptr, sync::OnceLock};

use crate::load::{CpuTime, OwnLoad};

/// Penjaga runtime dan runtime-nya. Jauh di atas yang pernah dijalankan COSMUS.
const MOST_PROCESSES: usize = 32;
/// Kernel mencacah 100 kali sedetik untuk tiap inti.
const TICK_NS: u64 = 10_000_000;

pub fn cpu_time() -> Option<CpuTime> {
    static HOST: OnceLock<libc::mach_port_t> = OnceLock::new();
    // Tiap pemanggilan `mach_host_self` menambah satu rujukan port, jadi hanya diminta sekali.
    // SAFETY: tidak menerima argumen dan selalu mengembalikan port host proses ini.
    #[expect(deprecated, reason = "crate `mach2` hanya untuk satu fungsi ini tidak sepadan")]
    let host = *HOST.get_or_init(|| unsafe { libc::mach_host_self() });
    let mut ticks = [0_u32; 4];
    let mut count = libc::mach_msg_type_number_t::try_from(ticks.len()).ok()?;
    // SAFETY: `HOST_CPU_LOAD_INFO` menulis paling banyak `count` bilangan 32-bit ke `ticks`.
    let result = unsafe {
        libc::host_statistics(host, libc::HOST_CPU_LOAD_INFO, ticks.as_mut_ptr().cast(), &raw mut count)
    };
    if result != 0 || count != 4 {
        return None;
    }
    let total: u64 = ticks.iter().map(|ticks| u64::from(*ticks)).sum();
    let idle = u64::from(ticks[usize::try_from(libc::CPU_STATE_IDLE).ok()?]);
    Some(CpuTime { busy_ns: (total - idle) * TICK_NS, total_ns: total * TICK_NS })
}

pub fn own_load() -> Option<OwnLoad> {
    let mut load = OwnLoad::default();
    let mut waiting = vec![std::process::id()];
    while let Some(pid) = waiting.pop() {
        // Anak yang baru saja berakhir dilewati. Proses ini sendiri harus selalu terbaca.
        if let Some((cpu, memory)) = usage_of(pid) {
            load.cpu_ns += cpu;
            load.memory += memory;
            load.processes += 1;
        } else if load.processes == 0 {
            return None;
        }
        if load.processes as usize + waiting.len() < MOST_PROCESSES {
            waiting.extend(children_of(pid));
        }
    }
    Some(load)
}

/// Waktu CPU dalam nanodetik dan memori fisik satu proses.
fn usage_of(pid: u32) -> Option<(u64, u64)> {
    let pid = c_int::try_from(pid).ok()?;
    // SAFETY: seluruh isinya bilangan bulat, jadi nol adalah nilai yang sah.
    let mut usage: libc::rusage_info_v4 = unsafe { std::mem::zeroed() };
    // SAFETY: `RUSAGE_INFO_V4` menulis tepat satu `rusage_info_v4`, dan `usage` hidup selama pemanggilan.
    let result =
        unsafe { libc::proc_pid_rusage(pid, libc::RUSAGE_INFO_V4, ptr::from_mut(&mut usage).cast()) };
    if result != 0 {
        return None;
    }
    // Waktunya dalam satuan jam Mach, yang di Apple Silicon bukan nanodetik.
    let ticks = u128::from(usage.ri_user_time) + u128::from(usage.ri_system_time);
    let cpu = u64::try_from(ticks * 1_000_000_000 / u128::from(timebase()?)).ok()?;
    Some((cpu, usage.ri_phys_footprint))
}

fn timebase() -> Option<u64> {
    static HERTZ: OnceLock<Option<u64>> = OnceLock::new();
    *HERTZ.get_or_init(|| {
        let mut value = [0; 8];
        let length = crate::macos::sysctl(c"hw.tbfrequency", &mut value)?;
        (length == 8).then(|| u64::from_ne_bytes(value)).filter(|hertz| *hertz > 0)
    })
}

fn children_of(pid: u32) -> Vec<u32> {
    let Ok(pid) = libc::pid_t::try_from(pid) else { return Vec::new() };
    let mut found: [libc::pid_t; MOST_PROCESSES] = [0; MOST_PROCESSES];
    let bytes = c_int::try_from(size_of_val(&found)).unwrap_or(0);
    // SAFETY: kernel menulis paling banyak `bytes` byte ke `found`.
    let count = unsafe { libc::proc_listchildpids(pid, found.as_mut_ptr().cast(), bytes) };
    let count = usize::try_from(count).unwrap_or(0).min(found.len());
    found[..count].iter().filter_map(|pid| u32::try_from(*pid).ok()).filter(|pid| *pid > 0).collect()
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    /// Satu inti yang bekerja penuh harus terbaca sebagai waktu CPU sebesar waktu dinding, bukan satuan Mach.
    #[test]
    fn a_busy_thread_shows_up_as_the_time_it_worked() {
        let (before, device) = (own_load().unwrap(), cpu_time().unwrap());
        let started = Instant::now();
        while started.elapsed() < Duration::from_millis(400) {
            std::hint::black_box(started.elapsed());
        }
        let (after, later) = (own_load().unwrap(), cpu_time().unwrap());
        let worked = Duration::from_nanos(after.cpu_ns - before.cpu_ns);
        assert!((Duration::from_millis(200)..Duration::from_millis(1_500)).contains(&worked), "{worked:?}");
        assert!(after.memory > 1_000_000);
        assert!(later.total_ns > device.total_ns && later.busy_ns >= device.busy_ns);
    }
}
