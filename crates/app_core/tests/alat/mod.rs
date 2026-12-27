//! Satu perangkat dengan layanan aplikasi, ESAS palsu, dan vault dalam memori.
#![allow(dead_code, reason = "tiap berkas tes memakai sebagian")]

pub mod agenda;
#[path = "../../../sso_client/tests/common/mod.rs"]
pub mod common;
pub mod layar;
pub mod lokal;
pub mod mcp;
pub mod suara;
pub mod telegram;

use std::{
    fs,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use agenda::FakeAgenda;
use common::{
    Esas, browse,
    perangkat::{MemoryVault, TestClock},
    sent,
};
use cosmus_ai_gateway::{InferenceGateway, NoModel, Simulator};
use cosmus_app_core::{
    AppError, AppService, Board, DUTIES, DeviceState, EVENTS, NewReview, Source, TaskDraft, Terms, View,
};
use cosmus_domain::{
    SessionState, new_id,
    work::{Decision, TaskStatus, Template},
};
use cosmus_egress::{BotEgress, ConnectorEgress, Limits, ProviderEgress};
use cosmus_platform_bridge::Bundle;
use cosmus_presence::{Proof, Purpose};
use cosmus_storage_sqlite::{Binding, Workspace};
use layar::FakeDesktop;
use lokal::Rig;
use serde_json::{Value, json};
use suara::FakeVoice;

/// Memeriksa catatan kerja di akhir setiap tes. Hanya kata dari kode sumber, ID, dan angka yang boleh ada di sana,
/// apa pun yang terjadi di dalam tesnya.
pub struct OnlyKnownWords(pub PathBuf);

impl Drop for OnlyKnownWords {
    fn drop(&mut self) {
        let Ok(files) = fs::read_dir(self.0.join("log")) else { return };
        if std::thread::panicking() {
            return;
        }
        for file in files {
            let text = fs::read_to_string(file.unwrap().path()).unwrap();
            for line in text.lines() {
                let entry: Value = serde_json::from_str(line).unwrap();
                let entry = entry.as_object().unwrap();
                assert_eq!(entry.len(), 5, "{line}");
                assert!(entry["at"].is_i64() && entry["failed"].is_boolean(), "{line}");
                assert!(EVENTS.contains(&entry["event"].as_str().unwrap()), "{line}");
                let is_code = |code: &str| {
                    DUTIES.contains(&code)
                        || code.bytes().all(|byte| byte == b'_' || byte.is_ascii_uppercase())
                };
                assert!(entry["code"].as_str().is_none_or(is_code), "{line}");
                let is_id = |id: &str| {
                    id.len() == 36 && id.bytes().all(|byte| byte == b'-' || byte.is_ascii_hexdigit())
                };
                assert!(entry["run"].as_str().is_none_or(is_id), "{line}");
            }
        }
    }
}

pub struct Device {
    pub words: OnlyKnownWords,
    pub esas: Arc<Esas>,
    pub dir: tempfile::TempDir,
    pub vault: Arc<MemoryVault>,
    pub clock: Arc<TestClock>,
    pub gateway: Arc<dyn InferenceGateway>,
    /// Alamat provider palsu. Tanpa itu semua provider tertutup.
    pub provider: Option<url::Url>,
    /// Alamat Telegram palsu. Tanpa itu Telegram tertutup.
    pub telegram: Option<url::Url>,
    /// Alamat semua server connector palsu. Tanpa itu connector tertutup.
    pub connector: Option<url::Url>,
    pub rig: Rig,
    pub screen: Arc<FakeDesktop>,
    pub agenda: Arc<FakeAgenda>,
    pub voice: Arc<FakeVoice>,
    /// Kunci publik rilis dan paket yang terpasang. Berlaku sejak [`Device::restart`] berikutnya.
    pub updates: Option<(String, Bundle)>,
    pub app: Arc<AppService>,
}

/// Server palsu yang bisa dihubungi perangkatnya.
#[derive(Default)]
struct Reach {
    provider: Option<url::Url>,
    telegram: Option<url::Url>,
    connector: Option<url::Url>,
}

const CLOUD_LIMITS: Limits =
    Limits { connect: Duration::from_millis(500), total: Duration::from_secs(5), body: 1024 * 1024 };

pub fn tenants(ids: &[&str]) -> Value {
    ids.iter()
        .map(|id| json!({ "id": id, "slug": id, "name": format!("PT {id}"), "app_role": "user", "permissions": ["cosmus.access"] }))
        .collect()
}

impl Device {
    pub async fn new() -> Self {
        Self::with(Arc::new(Simulator::new(Duration::ZERO))).await
    }

    pub async fn with(gateway: Arc<dyn InferenceGateway>) -> Self {
        Self::reaching(Arc::new(Esas::start().await), gateway, Reach::default(), Rig::default())
    }

    pub async fn with_telegram(telegram: url::Url) -> Self {
        let gateway = Arc::new(Simulator::new(Duration::ZERO));
        Self::reaching(
            Arc::new(Esas::start().await),
            gateway,
            Reach { telegram: Some(telegram), ..Reach::default() },
            Rig::default(),
        )
    }

    /// Kelima provider diarahkan ke satu server palsu.
    pub async fn with_provider(provider: url::Url) -> Self {
        let gateway = Arc::new(Simulator::new(Duration::ZERO));
        Self::reaching(
            Arc::new(Esas::start().await),
            gateway,
            Reach { provider: Some(provider), ..Reach::default() },
            Rig::default(),
        )
    }

    /// Telegram dan provider tiruan, dengan model lokal pilihan tesnya.
    pub async fn with_team(
        gateway: Arc<dyn InferenceGateway>,
        telegram: url::Url,
        provider: Option<url::Url>,
    ) -> Self {
        Self::reaching(
            Arc::new(Esas::start().await),
            gateway,
            Reach { provider, telegram: Some(telegram), connector: None },
            Rig::default(),
        )
    }

    /// Semua server connector diarahkan ke satu server palsu, dengan model pilihan tesnya.
    pub async fn with_connector(
        gateway: Arc<dyn InferenceGateway>,
        connector: url::Url,
        provider: Option<url::Url>,
    ) -> Self {
        let reach = Reach { provider, connector: Some(connector), telegram: None };
        Self::reaching(Arc::new(Esas::start().await), gateway, reach, Rig::default())
    }

    /// Tanpa simulator, seperti build rilis.
    pub async fn with_rig(rig: Rig) -> Self {
        Self::reaching(Arc::new(Esas::start().await), Arc::new(NoModel), Reach::default(), rig)
    }

    /// Perangkat kedua yang masih kosong, dengan ESAS yang sama.
    pub fn beside(other: &Self) -> Self {
        Self::reaching(
            other.esas.clone(),
            other.gateway.clone(),
            Reach { provider: other.provider.clone(), ..Reach::default() },
            Rig::default(),
        )
    }

    /// Data di folder yang dipilih tes.
    pub async fn on_folder(folder: PathBuf) -> Self {
        fs::create_dir_all(&folder).unwrap();
        let dir = tempfile::Builder::new().tempdir_in(&folder).unwrap();
        let gateway = Arc::new(Simulator::new(Duration::ZERO));
        Self::placed(dir, Arc::new(Esas::start().await), gateway, Reach::default(), Rig::default())
    }

    fn reaching(esas: Arc<Esas>, gateway: Arc<dyn InferenceGateway>, reach: Reach, rig: Rig) -> Self {
        Self::placed(tempfile::tempdir().unwrap(), esas, gateway, reach, rig)
    }

    fn placed(
        dir: tempfile::TempDir,
        esas: Arc<Esas>,
        gateway: Arc<dyn InferenceGateway>,
        Reach { provider, telegram, connector }: Reach,
        rig: Rig,
    ) -> Self {
        let (vault, clock) = (Arc::default(), Arc::default());
        let app = open_with(&esas, dir.path(), &vault, &clock, &gateway, provider.as_ref(), &rig);
        let screen = Arc::<FakeDesktop>::default();
        let (agenda, voice) = (Arc::<FakeAgenda>::default(), Arc::<FakeVoice>::default());
        let app = app.with_desktop(screen.clone()).with_agenda(agenda.clone()).with_voice(voice.clone());
        let app =
            Arc::new(app.with_bots(bots(telegram.as_ref())).with_services(services(connector.as_ref())));
        let words = OnlyKnownWords(dir.path().to_owned());
        Self {
            words,
            esas,
            dir,
            vault,
            clock,
            gateway,
            provider,
            telegram,
            connector,
            rig,
            screen,
            agenda,
            voice,
            updates: None,
            app,
        }
    }

    pub fn restart(&mut self) {
        self.clock.reboot();
        let provider = self.provider.as_ref();
        let app = open_with(
            &self.esas,
            self.dir.path(),
            &self.vault,
            &self.clock,
            &self.gateway,
            provider,
            &self.rig,
        );
        let app = app.with_desktop(self.screen.clone()).with_agenda(self.agenda.clone());
        let app = app.with_voice(self.voice.clone());
        let (key, bundle) = self.updates.clone().unzip();
        let app = app.with_bots(bots(self.telegram.as_ref())).with_updates(key.as_deref(), bundle);
        self.app = Arc::new(app.with_services(services(self.connector.as_ref())));
    }

    pub async fn sign_in(&self, subject: &str, ids: &[&str]) {
        let attempt = self.app.begin_sign_in().await.unwrap();
        let sent = sent(attempt.url());
        {
            let mut a = self.esas.answers();
            a.claims["nonce"] = json!(sent["nonce"]);
            a.claims["sub"] = json!(subject);
            a.userinfo["sub"] = json!(subject);
            a.userinfo["tenants"] = tenants(ids);
        }
        let issuer = self.esas.issuer();
        let query = [("code", "kode-1"), ("iss", &issuer), ("state", &sent["state"])];
        tokio::join!(browse(&sent["redirect_uri"], &query), self.app.finish_sign_in(attempt)).1.unwrap();
    }

    pub async fn verify_after(&self, ms: i64) -> SessionState {
        let mut left = ms;
        while left > 0 {
            self.clock.step(left.min(20_000));
            self.app.tick(false);
            left -= 20_000;
        }
        self.app.verify().await.unwrap().state
    }

    pub fn unlock(&self) {
        self.app.unlock(Proof::for_test(Purpose::UnlockApp, Duration::ZERO)).unwrap();
    }

    pub fn create(&self, tenant: &str, title: &str) -> String {
        self.app.create_workspace(tenant, title, &new_id()).unwrap()
    }

    pub fn titles(&self) -> Vec<String> {
        self.app.workspaces().unwrap().into_iter().map(|w| w.title).collect()
    }
}

pub fn open(
    esas: &Esas,
    dir: &Path,
    vault: &Arc<MemoryVault>,
    clock: &Arc<TestClock>,
    gateway: &Arc<dyn InferenceGateway>,
) -> Arc<AppService> {
    Arc::new(open_with(esas, dir, vault, clock, gateway, None, &Rig::default()))
}

fn bots(telegram: Option<&url::Url>) -> BotEgress {
    match telegram {
        Some(base) => BotEgress::reaching(base.clone(), false, CLOUD_LIMITS).unwrap(),
        None => BotEgress::new(true).unwrap(),
    }
}

fn services(connector: Option<&url::Url>) -> ConnectorEgress {
    match connector {
        Some(base) => ConnectorEgress::reaching(base.clone(), false, CLOUD_LIMITS).unwrap(),
        None => ConnectorEgress::new(true).unwrap(),
    }
}

fn open_with(
    esas: &Esas,
    dir: &Path,
    vault: &Arc<MemoryVault>,
    clock: &Arc<TestClock>,
    gateway: &Arc<dyn InferenceGateway>,
    provider: Option<&url::Url>,
    rig: &Rig,
) -> AppService {
    let providers = match provider {
        Some(base) => ProviderEgress::reaching(base.clone(), false, CLOUD_LIMITS),
        None => ProviderEgress::new(true, CLOUD_LIMITS),
    };
    let (vault, clock, gateway) = (vault.clone(), clock.clone(), gateway.clone());
    let app = AppService::assemble(
        esas.client(),
        providers.unwrap(),
        dir.to_owned(),
        vault,
        clock,
        gateway,
        rig.parts(dir),
    );
    app.unwrap()
}

/// Waktu berlalu tanpa perangkatnya tidur, sehingga COSMUS tidak terkunci.
pub fn pass(device: &Device, ms: i64) {
    let mut left = ms;
    while left > 0 {
        device.clock.step(left.min(15_000));
        device.app.tick(false);
        left -= 15_000;
    }
}

/// Perangkat dengan satu workspace terbuka dan pemantau yang berjalan seperti di aplikasi.
pub struct Desk {
    pub device: Device,
    pub id: String,
    pub watch: tokio::task::JoinHandle<()>,
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.watch.abort();
    }
}

/// Harga koneksi di tes: US$1 masukan dan US$2 jawaban per satu juta token.
pub const PRICE: cosmus_app_core::cost::Price =
    cosmus_app_core::cost::Price { input: 1_000_000, output: 2_000_000 };

impl Desk {
    pub async fn with(gateway: Arc<dyn InferenceGateway>) -> Self {
        Self::on(Device::with(gateway).await).await
    }

    pub async fn on(device: Device) -> Self {
        device.sign_in("akun-1", &["t-1"]).await;
        let id = device.create("t-1", "Studio");
        device.app.open_workspace(&id).unwrap();
        let watch = watch(&device);
        Self { device, id, watch }
    }

    pub fn restart(&mut self) {
        self.watch.abort();
        self.device.restart();
        self.device.unlock();
        self.device.app.open_workspace(&self.id).unwrap();
        self.watch = watch(&self.device);
    }

    /// Seperti [`Desk::restart`], tanpa ada yang membuka kunci atau memilih ruang kerjanya.
    #[allow(dead_code, reason = "hanya dipakai sebagian tes")]
    pub fn restart_unattended(&mut self) {
        self.watch.abort();
        self.device.restart();
        self.watch = watch(&self.device);
    }

    pub fn board(&self) -> Arc<Board> {
        self.device.app.opened().unwrap().unwrap().board
    }

    pub fn look(&self, change: impl FnOnce(&mut View)) -> Arc<Board> {
        let mut view = self.board().view.clone();
        change(&mut view);
        self.device.app.look(view).unwrap();
        self.board()
    }

    pub async fn until(&self, done: impl Fn(&Board) -> bool) -> Arc<Board> {
        for _ in 0..2_000 {
            let board = self.board();
            if done(&board) {
                return board;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        panic!("tidak pernah tercapai: {:?}", self.board());
    }

    pub fn project(&self) -> String {
        self.device.app.create_project("Kampanye", &new_id()).unwrap()
    }

    pub fn task(&self, template: Template, instructions: &str, waits_for: &[String]) -> String {
        let agent = self.device.app.opened().unwrap().unwrap().office.agents[0].id.clone();
        let project = self.board().view.project_id.clone().unwrap();
        let draft = TaskDraft {
            title: "Tugas",
            instructions,
            agent_id: Some(&agent),
            template,
            waits_for,
            terms: Terms::default(),
        };
        self.device.app.create_task(&project, &draft, &new_id()).unwrap()
    }

    pub fn start(&self, id: &str, sources: &[Source]) -> Result<String, AppError> {
        self.device.app.start_task(id, self.version(id), None, sources, &new_id())
    }

    pub fn version(&self, id: &str) -> i64 {
        self.board().tasks.iter().find(|task| task.id == id).unwrap().version
    }

    pub fn status(&self, id: &str) -> TaskStatus {
        self.board().tasks.iter().find(|task| task.id == id).unwrap().status
    }

    pub fn review(&self, id: &str, run: &str, decision: Decision) -> i64 {
        let review =
            NewReview { run_id: run, expected_version: self.version(id), decision, note: "Catatan." };
        self.device.app.review(&review).unwrap()
    }

    /// Workspace yang sama lewat koneksi kedua, untuk menyiapkan keadaan yang tidak punya tombol.
    pub fn storage(&self) -> Workspace {
        let binding = Binding {
            workspace_id: self.id.clone(),
            issuer: self.device.esas.issuer(),
            tenant_id: "t-1".into(),
        };
        Workspace::open(self.device.dir.path(), &*self.device.vault, &binding).unwrap()
    }

    pub fn become_role(&self, role: &str) {
        let sql = format!(
            "INSERT OR IGNORE INTO workspace_members VALUES ('lain', 'i', 's', 'Budi', 'owner', 1, 0);
             UPDATE workspace_members SET role = '{role}' WHERE principal_id <> 'lain';"
        );
        self.storage().connection().execute_batch(&sql).unwrap();
    }

    pub fn file(&self, name: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.device.dir.path().join(name);
        fs::write(&path, content).unwrap();
        path
    }
}

fn watch(device: &Device) -> tokio::task::JoinHandle<()> {
    watch_with(device, DeviceState::default, || {})
}

pub fn watch_with(
    device: &Device,
    state: impl Fn() -> DeviceState + Send + 'static,
    on_change: impl Fn() + Send + Sync + 'static,
) -> tokio::task::JoinHandle<()> {
    tokio::spawn(device.app.clone().watch(state, on_change))
}

pub fn code<T>(result: Result<T, AppError>) -> &'static str {
    match result {
        Ok(_) => "diizinkan",
        Err(error) => error.code(),
    }
}
