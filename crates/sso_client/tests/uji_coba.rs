#![cfg(feature = "pilot")]

mod common;

use std::sync::{
    Arc, Mutex,
    atomic::{AtomicI64, Ordering::SeqCst},
};

use common::{
    Esas,
    perangkat::{DAY, MemoryVault, T0, TestClock},
};
use cosmus_domain::{SessionState, Tenant};
use cosmus_sso_client::{Entitlement, Need, PilotAccount, Refusal, SessionError, Sessions};
use cosmus_storage_sqlite::Registry;

/// Cukup pendek agar tidak dianggap tidur.
const SECONDS: i64 = 10_000;

/// Lisensi yang berlaku sampai satu waktu.
struct Until(AtomicI64);

impl Entitlement for Until {
    fn check(&self, wall_ms: i64, now_ms: i64) -> Result<(), Refusal> {
        if wall_ms < T0 {
            Err(Refusal::ClockRollback)
        } else if now_ms >= self.0.load(SeqCst) {
            Err(Refusal::Expired)
        } else {
            Ok(())
        }
    }
}

struct Device {
    esas: Esas,
    dir: tempfile::TempDir,
    vault: Arc<MemoryVault>,
    clock: Arc<TestClock>,
    license: Arc<Until>,
    sessions: Sessions,
}

impl Device {
    async fn new() -> Self {
        let (esas, dir) = (Esas::start().await, tempfile::tempdir().unwrap());
        let (vault, clock) = (Arc::<MemoryVault>::default(), Arc::<TestClock>::default());
        let license = Arc::new(Until(AtomicI64::new(T0 + 14 * DAY)));
        let sessions = start(&esas, &dir, &vault, &clock, &license);
        Self { esas, dir, vault, clock, license, sessions }
    }

    fn restart(&mut self) {
        self.clock.reboot();
        self.sessions = start(&self.esas, &self.dir, &self.vault, &self.clock, &self.license);
    }

    fn enter(&self) -> Result<(), SessionError> {
        self.sessions.enter(&PilotAccount {
            participant_id: "UND-7",
            name: "Sitti",
            tenant: Tenant {
                id: "pilot".into(),
                slug: "pilot".into(),
                name: "PT Contoh".into(),
                is_admin: false,
                permissions: Vec::new(),
            },
        })
    }

    fn refusal(&self, need: Need) -> Option<Refusal> {
        self.sessions.authorize(need).err()
    }
}

fn start(
    esas: &Esas,
    dir: &tempfile::TempDir,
    vault: &Arc<MemoryVault>,
    clock: &Arc<TestClock>,
    license: &Arc<Until>,
) -> Sessions {
    let registry = Arc::new(Mutex::new(Registry::open(dir.path(), &**vault).unwrap()));
    let mut sessions = Sessions::start(esas.client(), registry, vault.clone(), clock.clone()).unwrap();
    sessions.entitle(license.clone());
    sessions
}

#[tokio::test]
async fn a_valid_license_opens_the_session_without_asking_the_sso_server() {
    let device = Device::new().await;
    assert_eq!(device.refusal(Need::Local), Some(Refusal::SignedOut));
    device.enter().unwrap();
    assert_eq!(device.sessions.authorize(Need::Fresh).unwrap().principal().name, "Sitti");
    let status = device.sessions.status().unwrap();
    assert_eq!((status.state, status.lock, status.needs_sign_in), (SessionState::Online, None, false));

    // Verifikasi berkala tetap menjaga sesinya segar.
    for _ in 0..10 {
        device.clock.step(20_000);
        device.sessions.tick(false);
    }
    assert_eq!(device.refusal(Need::Fresh), Some(Refusal::NotFresh));
    device.sessions.verify().await.unwrap();
    assert_eq!(device.refusal(Need::Fresh), None);
    assert_eq!(device.vault.tokens(), Vec::<String>::new());
    let asked = device.esas.answers();
    assert_eq!((asked.userinfo_requests, asked.token_requests.len(), asked.revoked.len()), (0, 0, 0));
}

#[tokio::test]
async fn the_moment_a_license_ends_every_permission_is_refused() {
    let device = Device::new().await;
    device.enter().unwrap();
    device.license.0.store(T0 + SECONDS, SeqCst);
    device.clock.step(SECONDS - 1);
    assert_eq!(device.refusal(Need::Local), None);
    device.clock.step(1);
    assert_eq!(device.refusal(Need::Local), Some(Refusal::Expired));
    assert_eq!(device.refusal(Need::Away), Some(Refusal::Expired));
    assert_eq!(device.sessions.status().unwrap().state, SessionState::Expired);

    device.sessions.verify().await.unwrap();
    let status = device.sessions.status().unwrap();
    assert_eq!((status.state, status.reason.as_deref()), (SessionState::Expired, Some("license_ended")));
    assert!(matches!(device.enter(), Err(SessionError::Refused(Refusal::Expired))));

    // Lisensi baru memulai sesi baru, dan data yang lama menunggu orangnya membuktikan diri.
    device.license.0.store(T0 + DAY, SeqCst);
    assert_eq!(device.refusal(Need::Local), Some(Refusal::Expired));
    assert_eq!(device.refusal(Need::Away), Some(Refusal::Expired));
    device.enter().unwrap();
    assert_eq!(device.refusal(Need::Local), Some(Refusal::Locked));
}

#[tokio::test]
async fn a_restart_stays_locked_and_a_clock_turned_back_is_refused() {
    let mut device = Device::new().await;
    device.enter().unwrap();
    device.restart();
    assert_eq!(device.refusal(Need::Local), Some(Refusal::Locked));
    device.clock.step(-2 * DAY);
    device.restart();
    assert_eq!(device.refusal(Need::Local), Some(Refusal::ClockRollback));
    assert_eq!(device.refusal(Need::Away), Some(Refusal::ClockRollback));
    device.sessions.verify().await.unwrap();
    assert_eq!(device.sessions.status().unwrap().reason.as_deref(), Some("clock_rollback"));
}
