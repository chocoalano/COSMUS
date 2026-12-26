//! Menampilkan dialog verifikasi OS satu kali: `cargo run -p cosmus-presence --example hadir`

use cosmus_presence::{Purpose, Reason, confirm, is_available};

fn main() {
    println!("tersedia: {}", is_available());
    let reason = Reason::new("mencoba bukti kehadiran").expect("alasan tetap yang sah");
    println!("hasil: {:?}", confirm(Purpose::UnlockApp.into(), &reason));
}
