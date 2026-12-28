//! COSMUS lengkap dengan ESAS palsu, vault di memori, jam uji, dan OS tiruan.
#![allow(dead_code, reason = "tiap berkas tes memakai sebagian")]

#[path = "../../../app_core/tests/alat/agenda.rs"]
pub mod agenda;
#[path = "../../../app_core/tests/alat/layar.rs"]
pub mod layar;
#[path = "../../../app_core/tests/alat/lokal.rs"]
pub mod lokal;
#[path = "../../../app_core/tests/alat/mcp.rs"]
pub mod mcp;
pub mod rencana;
#[path = "../../../sso_client/tests/common/mod.rs"]
pub mod sso;
#[path = "../../../app_core/tests/alat/suara.rs"]
pub mod suara;
#[path = "../../../app_core/tests/alat/telegram.rs"]
pub mod telegram;
#[cfg(feature = "pilot")]
pub mod uji_coba;
pub mod window;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
    },
    time::{Duration, Instant},
};

use agenda::FakeAgenda;
use cosmus_ai_gateway::{InferenceGateway, NoModel, Simulator};
use cosmus_app_core::{AppService, GuidePart, Offered};
use cosmus_desktop::{About, FarStop, Services, System};
use cosmus_egress::{BotEgress, ConnectorEgress, Limits, ProviderEgress};
use cosmus_platform_bridge::{Bundle, Permission};
use cosmus_presence::{Act, PresenceError, Proof, Reason};
use layar::FakeDesktop;
use lokal::Rig;
use serde_json::{Value, json};
use sso::{
    Answers, Esas, browse,
    perangkat::{MemoryVault, TestClock},
    sent,
};
use suara::FakeVoice;
use tokio::runtime::Runtime;
use url::Url;

pub struct FakeOs {
    pub can_confirm: AtomicBool,
    pub refuses: AtomicBool,
    pub is_locked: AtomicBool,
    pub idle: Mutex<Option<Duration>>,
    pub reduces_motion: AtomicBool,
    pub is_glass: AtomicBool,
    pub asked: Mutex<Vec<Act>>,
    /// Alamat yang diminta dibuka. Kosong berarti OS menolaknya.
    pub links: Mutex<Vec<String>>,
    pub refuses_links: AtomicBool,
    /// Angka terakhir di ikon aplikasi.
    pub badge: AtomicUsize,
    pub beeps: AtomicUsize,
}

impl Default for FakeOs {
    fn default() -> Self {
        let [refuses, is_locked, reduces_motion, is_glass, refuses_links] = [false; 5].map(AtomicBool::new);
        Self {
            can_confirm: AtomicBool::new(true),
            refuses,
            is_locked,
            idle: Mutex::default(),
            reduces_motion,
            is_glass,
            asked: Mutex::default(),
            links: Mutex::default(),
            refuses_links,
            badge: AtomicUsize::default(),
            beeps: AtomicUsize::default(),
        }
    }
}

impl System for FakeOs {
    fn can_confirm(&self) -> bool {
        self.can_confirm.load(SeqCst)
    }

    fn confirm(&self, act: Act, _: &Reason) -> Result<Proof, PresenceError> {
        self.asked.lock().unwrap().push(act.clone());
        if self.refuses.load(SeqCst) {
            Err(PresenceError::NotConfirmed)
        } else {
            Ok(Proof::for_test(act, Duration::ZERO))
        }
    }

    fn is_locked(&self) -> bool {
        self.is_locked.load(SeqCst)
    }

    fn idle(&self) -> Option<Duration> {
        *self.idle.lock().unwrap()
    }

    fn reduces_motion(&self) -> bool {
        self.reduces_motion.load(SeqCst)
    }

    fn allows_transparency(&self) -> bool {
        self.is_glass.load(SeqCst)
    }

    fn set_badge(&self, count: usize) {
        self.badge.store(count, SeqCst);
    }

    fn beep(&self) {
        self.beeps.fetch_add(1, SeqCst);
    }

    #[cfg(feature = "pilot")]
    fn open_link(&self, address: &str) -> bool {
        let is_open = !self.refuses_links.load(SeqCst);
        if is_open {
            self.links.lock().unwrap().push(address.to_owned());
        }
        is_open
    }
}

/// Berapa kali jendela disembunyikan, bukan ditutup.
pub static PUT_AWAY: AtomicUsize = AtomicUsize::new(0);

/// Semua yang ada di belakang layar.
pub struct Backstage {
    pub esas: Esas,
    pub vault: Arc<MemoryVault>,
    pub clock: Arc<TestClock>,
    pub os: Arc<FakeOs>,
    pub gateway: Arc<dyn InferenceGateway>,
    /// Alamat provider palsu. Tanpa itu semua provider tertutup.
    pub provider: Option<Url>,
    /// Alamat Bot API palsu. Tanpa itu Telegram tertutup.
    pub telegram: Option<Url>,
    /// Alamat semua server connector palsu. Tanpa itu connector tertutup.
    pub connector: Option<Url>,
    /// Kunci dan alamat yang ditemukan di environment.
    pub offered: Option<Offered>,
    /// Runtime, perangkat, dan Hugging Face palsu.
    pub rig: Rig,
    /// Aplikasi lain di perangkat ini. Setiap efeknya tercatat.
    pub screen: Arc<FakeDesktop>,
    /// Kalender dan Pengingat di perangkat ini. Izinnya belum pernah ditanyakan.
    pub agenda: Arc<FakeAgenda>,
    /// Mikrofon dan pembaca suara. Yang terdengar ditulis tesnya.
    pub voice: Arc<FakeVoice>,
    #[cfg(feature = "pilot")]
    pub pilot: cosmus_app_core::pilot::PilotConfig,
    /// Kunci publik rilis dan paket yang terpasang. Berlaku sejak [`Backstage::restart`] berikutnya.
    pub updates: Option<(String, Bundle)>,
    pub app: Arc<AppService>,
    pub runtime: Runtime,
    pub data: PathBuf,
    _dir: tempfile::TempDir,
}

pub fn tenants(names: &[&str]) -> Value {
    let tenant = |name: &&str| json!({ "id": name, "slug": name, "name": format!("PT {name}"), "app_role": "user", "permissions": ["cosmus.access"] });
    names.iter().map(tenant).collect()
}

impl Drop for Backstage {
    /// Jendela uji tidak pernah melepas layanannya, jadi folder socket runtime tiruan dibersihkan di sini.
    fn drop(&mut self) {
        for plan in self.rig.runtime.plans.lock().unwrap().iter() {
            let _ = std::fs::remove_dir_all(plan.socket.parent().unwrap());
        }
    }
}

impl Backstage {
    pub fn new() -> Self {
        Self::in_folder("data")
    }

    pub fn without_server() -> Self {
        Self::with(|runtime| runtime.block_on(Esas::start_closed()), "data")
    }

    /// Dengan model lain, atau tanpa model.
    pub fn with_model(gateway: Arc<dyn InferenceGateway>) -> Self {
        let mut back = Self::new();
        back.gateway = gateway;
        back.restart();
        back
    }

    /// Tanpa simulator, dengan perangkat dan katalog dari `rig`.
    pub fn with_rig(rig: Rig) -> Self {
        let mut back = Self::new();
        (back.gateway, back.rig) = (Arc::new(NoModel), rig);
        back.restart();
        back
    }

    /// Semua provider diarahkan ke satu server palsu.
    pub fn with_provider(provider: Url) -> Self {
        let mut back = Self::new();
        back.provider = Some(provider);
        back.restart();
        back
    }

    pub fn with_telegram(telegram: Url) -> Self {
        let mut back = Self::new();
        back.telegram = Some(telegram);
        back.restart();
        back
    }

    /// Semua server connector diarahkan ke satu server palsu.
    pub fn with_connector(gateway: Arc<dyn InferenceGateway>, connector: Url) -> Self {
        let mut back = Self::new();
        (back.gateway, back.connector) = (gateway, Some(connector));
        back.restart();
        back
    }

    /// Folder datanya bernama `folder`.
    pub fn in_folder(folder: &str) -> Self {
        Self::with(|runtime| runtime.block_on(Esas::start()), folder)
    }

    /// Perangkat yang belum pernah melihat perkenalan sistem, panduan, dan turnya. Yang lain menganggap semuanya sudah
    /// selesai.
    pub fn first_time() -> Self {
        Self::start_with(|runtime| runtime.block_on(Esas::start()), "data")
    }

    /// Perkenalannya sudah dilihat, tetapi panduan dan turnya belum. Belum ada model, dan izin macOS-nya belum ada.
    pub fn unguided(rig: Rig) -> Self {
        let mut back = Self::first_time();
        back.app.intro_was_seen().unwrap();
        (back.gateway, back.rig) = (Arc::new(NoModel), rig);
        back.restart();
        back.grant(Permission::Missing);
        back
    }

    /// Izin Aksesibilitas dan Perekaman Layar milik macOS.
    pub fn grant(&self, permission: Permission) {
        let mut screen = self.screen.screen();
        (screen.permission, screen.input_permission, screen.screen_permission) =
            (permission, permission, permission);
    }

    fn with(esas: impl FnOnce(&Runtime) -> Esas, folder: &str) -> Self {
        let back = Self::start_with(esas, folder);
        back.app.intro_was_seen().unwrap();
        for part in [GuidePart::Setup, GuidePart::Tour] {
            back.app.guide_finished(part).unwrap();
        }
        back
    }

    fn start_with(esas: impl FnOnce(&Runtime) -> Esas, folder: &str) -> Self {
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        let esas = esas(&runtime);
        let (dir, vault, clock) = (tempfile::tempdir().unwrap(), Arc::default(), Arc::default());
        let data = dir.path().join(folder);
        let gateway: Arc<dyn InferenceGateway> = Arc::new(Simulator::new(Duration::ZERO));
        let (rig, screen, agenda) = (Rig::default(), Arc::default(), Arc::default());
        let voice: Arc<FakeVoice> = Arc::default();
        let app = start(&esas, &data, &vault, &clock, &gateway, (None, None, None), &rig, &screen, &agenda);
        let app = app.with_voice(voice.clone());
        #[cfg(feature = "pilot")]
        let app = uji_coba::with(app, uji_coba::config());
        let os = Arc::default();
        Self {
            esas,
            vault,
            clock,
            os,
            gateway,
            provider: None,
            telegram: None,
            connector: None,
            offered: None,
            rig,
            screen,
            agenda,
            voice,
            #[cfg(feature = "pilot")]
            pilot: uji_coba::config(),
            updates: None,
            app: Arc::new(app),
            runtime,
            data,
            _dir: dir,
        }
    }

    /// Aplikasi ditutup lalu dibuka lagi.
    pub fn restart(&mut self) {
        self.clock.reboot();
        let Self {
            esas, data, vault, clock, gateway, provider, telegram, offered, rig, screen, agenda, ..
        } = self;
        let servers = (provider.as_ref(), telegram.as_ref(), offered.as_ref());
        let app = start(esas, data, vault, clock, gateway, servers, rig, screen, agenda);
        let app = match &self.connector {
            Some(base) => {
                app.with_services(ConnectorEgress::reaching(base.clone(), false, CLOUD_LIMITS).unwrap())
            }
            None => app,
        };
        let (key, bundle) = self.updates.clone().unzip();
        let app = app.with_updates(key.as_deref(), bundle).with_voice(self.voice.clone());
        #[cfg(feature = "pilot")]
        let app = uji_coba::with(app, self.pilot.clone());
        self.app = Arc::new(app);
    }

    pub fn services(&self) -> Services {
        Services {
            app: self.app.clone(),
            system: self.os.clone(),
            runtime: self.runtime.handle().clone(),
            about: About { server: self.esas.issuer(), version: "0.0.0-uji", is_development: true },
            far_stop: FarStop::MenuAndShortcut,
            hears_from_afar: true,
            put_away: |_, _| _ = PUT_AWAY.fetch_add(1, SeqCst),
        }
    }

    /// Login lengkap, tanpa menyentuh jendela.
    pub fn sign_in(&self, change: impl FnOnce(&mut Answers)) {
        let attempt = self.runtime.block_on(self.app.begin_sign_in()).unwrap();
        let url = attempt.url().to_string();
        let app = self.app.clone();
        let finishing = self.runtime.spawn(async move { app.finish_sign_in(attempt).await });
        self.finish_in_browser(&url, change);
        self.runtime.block_on(finishing).unwrap().unwrap();
    }

    /// Browser menyelesaikan login di alamat yang dibuka COSMUS.
    pub fn finish_in_browser(&self, url: &str, change: impl FnOnce(&mut Answers)) {
        let sent = sent(&Url::parse(url).unwrap());
        {
            let mut answers = self.esas.answers();
            answers.claims["nonce"] = json!(sent["nonce"]);
            answers.claims["auth_time"] = json!(sso::now());
            change(&mut answers);
        }
        let issuer = self.esas.issuer();
        let query = [("code", "kode-1"), ("iss", issuer.as_str()), ("state", &sent["state"])];
        self.runtime.block_on(browse(&sent["redirect_uri"], &query));
    }

    /// Waktu berjalan sambil aplikasi terus memeriksa jamnya.
    pub fn pass(&self, ms: i64) {
        let mut left = ms;
        while left > 0 {
            self.clock.step(left.min(20_000));
            self.app.tick(false);
            left -= 20_000;
        }
    }
}

const CLOUD_LIMITS: Limits =
    Limits { connect: Duration::from_millis(500), total: Duration::from_secs(5), body: 1024 * 1024 };

#[allow(clippy::too_many_arguments, reason = "satu argumen untuk tiap bagian yang ditiru")]
fn start(
    esas: &Esas,
    data: &Path,
    vault: &Arc<MemoryVault>,
    clock: &Arc<TestClock>,
    gateway: &Arc<dyn InferenceGateway>,
    (provider, telegram, offered): (Option<&Url>, Option<&Url>, Option<&Offered>),
    rig: &Rig,
    screen: &Arc<FakeDesktop>,
    agenda: &Arc<FakeAgenda>,
) -> AppService {
    let providers = match provider {
        Some(base) => ProviderEgress::reaching(base.clone(), false, CLOUD_LIMITS),
        None => ProviderEgress::new(true, CLOUD_LIMITS),
    };
    let bots = match telegram {
        Some(base) => BotEgress::reaching(base.clone(), false, CLOUD_LIMITS),
        None => BotEgress::new(true),
    };
    let local = rig.parts(data);
    let home = data.join("rumah");
    let (data, vault, clock) = (data.to_owned(), vault.clone(), clock.clone());
    let app =
        AppService::assemble(esas.client(), providers.unwrap(), data, vault, clock, gateway.clone(), local);
    let app = app.unwrap().with_desktop(screen.clone()).with_agenda(agenda.clone());
    app.with_bots(bots.unwrap()).with_offered(offered.cloned()).with_home(Some(home))
}

pub const PATIENCE: Duration = Duration::from_secs(60);

/// Menunggu pekerjaan di thread lain, yang tidak diketahui jam uji GPUI.
#[track_caller]
pub fn until(what: &str, mut is_done: impl FnMut() -> bool) {
    let started = Instant::now();
    while !is_done() {
        assert!(started.elapsed() < PATIENCE, "tidak terjadi: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}
