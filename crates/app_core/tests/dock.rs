//! Dibuka dari Dock dan dari terminal, sebagai proses yang berbeda. Terpisah dari `pengaturan.rs`, karena proses anak
//! sesaat ikut memegang kunci yang sedang diuji di sana.

use std::path::Path;

use cosmus_app_core::{Offered, Settings, read_cli};
use cosmus_egress::Build;
use secrecy::ExposeSecret;

const EMBEDDED: Option<(&str, &str)> = Some(("https://esas.contoh", "client-rilis"));

/// D5: proses dari terminal menerima kedua variabel itu. Proses dari Dock tidak, dan mengambilnya dari file.
#[test]
#[expect(clippy::disallowed_types, reason = "menjalankan tes ini lagi dengan environment lain")]
fn a_process_from_the_dock_gets_from_a_file_what_the_terminal_inherits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(".zshrc");
    std::fs::write(
        &path,
        "export OPENAI_API_KEY=sk-uji-proses\nexport OPENAI_API_BASE=https://ai.contoh.com/v1\n",
    )
    .unwrap();
    let start = |vars: &[(&str, &str)]| {
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "a_started_process_reports_what_it_received", "--nocapture"])
            .env_clear()
            .env("COSMUS_UJI_FILE", &path)
            .envs(vars.iter().copied())
            .output()
            .unwrap();
        assert!(output.status.success());
        String::from_utf8(output.stdout).unwrap()
    };
    let terminal =
        start(&[("OPENAI_API_KEY", "sk-uji-proses"), ("OPENAI_API_BASE", "https://ai.contoh.com/v1")]);
    assert!(terminal.contains("environment: true"), "{terminal}");
    let dock = start(&[]);
    assert!(dock.contains("environment: false") && dock.contains("file: true"), "{dock}");
}

/// Dijalankan sebagai proses tersendiri oleh tes di atasnya. Tanpa file dari sana, tidak ada yang diperiksa.
#[test]
fn a_started_process_reports_what_it_received() {
    let Some(path) = std::env::var_os("COSMUS_UJI_FILE") else { return };
    let is_whole = |offered: Offered| {
        offered.key.expose_secret() == "sk-uji-proses"
            && offered.base.as_deref() == Some("https://ai.contoh.com/v1")
    };
    let vars = std::env::vars().collect();
    let settings = Settings::resolve(Build::Release, EMBEDDED, &vars, Path::new("/data")).unwrap();
    println!("environment: {}", settings.offered.is_some_and(is_whole));
    println!("file: {}", read_cli(Path::new(&path)).is_ok_and(is_whole));
}
