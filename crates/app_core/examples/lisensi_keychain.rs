//! Bukti di Keychain sungguhan: lisensi 12 detik dipasang, habis saat aplikasi tertutup, lalu terhapus saat dibuka.
//!
//! `cargo run -p cosmus-app-core --features pilot --example lisensi_keychain`. Memakai nama layanan sendiri dan
//! membersihkannya lagi, jadi tidak menyentuh data COSMUS.

#[cfg(all(feature = "pilot", target_os = "macos"))]
#[tokio::main]
async fn main() {
    macos::prove().await;
}

#[cfg(not(all(feature = "pilot", target_os = "macos")))]
fn main() {
    eprintln!("Hanya untuk macOS, dengan --features pilot.");
}

#[cfg(all(feature = "pilot", target_os = "macos"))]
mod macos {
    use std::{path::Path, process::Command, sync::Arc, time::Duration};

    use cosmus_ai_gateway::NoModel;
    use cosmus_app_core::{
        AppService, LocalParts, Settings,
        pilot::{Consented, Legal, PilotConfig},
    };
    use cosmus_egress::{Build, Egress, Limits, ProviderEgress};
    use cosmus_pilot::{Claims, SCOPE, SigningKey, hex_digest};
    use cosmus_secure_store::{OsVault, Vault};
    use cosmus_sso_client::{Clock, Options, SsoClient, SystemClock};

    const SERVICE: &str = "COSMUS Uji Lisensi";
    const LIFE_MS: i64 = 12_000;

    pub async fn prove() {
        let dir = std::env::temp_dir().join(format!("cosmus-uji-lisensi-{}", std::process::id()));
        let key = SigningKey::generate().expect("sumber acak");
        let legal = Legal { version: "uji", effective: "hari ini", terms: "# Uji", privacy: "# Uji" };
        let config = PilotConfig { issuer: Some(key.public()), legal: Some(legal), ..PilotConfig::default() };

        println!("sebelum aktivasi : {}", in_keychain());
        {
            let app = start(&dir, &config);
            app.save_participant("UND-UJI", "Peserta Uji", "", "").expect("identitas tersimpan");
            let shown = app.pilot_config().expect("ada").documents().expect("lengkap");
            let id = app.decide_terms(Consented::Accepted, &shown).expect("bukti tersimpan");
            let now = SystemClock::default().wall_ms();
            let claims = Claims {
                id: "LIC-UJI".into(),
                participant_id: "UND-UJI".into(),
                evidence_sha256: hex_digest(&app.evidence_pdf(&id).expect("ada PDF")),
                evidence_id: id,
                scope: SCOPE.into(),
                starts_at_ms: now,
                expires_at_ms: now + LIFE_MS,
                issued_at_ms: now,
                installation_id: None,
                reference: None,
            };
            app.activate_license(&key.issue(&claims)).expect("lisensi diterima");
            println!("sesudah aktivasi : {} | tahap {:?}", in_keychain(), stage(&app));
            println!("ruang kerja      : terbuka = {}", app.opened().is_ok_and(|open| open.is_some()));
        }
        println!("aplikasi ditutup : {}", in_keychain());
        tokio::time::sleep(Duration::from_millis(LIFE_MS.unsigned_abs() + 500)).await;
        println!("masa aktif habis : {} (belum dibuka lagi)", in_keychain());
        {
            let app = start(&dir, &config);
            println!("sesudah startup  : {} | tahap {:?}", in_keychain(), stage(&app));
            println!(
                "akses            : {}",
                app.workspaces().map_or_else(|error| error.code(), |_| "TERBUKA")
            );
            let status = app.pilot_status().expect("terbaca");
            let license = status.license.expect("tercatat");
            println!(
                "catatan          : {} berakhir = {:?}, terhapus = {}",
                license.id,
                license.ended.map(|end| end.0),
                license.erased_at_ms.is_some()
            );
        }
        clean(&dir);
        println!("dibersihkan      : {}", in_keychain());
    }

    fn stage(app: &AppService) -> cosmus_app_core::pilot::Stage {
        app.pilot_status().expect("terbaca").stage
    }

    fn start(dir: &Path, config: &PilotConfig) -> AppService {
        let mut settings =
            Settings::resolve_pilot(Build::Development, &Default::default(), dir).expect("profil sah");
        settings.data_dir = dir.to_owned();
        settings.model_cache = dir.join("cache");
        let limits = Limits::default();
        let egress = Egress::new(settings.issuer.clone(), true, limits).expect("sah");
        AppService::assemble(
            SsoClient::new(
                egress,
                settings.client_id.clone(),
                Options { ports: Vec::new(), ..Options::default() },
            ),
            ProviderEgress::new(true, limits).expect("sah"),
            dir.to_owned(),
            Arc::new(OsVault::new(SERVICE)),
            Arc::new(SystemClock::default()),
            Arc::new(NoModel),
            LocalParts::of(&settings).expect("sah"),
        )
        .and_then(|app| app.with_pilot(config.clone()))
        .expect("aplikasi terbuka")
    }

    /// Ditanyakan lewat program `security` milik macOS, bukan lewat COSMUS.
    #[allow(clippy::disallowed_types, reason = "saksi dari luar COSMUS")]
    fn in_keychain() -> &'static str {
        let asked = Command::new("/usr/bin/security")
            .args(["find-generic-password", "-s", SERVICE, "-a", "pilot/lisensi"])
            .output()
            .expect("security tersedia");
        if asked.status.success() { "ADA di Keychain" } else { "tidak ada di Keychain" }
    }

    fn clean(dir: &Path) {
        let vault = OsVault::new(SERVICE);
        let mut names: Vec<String> =
            ["registry", "pilot", "pilot/lisensi", "pilot/penanda", "anchor/registry"]
                .map(str::to_owned)
                .into();
        for entry in std::fs::read_dir(dir.join("workspaces")).into_iter().flatten().flatten() {
            let id = entry.file_name().to_string_lossy().into_owned();
            names.extend([format!("workspace/{id}"), format!("anchor/{id}")]);
        }
        for name in names {
            let _ = vault.delete(&name);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
