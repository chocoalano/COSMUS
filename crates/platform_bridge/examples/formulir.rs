//! Aplikasi uji sebagai program sendiri, untuk dicoba dengan tangan atau dipakai tes lain sebagai aplikasi lain:
//! `cargo run -p cosmus-platform-bridge --example formulir -- jendela`, lalu tulis `mulai`.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
#[path = "../tests/formulir/mod.rs"]
mod formulir;

#[cfg(target_os = "macos")]
fn main() {
    formulir::run(|| {});
}
