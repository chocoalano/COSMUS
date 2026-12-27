//! Model GGUF yang bisa dipakai di perangkat ini dan runtime yang sedang hidup. Paling banyak satu model berada di
//! memori.

use std::{
    fs, iter,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use cosmus_ai_gateway::{
    Answer, Counted, GatewayError, InferenceGateway, Model, Reply, Request, local::LocalServer,
};
use cosmus_domain::{
    model::{Device, Level, Needs, fit, memory_limit},
    work::Template,
};
use cosmus_egress::{EgressError, HubEgress};
use cosmus_local_runtime::{
    catalog::{ENTRIES, Entry},
    guard::{Ending, Plan},
    launch::{Guarded, Launcher, Process, fresh_key, fresh_socket},
    manifest::{BUILD, digest_of},
};
use cosmus_sso_client::Clock;
use cosmus_storage_sqlite::{InstalledModel, Registry, StoreError, prepare_dir};
use tokio::{
    sync::{Mutex as AsyncMutex, MutexGuard as AsyncGuard},
    task::spawn_blocking,
    time::{sleep, timeout},
};

use crate::{LocalModel, Settings};

/// Awalan `model_ref` model lokal. Sesudahnya hash filenya.
const SCHEME: &str = "gguf:";
const SCOPE: &str = "local";
const POLL: Duration = Duration::from_millis(100);
/// Runtime diganti setelah hidup selama ini. Batas waktu CPU-nya sedikit lebih panjang.
const LIFETIME_MS: i64 = 60 * 60 * 1_000;
const CPU_SECONDS_PER_THREAD: u64 = 70 * 60;
/// Cukup untuk membuktikan modelnya bisa menulis.
const PROBE_TOKENS: i64 = 16;
const PROBE_PATIENCE: Duration = Duration::from_secs(120);
/// Penjaga menutup sambungan lebih dulu, baru keluar dengan alasannya.
const REASON_WAIT: Duration = Duration::from_secs(1);

/// Bagian yang menyentuh perangkat dan jaringan. Tes menggantinya.
pub struct LocalParts {
    pub launcher: Arc<dyn Launcher>,
    /// Folder runtime sesuai manifest.
    pub runtime: PathBuf,
    /// Folder bobot model dan unduhan yang belum selesai.
    pub cache: PathBuf,
    pub device: Arc<dyn Fn(&Path) -> Device + Send + Sync>,
    pub hub: HubEgress,
    pub catalog: &'static [Entry],
    /// Konteks terbesar yang dipakai aplikasi.
    pub max_context: u32,
    /// Model yang belum siap selama ini dihentikan.
    pub load_time: Duration,
}

impl LocalParts {
    pub fn of(settings: &Settings) -> Result<Self, EgressError> {
        let program = std::env::current_exe().map_err(|_| EgressError::Setup)?;
        Ok(Self {
            launcher: Arc::new(Guarded::new(program)),
            runtime: settings.runtime_dir.clone(),
            cache: settings.model_cache.clone(),
            device: Arc::new(cosmus_platform_bridge::device),
            hub: HubEgress::new(settings.force_offline)?,
            catalog: ENTRIES,
            max_context: settings.max_context,
            load_time: Duration::from_secs(120),
        })
    }
}

/// Model yang sedang memegang memori.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Resident {
    pub model_id: String,
    pub context: u32,
    /// `false` selama masih dimuat.
    pub is_ready: bool,
}

struct Loaded {
    model_id: String,
    context: u32,
    server: LocalServer,
    process: Box<dyn Process>,
    since_ms: i64,
    used_ms: i64,
}

pub(crate) struct LocalModels {
    pub parts: LocalParts,
    registry: Arc<Mutex<Registry>>,
    clock: Arc<dyn Clock>,
    /// Dipegang selama model bekerja, sehingga uji load tidak menggantinya di tengah jawaban.
    loaded: AsyncMutex<Option<Loaded>>,
    resident: Mutex<Option<Resident>>,
    is_release_wanted: AtomicBool,
}

impl LocalModels {
    pub fn new(
        mut parts: LocalParts,
        registry: Arc<Mutex<Registry>>,
        clock: Arc<dyn Clock>,
    ) -> Result<Self, StoreError> {
        for folder in ["gguf", "transfers"] {
            prepare_dir(&parts.cache.join(folder))?;
        }
        // Sandbox mencocokkan path asli.
        parts.cache = parts.cache.canonicalize()?;
        parts.runtime = parts.runtime.canonicalize().unwrap_or(parts.runtime);
        Ok(Self {
            parts,
            registry,
            clock,
            loaded: AsyncMutex::new(None),
            resident: Mutex::new(None),
            is_release_wanted: AtomicBool::new(false),
        })
    }

    pub fn owns(model_ref: &str) -> bool {
        model_ref.starts_with(SCHEME)
    }

    pub fn device(&self) -> Device {
        (self.parts.device)(&self.parts.cache)
    }

    /// Bobot model bernama hash isinya.
    pub fn blob(&self, sha256: &str) -> PathBuf {
        self.parts.cache.join("gguf").join(sha256)
    }

    pub fn part(&self, transfer_id: &str) -> PathBuf {
        self.parts.cache.join("transfers").join(format!("{transfer_id}.part"))
    }

    pub fn is_present(&self, model: &InstalledModel) -> bool {
        is_whole(&self.blob(&model.sha256), model.size)
    }

    /// Lulus uji load dengan runtime yang sekarang.
    pub fn is_usable(&self, model: &InstalledModel) -> bool {
        let passed =
            |check: &cosmus_storage_sqlite::LoadCheck| check.runtime_build == BUILD && check.result.is_ok();
        self.parts.launcher.is_supported()
            && model.check.as_ref().is_some_and(passed)
            && self.is_present(model)
    }

    /// Apakah AI di perangkat ini bisa dipakai, tanpa memuat modelnya.
    pub fn condition(&self) -> Result<LocalModel, StoreError> {
        if !self.parts.launcher.is_supported() {
            return Ok(LocalModel::Unsupported);
        }
        let models = self.registry().models()?;
        Ok(if models.is_empty() {
            LocalModel::NotInstalled
        } else if self.parts.runtime.is_dir() && models.iter().any(|model| self.is_usable(model)) {
            LocalModel::Ready
        } else {
            LocalModel::Broken
        })
    }

    /// Konteks untuk uji load: yang terbesar yang muat di perangkat ini.
    pub fn context_for(&self, model: &InstalledModel) -> u32 {
        fit(&needs_of(model), &self.device(), self.parts.max_context, 0).context
    }

    pub fn resident(&self) -> Option<Resident> {
        self.resident_slot().clone()
    }

    /// Dilepas begitu tidak sedang dipakai.
    pub fn want_release(&self) {
        self.is_release_wanted.store(true, Ordering::Release);
    }

    /// Dipanggil tiap detak. Model dilepas bila menganggur, tidak lagi dibutuhkan, dihapus, atau prosesnya mati.
    pub async fn tend(&self, idle_after: Duration, is_needed: bool) {
        // Kunci yang sedang dipegang berarti modelnya sedang bekerja.
        let Ok(mut slot) = self.loaded.try_lock() else { return };
        let is_release_wanted = self.is_release_wanted.swap(false, Ordering::AcqRel);
        let Some(loaded) = slot.as_mut() else { return };
        let idle_ms = u128::try_from(self.clock.monotonic_ms() - loaded.used_ms).unwrap_or_default();
        let is_over = !is_needed
            || is_release_wanted
            || idle_ms >= idle_after.as_millis()
            || self.registry().model(&loaded.model_id).is_err()
            || loaded.process.ending().is_some();
        if is_over {
            self.release(&mut slot).await;
        }
    }

    /// Memeriksa seluruh isi file, memuat model dari awal, lalu meminta beberapa token jawaban. Mengembalikan konteks
    /// yang benar-benar tersedia dan lama memuatnya.
    pub async fn check(&self, model: &InstalledModel, context: u32) -> Result<(u32, u32), GatewayError> {
        let (path, expected) = (self.blob(&model.sha256), model.sha256.clone());
        let is_intact = spawn_blocking(move || {
            fs::File::open(path).and_then(digest_of).is_ok_and(|digest| digest == expected)
        });
        if !is_intact.await.unwrap_or(false) {
            return Err(GatewayError::FileMissing);
        }
        let mut slot = self.loaded.lock().await;
        self.release(&mut slot).await;
        let started = Instant::now();
        let loaded = self.ready(&mut slot, &model.id, context).await?;
        let load_ms = u32::try_from(started.elapsed().as_millis()).unwrap_or(u32::MAX);
        let offered = loaded.server.context().await?.min(context);
        let probe = Request {
            template: Template::General,
            system: "Uji.".into(),
            prompt: "Tulis satu kata.".into(),
            max_output_tokens: PROBE_TOKENS,
            shape: None,
        };
        let is_counting = loaded.server.count(&probe).await? > 0;
        let answer = timeout(PROBE_PATIENCE, loaded.server.answer(&probe)).await;
        let answer = answer.map_err(|_| GatewayError::TimedOut)?;
        // Model yang berpikir dulu bisa terpotong sebelum jawabannya terlihat. Yang dihitung adalah token yang ditulis.
        let has_written = answer.usage.is_some_and(|usage| usage.output > 0);
        if is_counting && has_written && offered >= 256 {
            Ok((offered, load_ms))
        } else {
            Err(GatewayError::Incompatible)
        }
    }

    fn usable(&self) -> Vec<(InstalledModel, u32)> {
        let known = self.registry().models().unwrap_or_default();
        let usable = known.into_iter().filter(|model| self.is_usable(model));
        usable
            .filter_map(|model| {
                let context = model.check.as_ref()?.context.min(self.parts.max_context);
                Some((model, context))
            })
            .collect()
    }

    /// Model yang siap menjawab. Selama hasilnya dipegang, model ini tidak diganti.
    async fn ready_for(&self, model_ref: &str) -> Result<AsyncGuard<'_, Option<Loaded>>, GatewayError> {
        let sha256 = model_ref.strip_prefix(SCHEME).ok_or(GatewayError::Unavailable)?;
        let mut slot = self.loaded.lock().await;
        let known = self.registry().models().unwrap_or_default();
        let model =
            known.into_iter().find(|model| model.sha256 == sha256).ok_or(GatewayError::FileMissing)?;
        if !self.is_present(&model) {
            return Err(GatewayError::FileMissing);
        }
        let check =
            model.check.as_ref().filter(|_| self.is_usable(&model)).ok_or(GatewayError::Unavailable)?;
        self.ready(&mut slot, &model.id, check.context.min(self.parts.max_context)).await?;
        Ok(slot)
    }

    async fn ready<'a>(
        &self,
        slot: &'a mut Option<Loaded>,
        model_id: &str,
        context: u32,
    ) -> Result<&'a mut Loaded, GatewayError> {
        let now_ms = self.clock.monotonic_ms();
        let is_reusable = slot.as_mut().is_some_and(|loaded| {
            loaded.model_id == model_id
                && loaded.context == context
                && now_ms - loaded.since_ms < LIFETIME_MS
                && loaded.process.ending().is_none()
        });
        if !is_reusable {
            self.release(slot).await;
            let resident = |is_ready| Resident { model_id: model_id.to_owned(), context, is_ready };
            *self.resident_slot() = Some(resident(false));
            // Pemuatan yang ditinggalkan, misalnya karena run dibatalkan, tidak boleh tertulis sebagai masih dimuat.
            let mut shown = Shown { models: self, is_kept: false };
            *slot = Some(self.load(model_id, context).await?);
            *self.resident_slot() = Some(resident(true));
            shown.is_kept = true;
        }
        let loaded = slot.as_mut().ok_or(GatewayError::Unavailable)?;
        loaded.used_ms = self.clock.monotonic_ms();
        Ok(loaded)
    }

    async fn load(&self, model_id: &str, context: u32) -> Result<Loaded, GatewayError> {
        let launcher = &self.parts.launcher;
        if !launcher.is_supported() {
            return Err(GatewayError::Unavailable);
        }
        let model = self.registry().model(model_id).map_err(|_| GatewayError::FileMissing)?;
        if !self.is_present(&model) {
            return Err(GatewayError::FileMissing);
        }
        let (needs, device) = (needs_of(&model), self.device());
        let estimate = fit(&needs, &device, context, 0);
        if estimate.level == Level::NotCompatible || estimate.context < context.min(needs.max_context) {
            return Err(GatewayError::OverMemory);
        }
        let threads = thread::available_parallelism().map_or(1, |cores| (cores.get() / 2).max(1));
        let key = fresh_key().map_err(|_| GatewayError::Unavailable)?;
        let socket = fresh_socket(&std::env::temp_dir()).map_err(|_| GatewayError::Unavailable)?;
        let plan = Plan {
            runtime: self.parts.runtime.clone(),
            model: self.blob(&model.sha256),
            socket: socket.clone(),
            context,
            threads,
            memory_limit: memory_limit(needs.memory(context), &device),
            cpu_seconds: CPU_SECONDS_PER_THREAD * threads as u64,
        };
        let server = LocalServer::at(&socket, &key)?;
        let Ok(mut process) = launcher.launch(&plan, &key) else {
            // Penjaga yang tidak pernah hidup juga tidak menghapus foldernya.
            let _ = socket.parent().map(fs::remove_dir_all);
            return Err(GatewayError::Unavailable);
        };
        let waiting = async {
            loop {
                if let Some(ending) = process.ending() {
                    return Err(failure(ending).unwrap_or(GatewayError::Incompatible));
                }
                if server.is_ready().await {
                    return Ok(());
                }
                sleep(POLL).await;
            }
        };
        let is_ready = timeout(self.parts.load_time, waiting).await.unwrap_or(Err(GatewayError::TimedOut));
        if let Err(error) = is_ready {
            let _ = spawn_blocking(move || process.stop()).await;
            return Err(error);
        }
        let now_ms = self.clock.monotonic_ms();
        let model_id = model.id;
        Ok(Loaded { model_id, context, server, process, since_ms: now_ms, used_ms: now_ms })
    }

    /// Menunggu prosesnya hilang, sehingga dua model tidak pernah berada di memori bersamaan.
    async fn release(&self, slot: &mut Option<Loaded>) {
        if let Some(loaded) = slot.take() {
            let _ = spawn_blocking(move || loaded.process.stop()).await;
        }
        *self.resident_slot() = None;
    }

    async fn answer(&self, model_ref: &str, request: &Request) -> Answer {
        let mut slot = match self.ready_for(model_ref).await {
            Ok(slot) => slot,
            Err(error) => return error.into(),
        };
        let Some(loaded) = slot.as_mut() else { return GatewayError::Unavailable.into() };
        let mut answer = loaded.server.answer(request).await;
        loaded.used_ms = self.clock.monotonic_ms();
        if answer.text == Err(GatewayError::Failed)
            && let Some(reason) = why_gone(&mut loaded.process).await
        {
            answer.text = Err(reason);
            self.release(&mut slot).await;
        }
        answer
    }

    fn registry(&self) -> MutexGuard<'_, Registry> {
        self.registry.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn resident_slot(&self) -> MutexGuard<'_, Option<Resident>> {
        self.resident.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl InferenceGateway for LocalModels {
    fn models(&self) -> Vec<Model> {
        let described = self.usable().into_iter().map(|(model, context)| Model {
            title: model.title,
            model_ref: format!("{SCHEME}{}", model.sha256),
            scope: SCOPE.into(),
            context_tokens: context.into(),
        });
        described.collect()
    }

    fn count_tokens<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Counted<'a> {
        Box::pin(async move {
            let mut slot = self.ready_for(model_ref).await?;
            let loaded = slot.as_mut().ok_or(GatewayError::Unavailable)?;
            loaded.server.count(request).await
        })
    }

    fn generate<'a>(&'a self, model_ref: &'a str, request: &'a Request) -> Reply<'a> {
        Box::pin(self.answer(model_ref, request))
    }
}

struct Shown<'a> {
    models: &'a LocalModels,
    is_kept: bool,
}

impl Drop for Shown<'_> {
    fn drop(&mut self) {
        if !self.is_kept {
            *self.models.resident_slot() = None;
        }
    }
}

/// Kebutuhan memori model. Tanpa metadata yang cukup dianggap dua kali ukuran filenya.
pub(crate) fn needs_of(model: &InstalledModel) -> Needs {
    let unknown = || Needs { weights: model.size.saturating_mul(2), kv_per_token: 0, max_context: 4_096 };
    model.needs.unwrap_or_else(unknown)
}

/// File biasa dengan ukuran yang tercatat. Isinya baru diperiksa saat uji load.
pub(crate) fn is_whole(path: &Path, size: u64) -> bool {
    fs::symlink_metadata(path).is_ok_and(|found| found.is_file() && found.len() == size)
}

const fn failure(ending: Ending) -> Option<GatewayError> {
    match ending {
        Ending::Damaged => Some(GatewayError::RuntimeDamaged),
        Ending::NotStarted => Some(GatewayError::Unavailable),
        Ending::OverMemory => Some(GatewayError::OverMemory),
        Ending::OverCpu => Some(GatewayError::TimedOut),
        Ending::Exited | Ending::Stopped => None,
    }
}

/// `None` bila prosesnya masih hidup.
async fn why_gone(process: &mut Box<dyn Process>) -> Option<GatewayError> {
    let checks = usize::try_from(REASON_WAIT.as_millis() / POLL.as_millis()).unwrap_or(1);
    for wait in iter::once(Duration::ZERO).chain(iter::repeat_n(POLL, checks)) {
        sleep(wait).await;
        if let Some(ending) = process.ending() {
            return Some(failure(ending).unwrap_or(GatewayError::Failed));
        }
    }
    None
}
