//! Sumber konfigurasi dan satu instance per profil OS.

use std::{
    collections::HashMap,
    path::Path,
    sync::{Mutex, PoisonError},
};

use cosmus_app_core::{CliError, InstanceLock, Offered, Settings, SettingsError, cli_files, read_cli};
use cosmus_egress::Build;
use secrecy::ExposeSecret;

const EMBEDDED: Option<(&str, &str)> = Some(("https://esas.contoh", "client-rilis"));

fn env(pairs: &[(&str, &str)]) -> HashMap<String, String> {
    pairs.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect()
}

fn dev(pairs: &[(&str, &str)]) -> Result<Settings, SettingsError> {
    Settings::resolve(Build::Development, None, &env(pairs), Path::new("/data"))
}

/// Siapa pun yang bisa menaruh satu berkas atau variabel tidak boleh mengarahkan login ke server lain.
#[test]
fn a_release_build_ignores_the_environment() {
    let hostile = env(&[
        ("COSMUS_DEV_SSO_ISSUER", "http://127.0.0.1:9"),
        ("COSMUS_DEV_SSO_CLIENT_ID", "client-penyerang"),
        ("COSMUS_DEV_SSO_PLAIN_HTTP", "http://203.0.113.7:30005"),
        ("COSMUS_DEV_DATA_DIR", "/tmp/penyerang"),
    ]);
    let settings = Settings::resolve(Build::Release, EMBEDDED, &hostile, Path::new("/data")).unwrap();
    assert_eq!(settings.issuer.as_str(), "https://esas.contoh");
    assert_eq!(settings.client_id, "client-rilis");
    assert_eq!(settings.data_dir, Path::new("/data/COSMUS"));
    assert!(!settings.is_development);
}

#[test]
fn a_release_build_without_an_embedded_server_refuses_to_start() {
    let empty = env(&[]);
    for embedded in [None, Some(("http://192.168.0.10:8000", "client")), Some(("https://esas.contoh", ""))] {
        assert!(Settings::resolve(Build::Release, embedded, &empty, Path::new("/data")).is_err());
    }
}

#[test]
fn a_development_build_keeps_its_data_and_keys_apart() {
    let settings =
        dev(&[("COSMUS_DEV_SSO_ISSUER", "http://192.168.0.10:8000"), ("COSMUS_DEV_SSO_CLIENT_ID", "abc")])
            .unwrap();
    assert!(settings.is_development);
    assert_eq!(settings.data_dir, Path::new("/data/COSMUS Pengembangan"));
    let release = Settings::resolve(Build::Release, EMBEDDED, &env(&[]), Path::new("/data")).unwrap();
    assert_ne!(settings.vault_service, release.vault_service);
}

#[test]
fn missing_or_wrong_development_values_are_named() {
    assert!(matches!(dev(&[]), Err(SettingsError::Missing("COSMUS_DEV_SSO_ISSUER"))));
    let without_client = dev(&[("COSMUS_DEV_SSO_ISSUER", "http://localhost:8000")]);
    assert!(matches!(without_client, Err(SettingsError::Missing("COSMUS_DEV_SSO_CLIENT_ID"))));
    let slash =
        dev(&[("COSMUS_DEV_SSO_ISSUER", "http://localhost:8000/"), ("COSMUS_DEV_SSO_CLIENT_ID", "abc")]);
    assert!(matches!(slash, Err(SettingsError::InvalidIssuer)));
}

/// Alamat publik tanpa TLS harus ditulis dua kali, sama persis. Satu variabel saja tidak cukup.
#[test]
fn a_public_http_issuer_needs_the_owners_own_line() {
    let public = "http://203.0.113.7:30005";
    let with = |plain: &[(&str, &str)]| {
        let own = [("COSMUS_DEV_SSO_ISSUER", public), ("COSMUS_DEV_SSO_CLIENT_ID", "abc")];
        dev(&[&own[..], plain].concat())
    };
    for plain in [None, Some(""), Some("true"), Some("http://203.0.113.8:30005")] {
        let line = plain.map(|value| ("COSMUS_DEV_SSO_PLAIN_HTTP", value));
        assert!(matches!(with(line.as_slice()), Err(SettingsError::InvalidIssuer)), "{plain:?}");
    }
    let settings = with(&[("COSMUS_DEV_SSO_PLAIN_HTTP", public)]).unwrap();
    assert_eq!(settings.issuer.as_str(), public);
}

#[test]
fn an_embedded_http_issuer_is_refused_even_when_the_environment_names_it() {
    let public = "http://203.0.113.7:30005";
    let named = env(&[("COSMUS_DEV_SSO_PLAIN_HTTP", public)]);
    let release = Settings::resolve(Build::Release, Some((public, "client")), &named, Path::new("/data"));
    assert!(matches!(release, Err(SettingsError::InvalidIssuer)));
}

/// `OPENAI_API_KEY` dan `OPENAI_API_BASE` hanya ditawarkan ke isian. Isinya tidak pernah ikut tercetak.
#[test]
fn openai_variables_are_offered_and_never_printed() {
    let offered = |pairs: &[(&str, &str)]| {
        let settings = Settings::resolve(Build::Release, EMBEDDED, &env(pairs), Path::new("/d")).unwrap();
        assert!(!format!("{settings:?}").contains("rahasia"));
        settings.offered.map(|offered| (offered.base, offered.key.expose_secret().to_owned()))
    };
    let key = ("OPENAI_API_KEY", "kunci-rahasia");
    let base = |text: &str| Some((Some(text.to_owned()), "kunci-rahasia".to_owned()));
    assert_eq!(offered(&[]), None);
    assert_eq!(offered(&[("OPENAI_API_BASE", "https://ai.contoh.com/v1")]), None, "alamat tanpa kunci");
    assert_eq!(offered(&[("OPENAI_API_KEY", "")]), None);
    assert_eq!(offered(&[("OPENAI_API_KEY", &"x".repeat(513))]), None);
    assert_eq!(offered(&[key]), Some((None, "kunci-rahasia".into())));
    assert_eq!(offered(&[key, ("OPENAI_API_BASE", "")]), Some((None, "kunci-rahasia".into())));
    assert_eq!(offered(&[key, ("OPENAI_API_BASE", "https://a.contoh.com")]), base("https://a.contoh.com"));
    assert_eq!(offered(&[key, ("OPENAI_BASE_URL", "https://b.contoh.com")]), base("https://b.contoh.com"));
    let both =
        [key, ("OPENAI_API_BASE", "https://a.contoh.com"), ("OPENAI_BASE_URL", "https://b.contoh.com")];
    assert_eq!(offered(&both), base("https://a.contoh.com"));
}

/// Variabel ini hanya memperketat, jadi berlaku juga di rilis.
#[test]
fn forced_offline_works_in_every_build() {
    let forced = env(&[("COSMUS_FORCE_OFFLINE", "true")]);
    assert!(Settings::resolve(Build::Release, EMBEDDED, &forced, Path::new("/d")).unwrap().force_offline);
    assert!(!Settings::resolve(Build::Release, EMBEDDED, &env(&[]), Path::new("/d")).unwrap().force_offline);
}

/// Yang diambil dari sebuah file konfigurasi, atau alasannya tidak bisa.
fn taken(name: &str, text: &str) -> Result<(Option<String>, String), CliError> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(name);
    std::fs::write(&path, text).unwrap();
    let Offered { base, key } = read_cli(&path)?;
    Ok((base, key.expose_secret().to_owned()))
}

/// D5: aplikasi yang dibuka dari Dock tidak mewarisi environment terminal, jadi nilainya dibaca dari file yang dipilih
/// orangnya. Dua nama saja yang diambil, dan yang terakhir berlaku, sama seperti di shell.
#[test]
fn a_terminal_configuration_gives_only_the_key_and_its_address() {
    let key = |key: &str| Ok((None, key.to_owned()));
    let shell = "export PATH=\"$HOME/bin:$PATH\"\n# export OPENAI_API_KEY=komentar\n\
                 export OPENAI_API_KEY='sk-lama-lama'\nMY_OPENAI_API_KEY=lain-lain\n\
                 export OPENAI_API_KEY=\"sk-baru-baru\" # kerja\nexport OPENAI_API_BASE=https://ai.contoh.com/v1\n";
    assert_eq!(taken(".zshrc", shell), Ok((Some("https://ai.contoh.com/v1".into()), "sk-baru-baru".into())));
    assert_eq!(taken(".env", "OPENAI_API_KEY=sk-polos-polos\r\n"), key("sk-polos-polos"));
    assert_eq!(taken(".profile", "OPENAI_API_KEY=sk-satu-satu; export OPENAI_API_KEY"), key("sk-satu-satu"));
    assert_eq!(taken("config.fish", "set -gx OPENAI_API_KEY sk-ikan-ikan"), key("sk-ikan-ikan"));
    let codex = r#"{"OPENAI_API_KEY":"sk-codex-codex","tokens":{"OPENAI_API_KEY":"sk-dalam-dalam"}}"#;
    assert_eq!(taken("auth.json", codex), key("sk-codex-codex"));
}

/// Isi file itu tidak pernah dijalankan. Nilai yang baru ada sesudah dijalankan ditolak, bukan ditebak.
#[test]
fn a_terminal_configuration_is_never_run() {
    for value in [
        "$(cat ~/kunci)",
        "`cat ~/kunci`",
        "\"$OTHER\"",
        "$OTHER",
        "\"sk-\\x41-lain\"",
        "'sk-tanpa-tutup",
        // Di shell, potongan yang menempel ikut menjadi nilainya.
        "'sk-depan-depan'$OTHER",
        "\"sk-depan-depan\"belakang",
    ] {
        assert_eq!(
            taken(".zshrc", &format!("export OPENAI_API_KEY={value}")),
            Err(CliError::Computed),
            "{value}"
        );
    }
    let base = "OPENAI_API_KEY=sk-polos-polos\nOPENAI_API_BASE=$BASE";
    assert_eq!(taken(".zshrc", base), Err(CliError::Computed), "alamat yang hilang tidak diganti OpenAI");
    for text in [
        "",
        "OPENAI_API_KEY=",
        "OPENAI_API_KEY=\"\"",
        "{}",
        r#"{"OPENAI_API_KEY":null}"#,
        "OPENAI_API_BASE=https://a.co",
    ] {
        assert_eq!(taken(".zshrc", text), Err(CliError::NoKey), "{text}");
    }
    let long = format!("OPENAI_API_KEY={}", "x".repeat(513));
    assert_eq!(taken(".zshrc", &long), Err(CliError::NoKey));
    assert_eq!(taken(".zshrc", &"#".repeat(300_000)), Err(CliError::TooLarge));
    let dir = tempfile::tempdir().unwrap();
    assert_eq!(read_cli(dir.path()).unwrap_err(), CliError::Unreadable, "folder");
    assert_eq!(read_cli(&dir.path().join("tidak-ada")).unwrap_err(), CliError::Unreadable);
}

/// Pipa tidak pernah selesai dibaca, jadi layarnya akan menunggu tanpa akhir.
#[cfg(unix)]
#[test]
fn a_pipe_is_refused_instead_of_waited_for() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pipa");
    let made = {
        let _alone = BIRTH.lock().unwrap_or_else(PoisonError::into_inner);
        #[expect(clippy::disallowed_types, reason = "std tidak bisa membuat pipa bernama")]
        std::process::Command::new("mkfifo").arg(&path).status().unwrap()
    };
    assert!(made.success());
    let (send, answer) = std::sync::mpsc::channel();
    std::thread::spawn(move || send.send(read_cli(&path).map(|_| ())));
    let answer = answer.recv_timeout(std::time::Duration::from_secs(5));
    assert_eq!(answer, Ok(Err(CliError::Unreadable)));
}

/// Yang ditawarkan hanya nama file yang memang ada. Isinya belum dibaca.
#[test]
fn only_configurations_that_exist_are_offered() {
    let dir = tempfile::tempdir().unwrap();
    assert!(cli_files(dir.path()).is_empty());
    std::fs::write(dir.path().join(".zshrc"), "").unwrap();
    std::fs::create_dir_all(dir.path().join(".codex")).unwrap();
    std::fs::write(dir.path().join(".codex/auth.json"), "{}").unwrap();
    std::fs::create_dir(dir.path().join(".bashrc")).unwrap();
    std::fs::write(dir.path().join("catatan.txt"), "").unwrap();
    assert_eq!(cli_files(dir.path()), [".zshrc", ".codex/auth.json"].map(|name| dir.path().join(name)));
}

#[test]
fn an_env_file_is_read_without_surprises() {
    let text = "# komentar\n\nA=1\n B = dua kata \nC=\"tiga\"\nD=\ntanpa sama dengan\nE=x=y\n";
    let values = cosmus_app_core::parse_env(text);
    assert_eq!(values, env(&[("A", "1"), ("B", "dua kata"), ("C", "tiga"), ("D", ""), ("E", "x=y")]));
}

/// Proses yang baru lahir sempat ikut memegang kunci milik tes lain, jadi keduanya bergantian.
static BIRTH: Mutex<()> = Mutex::new(());

#[test]
fn only_one_instance_uses_the_data_folder() {
    let _alone = BIRTH.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let first = InstanceLock::acquire(dir.path()).unwrap().expect("belum ada yang memakai");
    assert!(InstanceLock::acquire(dir.path()).unwrap().is_none());
    drop(first);
    assert!(InstanceLock::acquire(dir.path()).unwrap().is_some());
}

/// Proses kedua hanya boleh meminta jendela yang sudah ada ditampilkan, lalu berhenti.
#[test]
fn a_second_process_asks_the_first_to_show_its_window() {
    let _alone = BIRTH.lock().unwrap_or_else(PoisonError::into_inner);
    let dir = tempfile::tempdir().unwrap();
    let first = InstanceLock::acquire(dir.path()).unwrap().unwrap();
    assert!(!first.was_called());
    InstanceLock::call(dir.path()).unwrap();
    assert!(first.was_called());
    assert!(!first.was_called(), "satu permintaan dijawab satu kali");

    InstanceLock::call(dir.path()).unwrap();
    drop(first);
    let next = InstanceLock::acquire(dir.path()).unwrap().unwrap();
    assert!(!next.was_called(), "permintaan untuk proses yang sudah berhenti tidak berlaku lagi");
}

const SIGNED_UP: [(&str, &str); 2] =
    [("COSMUS_DEV_SSO_ISSUER", "http://localhost:8000"), ("COSMUS_DEV_SSO_CLIENT_ID", "abc")];

#[test]
fn the_context_limit_stays_in_its_range() {
    let with = |value: &str| {
        let context = [("COSMUS_MAX_CONTEXT_TOKENS", value)];
        dev(&[&SIGNED_UP[..], &context].concat()).map(|settings| settings.max_context)
    };
    assert_eq!(with("").unwrap(), 8_192);
    assert_eq!((with("256").unwrap(), with("32768").unwrap()), (256, 32_768));
    for wrong in ["0", "255", "32769", "banyak", "-1"] {
        assert!(matches!(with(wrong), Err(SettingsError::Invalid("COSMUS_MAX_CONTEXT_TOKENS"))), "{wrong}");
    }
}

/// Jawaban simulator hanya contoh, jadi tugas tidak boleh memakainya tanpa diminta. Tanpa permintaan itu, tugas
/// menunggu model sungguhan.
#[test]
fn the_simulator_only_answers_when_it_is_asked_for() {
    let with = |value: &str| dev(&[&SIGNED_UP[..], &[("COSMUS_DEV_SIMULATOR", value)]].concat());
    assert!(!dev(&SIGNED_UP).unwrap().is_simulated);
    assert!(with("true").unwrap().is_simulated);
    for other in ["", "false", "1", "ya"] {
        assert!(!with(other).unwrap().is_simulated, "{other}");
    }
    let asked = env(&[("COSMUS_DEV_SIMULATOR", "true")]);
    let release = Settings::resolve(Build::Release, EMBEDDED, &asked, Path::new("/data")).unwrap();
    assert!(!release.is_simulated, "build rilis tidak punya simulator");
}

/// Runtime dari folder pilihan tetap harus sama dengan manifest. Di build rilis foldernya tidak bisa dipilih.
#[test]
fn model_folders_can_only_be_moved_in_development() {
    let root = if cfg!(windows) { "C:/lain" } else { "/lain" };
    let (model, runtime) = (format!("{root}/model"), format!("{root}/runtime"));
    let folders =
        [("COSMUS_DEV_MODEL_CACHE_DIR", model.as_str()), ("COSMUS_DEV_RUNTIME_DIR", runtime.as_str())];
    let moved = dev(&[&SIGNED_UP[..], &folders].concat()).unwrap();
    assert_eq!((moved.model_cache, moved.runtime_dir), ((&model).into(), (&runtime).into()));
    let release = Settings::resolve(Build::Release, EMBEDDED, &env(&folders), Path::new("/data")).unwrap();
    assert_eq!(release.model_cache, Path::new("/data/COSMUS/cache"));
    assert!(!release.runtime_dir.starts_with(root));
    for (name, _) in folders {
        assert!(dev(&[&SIGNED_UP[..], &[(name, "relatif/model")]].concat()).is_err(), "{name}");
    }
}
