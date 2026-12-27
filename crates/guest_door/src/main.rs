//! `cosmus-mcp <soket> <sambungan>`: dijalankan agen coding, bukan orangnya. Perintah lengkapnya ditampilkan COSMUS.

#[cfg(unix)]
#[tokio::main(flavor = "current_thread")]
async fn main() {
    let mut given = std::env::args_os().skip(1);
    let (socket, guest) = (given.next(), given.next().and_then(|guest| guest.into_string().ok()));
    let (Some(socket), Some(guest), None) = (socket, guest, given.next()) else {
        eprintln!("Salin perintahnya dari Pengaturan COSMUS, bagian Agen coding.");
        std::process::exit(2);
    };
    let ended =
        cosmus_guest_door::relay(tokio::io::stdin(), tokio::io::stdout(), socket.as_ref(), &guest).await;
    // Tanpa ini prosesnya menunggu pembacaan stdin yang tidak pernah selesai.
    std::process::exit(i32::from(ended.is_err()));
}

#[cfg(not(unix))]
fn main() {
    eprintln!("Agen coding belum didukung di sistem ini.");
    std::process::exit(2);
}
