//! Pekerjaan latar selama aplikasi hidup. Tiap bagian punya task sendiri dan dimulai lagi bila gagal, sehingga satu yang
//! macet atau rusak tidak menghentikan kunci otomatis, antrean, atau yang lain.

use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    pin::pin,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    task::Poll,
    time::Duration,
};

use cosmus_storage_sqlite::{StoreError, Workspace, prune_copies};
use tokio::{
    sync::Notify,
    task::{JoinSet, spawn_blocking},
    time::{sleep, timeout},
};

use crate::{AppService, monitor::Beat, worker::Lane};

const HEARTBEAT: Duration = Duration::from_secs(1);
const KEEP_EVERY: Duration = Duration::from_secs(5);
/// Pemeriksaan cadangan otomatis. Yang dibuat tetap paling banyak satu sehari.
const COPY_EVERY: Duration = Duration::from_secs(600);
const LONGEST_REST: u64 = 60;

/// Semua bagian yang kegagalannya dicatat.
pub const DUTIES: &[&str] = &[
    "lock",
    "screen",
    "verify",
    "local",
    "cloud",
    "transfer",
    "model_check",
    "automation",
    "schedule",
    "inbox",
    "telegram_in",
    "telegram_out",
    "model_release",
    "continuity",
    "copy",
    "monitor",
    "reader",
    "vigil",
    "guests",
];

pub(crate) type Changed = Arc<dyn Fn() + Send + Sync>;

/// Keadaan perangkat yang menentukan kunci otomatis.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct DeviceState {
    pub is_locked: bool,
    /// Lama sejak input terakhir di aplikasi mana pun. `None` bila tidak diketahui, sehingga hanya input di jendela
    /// COSMUS yang dihitung.
    pub idle: Option<Duration>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Duty {
    Verify,
    Local,
    /// Dua jalur, sesuai `COSMUS_MAX_CLOUD_RUNS` di docs/02.
    Cloud,
    CloudToo,
    Move,
    Check,
    Drive,
    Schedule,
    Capture,
    Listen,
    Relay,
    Release,
    Keep,
    Copy,
    Measure,
    Read,
    Look,
    /// Pintu untuk agen coding.
    Door,
    /// Sesi yang diminta agen coding.
    Host,
}

impl Duty {
    const ALL: [Self; 19] = [
        Self::Verify,
        Self::Local,
        Self::Cloud,
        Self::CloudToo,
        Self::Move,
        Self::Check,
        Self::Drive,
        Self::Schedule,
        Self::Capture,
        Self::Listen,
        Self::Relay,
        Self::Release,
        Self::Keep,
        Self::Copy,
        Self::Measure,
        Self::Read,
        Self::Look,
        Self::Door,
        Self::Host,
    ];

    /// Nama di catatan kerja dan di Pengaturan.
    const fn name(self) -> &'static str {
        match self {
            Self::Verify => "verify",
            Self::Local => "local",
            Self::Cloud | Self::CloudToo => "cloud",
            Self::Move => "transfer",
            Self::Check => "model_check",
            Self::Drive => "automation",
            Self::Schedule => "schedule",
            Self::Capture => "inbox",
            Self::Listen => "telegram_in",
            Self::Relay => "telegram_out",
            Self::Release => "model_release",
            Self::Keep => "continuity",
            Self::Copy => "copy",
            Self::Measure => "monitor",
            Self::Read => "reader",
            Self::Look => "vigil",
            Self::Door | Self::Host => "guests",
        }
    }

    const fn longest_rest(self) -> Duration {
        match self {
            Self::Keep => KEEP_EVERY,
            Self::Copy => COPY_EVERY,
            _ => HEARTBEAT,
        }
    }

    /// Menulis ke workspace, jadi menunggu selama disknya penuh.
    const fn needs_room(self) -> bool {
        matches!(
            self,
            Self::Local
                | Self::Cloud
                | Self::CloudToo
                | Self::Drive
                | Self::Schedule
                | Self::Capture
                | Self::Listen
                | Self::Relay
                | Self::Copy
                | Self::Look
                | Self::Host
        )
    }
}

/// Menunggu `work`, dan mengembalikan `None` bila programnya gagal di tengahnya.
pub(crate) async fn caught<T>(work: impl Future<Output = T>) -> Option<T> {
    let mut work = pin!(work);
    std::future::poll_fn(|cx| match catch_unwind(AssertUnwindSafe(|| work.as_mut().poll(cx))) {
        Ok(Poll::Ready(done)) => Poll::Ready(Some(done)),
        Ok(Poll::Pending) => Poll::Pending,
        Err(_) => Poll::Ready(None),
    })
    .await
}

/// Berhenti saat dilepas, bersama pekerjaan yang memakainya.
struct Heart(Arc<AtomicBool>);

impl Drop for Heart {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

impl AppService {
    /// Menjalankan semua pekerjaan latar sampai future ini dilepas.
    pub async fn watch(
        self: Arc<Self>,
        device: impl Fn() -> DeviceState + Send + 'static,
        on_change: impl Fn() + Send + Sync + 'static,
    ) {
        let app = self.clone();
        // Layar yang gagal menerima perubahan tidak boleh ikut menghentikan pekerjaannya.
        let on_change: Changed = Arc::new(move || {
            if catch_unwind(AssertUnwindSafe(&on_change)).is_err() {
                app.journal.crash(app.now_ms(), "screen");
            }
        });
        let _heart = self.clone().start_locking(device, on_change.clone());
        let mut duties = JoinSet::new();
        for duty in Duty::ALL {
            duties.spawn(self.clone().serve(duty, on_change.clone()));
        }
        while duties.join_next().await.is_some() {}
    }

    /// Kunci otomatis berjalan di thread OS sendiri. Pekerjaan lain yang memblokir tidak pernah menundanya.
    fn start_locking(
        self: Arc<Self>,
        device: impl Fn() -> DeviceState + Send + 'static,
        on_change: Changed,
    ) -> Heart {
        let stop = Arc::new(AtomicBool::new(false));
        let (heart, keeper) = (Heart(stop.clone()), self.clone());
        let locking = move || {
            while !stop.load(Ordering::Acquire) {
                // Pertanyaan ke OS yang gagal dianggap terkunci.
                let state = catch_unwind(AssertUnwindSafe(&device))
                    .unwrap_or(DeviceState { is_locked: true, idle: None });
                let look = || {
                    if let Some(idle) = state.idle {
                        self.sessions.used_elsewhere(idle);
                    }
                    self.tick(state.is_locked);
                };
                let beat = if catch_unwind(AssertUnwindSafe(look)).is_err() {
                    self.journal.crash(self.now_ms(), "lock");
                    Beat::Restarting
                } else {
                    Beat::Resting(HEARTBEAT.as_millis() as i64)
                };
                self.monitor.beat("lock", 0, beat, self.now_ms());
                on_change();
                std::thread::sleep(HEARTBEAT);
            }
        };
        let started = std::thread::Builder::new().name("cosmus-kunci".into()).spawn(locking);
        // Tanpa penjaga kunci, aplikasinya terkunci sejak awal.
        if started.is_err() {
            keeper.lock();
        }
        heart
    }

    async fn serve(self: Arc<Self>, duty: Duty, on_change: Changed) {
        let mut crashes = 0_u32;
        let beat = |beat| self.monitor.beat(duty.name(), duty as u8, beat, self.now_ms());
        loop {
            if duty.needs_room() && self.is_frozen() {
                beat(Beat::Paused);
                sleep(HEARTBEAT).await;
                continue;
            }
            beat(Beat::Working);
            match caught(self.turn(duty, &on_change)).await {
                Some(did_work) => {
                    crashes = 0;
                    if did_work {
                        on_change();
                    } else {
                        beat(Beat::Resting(duty.longest_rest().as_millis() as i64));
                        self.rest(duty).await;
                    }
                }
                None => {
                    crashes += 1;
                    beat(Beat::Restarting);
                    self.journal.crash(self.now_ms(), duty.name());
                    if duty == Duty::Drive {
                        self.leave_flows_to_people();
                    }
                    on_change();
                    sleep(Duration::from_secs((1 << crashes.min(6)).min(LONGEST_REST))).await;
                }
            }
        }
    }

    /// Satu putaran. `true` bila ada yang dikerjakan, sehingga putaran berikutnya langsung dimulai.
    async fn turn(self: &Arc<Self>, duty: Duty, changed: &Changed) -> bool {
        let on_change = &**changed;
        match duty {
            Duty::Verify => {
                let is_due = self.sessions.is_verification_due();
                if is_due {
                    let _ = self.verify().await;
                    on_change();
                }
                false
            }
            Duty::Local => self.work_once(Lane::Local, on_change).await,
            Duty::Cloud | Duty::CloudToo => self.work_once(Lane::Cloud, on_change).await,
            Duty::Move => self.move_once(on_change).await,
            Duty::Check => self.check_once(on_change).await,
            Duty::Drive => self.drive_once(on_change).await,
            Duty::Schedule => self.start_what_is_due(),
            Duty::Capture => {
                if self.capture_once().await {
                    on_change();
                }
                false
            }
            Duty::Listen => self.listen_once(on_change).await,
            Duty::Relay => self.relay_once().await,
            Duty::Release => {
                self.tend_model().await;
                false
            }
            Duty::Keep => {
                if self.save_leftovers() | self.thaw() {
                    on_change();
                }
                self.keep_anchors().await;
                false
            }
            Duty::Copy => {
                if self.keep_copy().await {
                    on_change();
                }
                false
            }
            Duty::Read => {
                self.tend_reader(on_change).await;
                false
            }
            Duty::Look => self.look_once(on_change).await,
            Duty::Door => {
                let rest = Beat::Resting(HEARTBEAT.as_millis() as i64);
                let beat = || self.monitor.beat(duty.name(), duty as u8, rest, self.now_ms());
                #[cfg(unix)]
                self.keep_door(changed, beat).await;
                #[cfg(not(unix))]
                beat();
                false
            }
            Duty::Host => self.work_once(Lane::Guest, on_change).await,
            Duty::Measure => {
                if self.monitor.sample(self.now_ms()) {
                    on_change();
                }
                false
            }
        }
    }

    async fn rest(&self, duty: Duty) {
        let wake: Option<&Notify> = match duty {
            Duty::Local => Some(&self.wake),
            Duty::Cloud | Duty::CloudToo => Some(&self.wake_cloud),
            Duty::Move => Some(&self.wake_models),
            Duty::Check => Some(&self.wake_checks),
            Duty::Drive => Some(&self.wake_flow),
            Duty::Listen => Some(&self.wake_bot),
            Duty::Relay => Some(&self.wake_outbox),
            Duty::Copy => Some(&self.wake_copy),
            Duty::Host => Some(&self.wake_guest),
            Duty::Verify
            | Duty::Schedule
            | Duty::Capture
            | Duty::Release
            | Duty::Keep
            | Duty::Measure
            | Duty::Read
            | Duty::Look
            | Duty::Door => None,
        };
        let most = duty.longest_rest();
        match wake {
            Some(wake) => drop(timeout(most, wake.notified()).await),
            None => sleep(most).await,
        }
    }

    /// Langkah yang sedang berjalan saat pelaksananya gagal mungkin sudah berefek, jadi orang yang memastikannya.
    fn leave_flows_to_people(&self) {
        let now_ms = self.now_ms();
        if let Some(open) = self.open().as_mut() {
            let _ = open.workspace.recover_flows(open.epoch, now_ms);
            let _ = self.refresh(open);
        }
    }

    /// Menyimpan penanda sambungan yang baru ke vault. Penulisannya tidak menahan apa pun selain yang satu ini.
    pub async fn keep_anchors(&self) {
        let round = self.anchors.load(Ordering::Acquire);
        let mut heads = Vec::new();
        {
            let registry = self.registry();
            if registry.is_continuous()
                && let Ok(head) = registry.head()
            {
                heads.push(("registry".to_owned(), head));
            }
        }
        if let Some(open) = &*self.open()
            && let Ok(head) = open.workspace.head()
        {
            heads.push((open.info.id.clone(), head));
        }
        let (vault, restoring, anchors) = (self.vault.clone(), self.restoring.clone(), self.anchors.clone());
        let mut known = std::mem::take(&mut *self.anchored());
        let stored = spawn_blocking(move || {
            let _one = restoring.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // Pemulihan yang selesai sesudah barisnya dibaca sudah menulis penanda yang lebih benar.
            if anchors.load(Ordering::Acquire) != round {
                return (known, true);
            }
            let mut is_whole = true;
            for (id, head) in heads {
                if known.get(&id) != Some(&head) {
                    if head.store(&*vault, &id).is_ok() {
                        known.insert(id, head);
                    } else {
                        is_whole = false;
                    }
                }
            }
            (known, is_whole)
        });
        if let Ok((known, is_whole)) = stored.await {
            *self.anchored() = known;
            if !is_whole {
                self.journal.failure(self.now_ms(), "anchor.failed", "VAULT_UNAVAILABLE");
            }
        }
    }

    /// Cadangan otomatis untuk ruang kerja yang terbuka, paling banyak satu sehari. `true` bila daftarnya berubah.
    pub async fn keep_copy(&self) -> bool {
        let opened = {
            let open = self.open();
            open.as_ref().map(|open| open.info.id.clone())
        };
        let Some(id) = opened else { return false };
        let account = self.sessions.status().ok().and_then(|status| status.account);
        let Some(account) = account else { return false };
        let Ok(binding) = self.registry().workspace_binding(&account.id, &id) else { return false };
        let (data_dir, vault, now_ms) = (self.data_dir.clone(), self.vault.clone(), self.now_ms());
        let restoring = self.restoring.clone();
        let made = spawn_blocking(move || -> Result<bool, StoreError> {
            let _one = restoring.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
            // Koneksi sendiri, supaya layar dan pekerja tidak menunggu.
            let workspace = Workspace::open(&data_dir, &*vault, &binding)?;
            // Yang sudah lewat masa simpannya tidak ikut disalin.
            workspace.purge_seen_text(now_ms)?;
            workspace.purge_films(now_ms)?;
            workspace.purge_records(now_ms)?;
            let is_new = workspace.keep_copy(&data_dir, now_ms)?;
            Ok(is_new | (prune_copies(&data_dir, &*vault, &binding.workspace_id, now_ms)? > 0))
        });
        match made.await {
            Ok(Ok(changed)) => {
                self.copy_failure(None);
                if changed {
                    self.journal.note(self.now_ms(), "copy.made");
                }
                changed
            }
            Ok(Err(error)) => {
                let code = crate::AppError::from(error).code();
                self.journal.failure(self.now_ms(), "copy.failed", code);
                self.copy_failure(Some(code))
            }
            Err(_) => self.copy_failure(Some("STORAGE_UNAVAILABLE")),
        }
    }
}
