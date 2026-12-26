//! Satu perangkat uji: vault dalam memori, jam yang bisa diatur, dan registry sungguhan.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicBool, AtomicI64, Ordering::SeqCst},
    },
    time::Duration,
};

use cosmus_presence::{Act, Proof, Purpose as Presence};
use cosmus_secure_store::{Vault, VaultError, Zeroizing};
use cosmus_sso_client::{Clock, LoginAttempt, Need, Purpose, SessionError, Sessions, Status};
use cosmus_storage_sqlite::{Registry, StoredSession};
use serde_json::json;

use super::{Answers, Esas, browse, sent};

pub const T0: i64 = 1_800_000_000_000;
pub const MINUTE: i64 = 60_000;
pub const DAY: i64 = 24 * 60 * MINUTE;

/// Titik tempat proses "mati" saat menulis ke vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Death {
    BeforeWrite,
    AfterWrite,
}

#[derive(Default)]
pub struct MemoryVault {
    pub entries: Mutex<HashMap<String, Vec<u8>>>,
    pub down: AtomicBool,
    pub death: Mutex<Option<Death>>,
}

impl MemoryVault {
    pub fn tokens(&self) -> Vec<String> {
        let entries = self.entries.lock().unwrap();
        let tokens = entries.iter().filter(|(name, _)| name.starts_with("session/"));
        tokens.map(|(_, secret)| String::from_utf8(secret.clone()).unwrap()).collect()
    }

    fn up(&self) -> Result<(), VaultError> {
        if self.down.load(SeqCst) { Err(VaultError::Unavailable) } else { Ok(()) }
    }
}

impl Vault for MemoryVault {
    fn read(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, VaultError> {
        self.up()?;
        Ok(self.entries.lock().unwrap().get(name).cloned().map(Zeroizing::new))
    }
    fn write(&self, name: &str, secret: &[u8]) -> Result<(), VaultError> {
        self.up()?;
        let death = *self.death.lock().unwrap();
        assert_ne!(death, Some(Death::BeforeWrite), "proses mati");
        self.entries.lock().unwrap().insert(name.into(), secret.into());
        assert_ne!(death, Some(Death::AfterWrite), "proses mati");
        Ok(())
    }
    fn delete(&self, name: &str) -> Result<(), VaultError> {
        self.up()?;
        self.entries.lock().unwrap().remove(name);
        Ok(())
    }
}

pub struct TestClock {
    wall: AtomicI64,
    monotonic: AtomicI64,
}

impl Default for TestClock {
    fn default() -> Self {
        Self { wall: AtomicI64::new(T0), monotonic: AtomicI64::new(0) }
    }
}

impl TestClock {
    /// Satu langkah yang cukup pendek agar tidak dianggap tidur.
    pub fn step(&self, ms: i64) {
        self.wall.fetch_add(ms, SeqCst);
        self.monotonic.fetch_add(ms, SeqCst);
    }

    /// Jam dinding dimundurkan oleh orang, sedangkan mesinnya terus berjalan.
    pub fn set_back(&self, ms: i64) {
        self.wall.fetch_sub(ms, SeqCst);
    }

    pub fn reboot(&self) {
        self.monotonic.store(0, SeqCst);
    }
}

impl Clock for TestClock {
    fn wall_ms(&self) -> i64 {
        self.wall.load(SeqCst)
    }
    fn monotonic_ms(&self) -> i64 {
        self.monotonic.load(SeqCst)
    }
}

pub struct Device {
    pub esas: Esas,
    pub dir: tempfile::TempDir,
    pub vault: Arc<MemoryVault>,
    pub clock: Arc<TestClock>,
    pub registry: Arc<Mutex<Registry>>,
    pub sessions: Arc<Sessions>,
}

impl Device {
    pub async fn new() -> Self {
        let esas = Esas::start().await;
        let dir = tempfile::tempdir().unwrap();
        let vault = Arc::new(MemoryVault::default());
        let clock = Arc::new(TestClock::default());
        let (registry, sessions) = open(&esas, dir.path(), &vault, &clock);
        Self { esas, dir, vault, clock, registry, sessions }
    }

    pub async fn signed_in() -> Self {
        let device = Self::new().await;
        device.sign_in().await.unwrap();
        device
    }

    /// Aplikasi ditutup atau mati, lalu dibuka lagi. Yang tersisa hanya isi disk dan vault.
    pub fn restart(&mut self) {
        self.clock.reboot();
        *self.vault.death.lock().unwrap() = None;
        (self.registry, self.sessions) = open(&self.esas, self.dir.path(), &self.vault, &self.clock);
    }

    pub async fn sign_in(&self) -> Result<(), SessionError> {
        self.sign_in_after(|_| {}).await
    }

    pub async fn sign_in_as(&self, subject: &'static str) -> Result<(), SessionError> {
        self.sign_in_after(move |a| {
            a.claims["sub"] = json!(subject);
            a.userinfo["sub"] = json!(subject);
        })
        .await
    }

    pub async fn sign_in_after(&self, change: impl FnOnce(&mut Answers)) -> Result<(), SessionError> {
        self.finish_after(Purpose::SignIn, change).await
    }

    /// **Ganti akun**, dengan jawaban ESAS yang bisa diubah.
    pub async fn switch_after(&self, change: impl FnOnce(&mut Answers)) -> Result<(), SessionError> {
        self.finish_after(Purpose::SwitchAccount, change).await
    }

    async fn finish_after(
        &self,
        purpose: Purpose,
        change: impl FnOnce(&mut Answers),
    ) -> Result<(), SessionError> {
        let attempt = self.sessions.sso().begin(purpose).await?;
        let sent = sent(attempt.url());
        {
            let mut answers = self.esas.answers();
            answers.claims["nonce"] = json!(sent["nonce"]);
            change(&mut answers);
        }
        let issuer = self.esas.issuer();
        let query = [("code", "kode-1"), ("iss", &issuer), ("state", &sent["state"])];
        tokio::join!(browse(&sent["redirect_uri"], &query), self.sessions.finish_sign_in(attempt)).1
    }

    /// Login ulang di browser untuk satu tujuan, lalu dipakai oleh `then`.
    pub async fn relogin<T>(
        &self,
        proves: impl Into<Act>,
        change: impl FnOnce(&mut Answers),
        then: impl AsyncFnOnce(LoginAttempt) -> T,
    ) -> T {
        let attempt = self.sessions.begin_relogin(proves).await.unwrap();
        let sent = sent(attempt.url());
        {
            let mut answers = self.esas.answers();
            answers.claims["nonce"] = json!(sent["nonce"]);
            change(&mut answers);
        }
        let issuer = self.esas.issuer();
        let query = [("code", "kode-1"), ("iss", &issuer), ("state", &sent["state"])];
        tokio::join!(browse(&sent["redirect_uri"], &query), then(attempt)).1
    }

    pub async fn unlock_with_login(&self, change: impl FnOnce(&mut Answers)) -> Result<(), SessionError> {
        self.relogin(Presence::UnlockApp, change, async |a| self.sessions.unlock_with_login(a).await).await
    }

    pub fn unlock(&self) {
        self.sessions.unlock(Proof::for_test(Presence::UnlockApp, Duration::ZERO)).unwrap();
    }

    /// Waktu berjalan sambil aplikasi terus memeriksa jamnya, seperti saat perangkat menyala.
    pub fn pass(&self, ms: i64) {
        let mut left = ms;
        while left > 0 {
            let step = left.min(20_000);
            self.clock.step(step);
            self.sessions.tick(false);
            left -= step;
        }
    }

    /// Perangkat tidur. Jam monotonik berhenti seperti di macOS dan Linux.
    pub fn sleep(&self, ms: i64) {
        self.clock.wall.fetch_add(ms, SeqCst);
    }

    pub fn set_wall(&self, wall_ms: i64) {
        self.clock.wall.store(wall_ms, SeqCst);
    }

    pub fn status(&self) -> Status {
        self.sessions.status().unwrap()
    }

    pub fn stored(&self) -> StoredSession {
        self.registry().current_session().unwrap().expect("ada sesi")
    }

    pub fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap()
    }

    /// Kode penolakan, atau `None` bila diizinkan.
    pub fn refused(&self, need: Need) -> Option<&'static str> {
        self.sessions.authorize(need).err().map(|refusal| refusal.code())
    }

    pub fn refreshes(&self) -> usize {
        let requests = &self.esas.answers().token_requests;
        requests.iter().filter(|form| form["grant_type"] == "refresh_token").count()
    }
}

fn open(
    esas: &Esas,
    dir: &std::path::Path,
    vault: &Arc<MemoryVault>,
    clock: &Arc<TestClock>,
) -> (Arc<Mutex<Registry>>, Arc<Sessions>) {
    let registry = Arc::new(Mutex::new(Registry::open(dir, &**vault).unwrap()));
    let sessions = Sessions::start(esas.client(), registry.clone(), vault.clone(), clock.clone()).unwrap();
    (registry, Arc::new(sessions))
}
