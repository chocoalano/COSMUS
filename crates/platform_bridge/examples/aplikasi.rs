//! Menampilkan aplikasi berjalan yang identitasnya bisa diverifikasi. Tidak menyentuh satu pun:
//! `cargo run -p cosmus-platform-bridge --example aplikasi`

use std::time::Instant;

use cosmus_approval::standing;
use cosmus_platform_bridge::{Desktop, NativeDesktop};

fn main() {
    let desktop = NativeDesktop::default();
    let since = Instant::now();
    let found = desktop.running();
    println!(
        "izin {:?}, layar {:?}, {} aplikasi, {:?}",
        desktop.permission(),
        desktop.session(),
        found.len(),
        since.elapsed()
    );
    for found in found {
        let standing = standing(&found.app, found.is_developer_tool);
        println!("{:<28} {:<40} {:<18} {standing:?}", found.name, found.app.id, found.app.signer);
    }
}
