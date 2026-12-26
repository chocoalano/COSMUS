//! Biaya monitoring itu sendiri: `cargo run --release -p cosmus-platform-bridge --example beban`.
//!
//! Satu cuplikan membaca tiga hal yang sama dengan yang dibaca kartu monitoring. Angkanya dibandingkan dengan jarak
//! antar cuplikan, 2 detik selama kartunya terlihat dan 15 detik selama tidak.

use std::{
    hint::black_box,
    time::{Duration, Instant},
};

use cosmus_platform_bridge::{cpu_time, device, own_load};

const TIMES: u32 = 300;

fn main() {
    let folder = std::env::temp_dir();
    let sample = || black_box((device(&folder), cpu_time(), own_load()));
    sample();
    let before = own_load().expect("beban proses ini terbaca");
    let mut each: Vec<Duration> = (0..TIMES)
        .map(|_| {
            let started = Instant::now();
            sample();
            started.elapsed()
        })
        .collect();
    let after = own_load().expect("beban proses ini terbaca");
    each.sort_unstable();
    let cpu = Duration::from_nanos((after.cpu_ns - before.cpu_ns) / u64::from(TIMES));
    let of_one_core = |every: f64| cpu.as_secs_f64() / every * 100.;
    println!(
        "satu cuplikan: tengah {:?}, terlama {:?}, waktu CPU {cpu:?}",
        each[each.len() / 2],
        each[each.len() - 1]
    );
    println!("terlihat: {:.4}% dari satu inti, tidak terlihat: {:.4}%", of_one_core(2.), of_one_core(15.));
    println!("memori proses: {} KiB sebelum, {} KiB sesudah", before.memory >> 10, after.memory >> 10);
}
