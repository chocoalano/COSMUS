//! Mencetak izin aksesibilitas dan keadaan layar tiap detik selama 20 detik. Kunci layar untuk melihat perubahannya:
//! `cargo run -p cosmus-platform-bridge --example sesi`

use std::{thread, time::Duration};

use cosmus_platform_bridge::{Desktop, NativeDesktop, os_session};

fn main() {
    let desktop = NativeDesktop::default();
    println!("izin aksesibilitas: {:?}", desktop.permission());
    for second in 0..20 {
        println!("{second:>2} dtk: {:?}", os_session());
        thread::sleep(Duration::from_secs(1));
    }
}
