//! Jendela obrolan tiruan sebagai program sendiri, untuk tes yang memperlakukannya sebagai aplikasi lain:
//! `cargo run -p cosmus-platform-bridge --example obrolan -- jendela`

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
#[path = "../tests/obrolan/mod.rs"]
mod obrolan;

#[cfg(target_os = "macos")]
fn main() {
    obrolan::run(|| {});
}
