//! COSMUS tanpa jendela, dikendalikan lewat stdin. Dipakai `scripts/uji_sso.py` terhadap SSO-AUTH sungguhan dan
//! vault OS sungguhan, tetapi dengan folder data dan nama vault sendiri.

use std::{
    io::{BufRead, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use cosmus_ai_gateway::NoModel;
use cosmus_app_core::{AppError, AppService, Device, LocalParts};
use cosmus_domain::new_id;
use cosmus_egress::{Build, Egress, HubEgress, Issuer, Limits, ProviderEgress};
use cosmus_local_runtime::launch::Guarded;
use cosmus_presence::{Proof, Purpose};
use cosmus_secure_store::{OsVault, Vault, VaultError, Zeroizing};
use cosmus_sso_client::{Options, SsoClient, SystemClock};
use tokio::sync::mpsc;

/// Vault OS yang mencatat nama entrinya, supaya semuanya bisa dihapus setelah uji.
struct Recorded {
    vault: OsVault,
    names: PathBuf,
}

impl Recorded {
    fn names(&self) -> Vec<String> {
        std::fs::read_to_string(&self.names).unwrap_or_default().lines().map(str::to_owned).collect()
    }

    /// Menghapus semua entri uji dan mengembalikan jumlah yang masih tersisa.
    fn clean(&self) -> usize {
        let names = self.names();
        for name in &names {
            let _ = self.vault.delete(name);
        }
        names.iter().filter(|name| !matches!(self.vault.read(name), Ok(None))).count()
    }

    fn remember(&self, name: &str) -> std::io::Result<()> {
        if !self.names().iter().any(|known| known == name) {
            let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&self.names)?;
            writeln!(file, "{name}")?;
        }
        Ok(())
    }
}

impl Vault for Recorded {
    fn read(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        self.vault.read(name)
    }
    fn write(&self, name: &str, secret: &[u8]) -> Result<(), VaultError> {
        self.remember(name).map_err(|_| VaultError::Unavailable)?;
        self.vault.write(name, secret)
    }
    fn delete(&self, name: &str) -> Result<(), VaultError> {
        self.vault.delete(name)
    }
}

fn say(line: &str) {
    println!("{line}");
    std::io::stdout().flush().expect("stdout tertutup");
}

fn result<T: std::fmt::Display>(result: Result<T, AppError>) -> String {
    match result {
        Ok(value) => format!("ok {value}"),
        Err(error) => format!("gagal {} ({error})", error.code()),
    }
}

fn describe(app: &AppService) -> String {
    let Ok(status) = app.status() else { return "tidak terbaca".into() };
    let opened = app.opened().ok().flatten().map_or("-".to_owned(), |workspace| workspace.title);
    let reason = status.reason.as_deref().unwrap_or("-");
    format!("{} alasan={reason} kunci={:?} terbuka={opened}", status.state.as_str(), status.lock)
}

#[tokio::main(flavor = "multi_thread", worker_threads = 2)]
async fn main() {
    let setting = |name: &str| std::env::var(name).unwrap_or_else(|_| panic!("{name} belum diisi"));
    let dir = PathBuf::from(setting("COSMUS_DEV_DATA_DIR"));
    let issuer = Issuer::parse(&setting("COSMUS_DEV_SSO_ISSUER"), Build::Development).expect("issuer sah");
    let egress = Egress::new(issuer, false, Limits::default()).expect("klien jaringan");
    let sso = SsoClient::new(egress, setting("COSMUS_DEV_SSO_CLIENT_ID"), Options::default());
    let vault_name: &'static str =
        format!("COSMUS uji SSO {}", dir.file_name().expect("nama folder").to_string_lossy()).leak();
    let vault = Arc::new(Recorded { vault: OsVault::new(vault_name), names: names_beside(&dir) });
    if std::env::args().nth(1).as_deref() == Some("bersihkan") {
        return say(&format!("sisa vault: {}", vault.clean()));
    }
    let clock = Arc::new(SystemClock::default());
    // Alat ini hanya menguji SSO, jadi semua provider ditutup.
    let providers = ProviderEgress::new(true, Limits::default()).expect("klien provider");
    let local = LocalParts {
        launcher: Arc::new(Guarded::new(PathBuf::new())),
        runtime: PathBuf::new(),
        cache: dir.join("cache"),
        device: Arc::new(|_| Device::default()),
        hub: HubEgress::new(true).expect("klien unduhan"),
        catalog: &[],
        max_context: 8_192,
        load_time: Duration::from_secs(1),
    };
    let app = AppService::assemble(sso, providers, dir, vault, clock, Arc::new(NoModel), local);
    let app = Arc::new(app.expect("layanan aplikasi"));

    let (started, last) = (Instant::now(), Mutex::new(String::new()));
    let watched = app.clone();
    tokio::spawn(async move {
        let reader = watched.clone();
        let on_change = move || {
            let now = describe(&reader);
            let mut last = last.lock().unwrap();
            if *last != now {
                say(&format!("peristiwa {:.1} {now}", started.elapsed().as_secs_f32()));
                *last = now;
            }
        };
        watched.watch(cosmus_app_core::DeviceState::default, on_change).await;
    });

    let (send, mut lines) = mpsc::unbounded_channel();
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if send.send(line).is_err() {
                return;
            }
        }
    });
    while let Some(line) = lines.recv().await {
        let mut words = line.splitn(3, ' ').chain(["", ""]);
        let mut next = || words.next().unwrap_or_default();
        let (command, first, rest) = (next(), next(), next());
        let answer = match command {
            "masuk" => match app.begin_sign_in().await {
                Ok(attempt) => {
                    say(&format!("alamat {}", attempt.url()));
                    let limit = Duration::from_secs(20);
                    match tokio::time::timeout(limit, app.finish_sign_in(attempt)).await {
                        Ok(done) => result(done.map(|()| describe(&app))),
                        Err(_) => "gagal waktu habis".into(),
                    }
                }
                Err(error) => result::<String>(Err(error)),
            },
            "buka-kunci" => {
                let proof = Proof::for_test(Purpose::UnlockApp, Duration::ZERO);
                result(app.unlock(proof).map(|()| describe(&app)))
            }
            "keadaan" => format!("ok {}", describe(&app)),
            "organisasi" => result(app.tenants().map(|all| {
                let each = all.into_iter().map(|tenant| format!("{}={}", tenant.slug, tenant.id));
                each.collect::<Vec<_>>().join(" ")
            })),
            "daftar" => result(app.workspaces().map(|all| {
                let each = all.into_iter().map(|w| format!("[{} akses={}]", w.title, w.has_access));
                each.collect::<Vec<_>>().join(" ")
            })),
            "buat" => result(app.create_workspace(first, rest, &new_id())),
            "buka" => result(app.open_workspace(first).map(|workspace| workspace.role)),
            "keluar" => result(app.sign_out().await.map(|revocation| format!("{revocation:?}"))),
            _ => "gagal perintah tidak dikenal".into(),
        };
        say(&answer);
    }
}

/// Di luar folder data, sehingga pemindaian teks di folder itu tidak ikut membacanya.
fn names_beside(dir: &Path) -> PathBuf {
    dir.with_extension("vault")
}
