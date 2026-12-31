//! Unduhan, impor, dan uji load model. Semuanya diminta pengguna, dan jaringan hanya dipakai untuk model di katalog.

use std::{
    collections::HashMap,
    fs::{self, File, OpenOptions},
    io::{self, BufReader, ErrorKind, Seek, SeekFrom},
    path::Path,
    sync::{Arc, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use cosmus_ai_gateway::GatewayError;
use cosmus_domain::{
    model::{Device, Fit, Level, fit},
    shown,
    work::Ability,
};
use cosmus_egress::{Download, EgressError, HubError, HubFile};
use cosmus_local_runtime::{
    catalog::{CHECKED_ON, Entry},
    gguf::{GgufError, Header, read_header},
    manifest::{BUILD, digest_of},
};
use cosmus_sso_client::Need;
use cosmus_storage_sqlite::{
    Actor, InstalledModel, LoadCheck, NewModel, NewTransfer, Origin, StoreError, Transfer, TransferSource,
    TransferState,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    sync::Notify,
    task::spawn_blocking,
};

use crate::{
    AppError, AppService,
    models::{Resident, is_whole, needs_of},
};

/// Yang selalu tersisa di disk setelah model tersimpan.
const DISK_MARGIN: u64 = 1 << 30;
/// Sebesar ini perubahan yang ditampilkan.
const SHOWN_STEP: u64 = 100 << 20;
const TITLE_CHARS: usize = 120;
/// Progres dicatat, dan sesi serta ruang disk diperiksa, sesering ini.
const LOOK_EVERY: Duration = Duration::from_secs(1);
const CHUNK: usize = 1 << 20;

/// Alasan file model atau perangkat ini tidak bisa dipakai.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ModelError {
    #[error("file ini bukan GGUF yang utuh")]
    InvalidFile,
    #[error("model ini terbagi menjadi beberapa file")]
    Sharded,
    #[error("isi file berbeda dari yang tercatat")]
    HashMismatch,
    #[error("model ini memerlukan persetujuan di Hugging Face")]
    Gated,
    #[error("file di Hugging Face sudah berubah atau tidak ada")]
    SourceChanged,
    #[error("unduhan terputus")]
    DownloadInterrupted,
    #[error("aplikasi sedang dipaksa offline")]
    Offline,
    #[error("ruang disk tidak cukup")]
    DiskFull,
    #[error("memori perangkat tidak cukup")]
    TooLarge,
    #[error("file model tidak bisa disimpan")]
    NotSaved,
    #[error("model ini sedang dipindahkan")]
    AlreadyMoving,
}

impl ModelError {
    pub const fn code(self) -> &'static str {
        match self {
            Self::InvalidFile => "MODEL_FILE_INVALID",
            Self::Sharded => "MODEL_SHARDED",
            Self::HashMismatch => "MODEL_HASH_MISMATCH",
            Self::Gated => "MODEL_GATED",
            Self::SourceChanged => "MODEL_SOURCE_CHANGED",
            Self::DownloadInterrupted => "DOWNLOAD_INTERRUPTED",
            Self::Offline => "NETWORK_DISABLED",
            Self::DiskFull => "INSUFFICIENT_DISK",
            Self::TooLarge => "MEMORY_LIMIT",
            Self::NotSaved => "STORAGE_UNAVAILABLE",
            Self::AlreadyMoving => "MODEL_TRANSFER_EXISTS",
        }
    }

    /// Yang sudah diunduh masih berguna untuk percobaan berikutnya.
    const fn keeps_part(self) -> bool {
        matches!(self, Self::DownloadInterrupted | Self::Offline | Self::DiskFull | Self::NotSaved)
    }
}

impl From<GgufError> for ModelError {
    fn from(error: GgufError) -> Self {
        match error {
            GgufError::Sharded => Self::Sharded,
            GgufError::Unreadable => Self::NotSaved,
            _ => Self::InvalidFile,
        }
    }
}

impl From<HubError> for ModelError {
    fn from(error: HubError) -> Self {
        match error {
            HubError::Egress(EgressError::Offline) => Self::Offline,
            HubError::Egress(EgressError::NotAllowed | EgressError::TooLarge)
            | HubError::Missing
            | HubError::Changed
            | HubError::Unexpected => Self::SourceChanged,
            HubError::Gated => Self::Gated,
            HubError::Egress(_) | HubError::Busy => Self::DownloadInterrupted,
        }
    }
}

impl From<io::Error> for ModelError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            ErrorKind::StorageFull | ErrorKind::QuotaExceeded => Self::DiskFull,
            _ => Self::NotSaved,
        }
    }
}

/// Isi halaman Model AI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shelf {
    pub device: Device,
    /// Platform ini punya runtime yang terbukti.
    pub is_supported: bool,
    pub catalog_checked_on: &'static str,
    pub offers: Vec<Offer>,
    pub installed: Vec<Installed>,
    pub transfers: Vec<Moving>,
    pub resident: Option<Resident>,
}

/// Model di katalog yang belum terpasang.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Offer {
    pub entry: &'static Entry,
    pub fit: Fit,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Installed {
    pub model: InstalledModel,
    /// Isinya sama dengan salah satu model di katalog.
    pub is_verified: bool,
    pub fit: Fit,
    /// Metadatanya cukup untuk memperkirakan memori.
    pub is_estimated: bool,
    pub is_present: bool,
    /// Sudah lulus uji load dan bisa dipilih untuk tugas.
    pub is_usable: bool,
    pub is_checking: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Moving {
    pub transfer: Transfer,
    pub title: String,
    /// Yang sudah berada di disk.
    pub received: u64,
}

/// Pekerjaan model yang hanya hidup selama aplikasi berjalan.
#[derive(Default)]
pub(crate) struct Errands {
    /// File yang dipilih pengguna, sudah terbuka. Letaknya tidak disimpan.
    imports: HashMap<String, File>,
    moving: Option<(String, Arc<Notify>)>,
    checks: Vec<String>,
}

enum Halt {
    /// Dijeda, dibatalkan, atau sesinya berakhir. Keadaannya sudah tercatat.
    Stopped,
    Failed(ModelError),
}

impl<E: Into<ModelError>> From<E> for Halt {
    fn from(error: E) -> Self {
        Self::Failed(error.into())
    }
}

/// Asal byte yang disalin ke disk.
enum Stream {
    Hub(Box<Download>),
    File(tokio::fs::File),
}

impl Stream {
    /// `None` setelah seluruh isinya terbaca.
    async fn chunk(&mut self) -> Result<Option<Vec<u8>>, ModelError> {
        match self {
            Self::Hub(download) => Ok(download.chunk().await.map_err(HubError::from)?),
            Self::File(file) => {
                let mut chunk = Vec::with_capacity(CHUNK);
                let read = file.read_buf(&mut chunk).await?;
                Ok((read > 0).then_some(chunk))
            }
        }
    }
}

// Command

impl AppService {
    /// Isi halaman Model AI. Perangkat dibaca ulang setiap kali, dan angkanya dibulatkan ke bawah supaya halamannya
    /// tidak berubah karena selisih yang tidak terbaca.
    pub fn shelf(&self) -> Result<Shelf, AppError> {
        self.sessions.authorize(Need::Local)?;
        let (models, transfers) = {
            let registry = self.registry();
            (registry.models()?, registry.transfers()?)
        };
        let (mut device, max_context) = (self.local.device(), self.local.parts.max_context);
        for changing in [&mut device.ram_available, &mut device.disk_free] {
            *changing = changing.map(|bytes| bytes / SHOWN_STEP * SHOWN_STEP);
        }
        let catalog = self.local.parts.catalog;
        let checking = self.errands().checks.clone();
        let offers = catalog
            .iter()
            .filter(|entry| !models.iter().any(|model| model.sha256 == entry.sha256))
            .map(|entry| Offer { entry, fit: fit(&entry.needs, &device, max_context, entry.needs.weights) });
        let offers = offers.collect();
        let moving = transfers.into_iter().map(|transfer| {
            let title = match &transfer.source {
                TransferSource::Catalog(id) => {
                    self.entry(id).map_or_else(|| id.clone(), |entry| entry.title.into())
                }
                TransferSource::Import(name) => name.clone(),
            };
            let received = fs::metadata(self.local.part(&transfer.id)).map_or(0, |part| part.len());
            Moving { transfer, title, received }
        });
        Ok(Shelf {
            transfers: moving.collect(),
            installed: models
                .into_iter()
                .map(|model| Installed {
                    is_verified: catalog.iter().any(|entry| entry.sha256 == model.sha256),
                    fit: fit(&needs_of(&model), &device, max_context, 0),
                    is_estimated: model.needs.is_some(),
                    is_present: self.local.is_present(&model),
                    is_usable: self.local.is_usable(&model),
                    is_checking: checking.contains(&model.id),
                    model,
                })
                .collect(),
            offers,
            is_supported: self.local.parts.launcher.is_supported(),
            catalog_checked_on: CHECKED_ON,
            resident: self.local.resident(),
            device,
        })
    }

    /// Mengantrekan unduhan satu model dari katalog.
    pub fn download_model(&self, entry_id: &str) -> Result<String, AppError> {
        let id = self.change_now(Ability::Connect, "model.download", |workspace, by| {
            let entry = self.entry(entry_id).ok_or(StoreError::Missing)?;
            let device = self.local.device();
            let fit = fit(&entry.needs, &device, self.local.parts.max_context, entry.needs.weights);
            if fit.level == Level::NotCompatible {
                return Ok(Err(ModelError::TooLarge));
            }
            if !has_room(&device, entry.needs.weights) {
                return Ok(Err(ModelError::DiskFull));
            }
            let new = NewTransfer {
                workspace_id: &workspace.id()?,
                source: &TransferSource::Catalog(entry_id.to_owned()),
                expected: Some(entry.needs.weights),
                sha256: Some(entry.sha256),
            };
            self.begin(by, &new)
        })??;
        self.wake_models.notify_one();
        Ok(id)
    }

    /// Menyalin file GGUF milik pengguna ke folder model. File asalnya tidak diubah.
    pub fn import_model(&self, path: &Path) -> Result<String, AppError> {
        let opened = open_regular(path);
        let id = self.change(Ability::Connect, "model.import", |workspace, by| {
            let Some((file, size)) = opened else { return Ok(Err(ModelError::InvalidFile)) };
            if !has_room(&self.local.device(), size) {
                return Ok(Err(ModelError::DiskFull));
            }
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let new = NewTransfer {
                workspace_id: &workspace.id()?,
                source: &TransferSource::Import(readable(&name)),
                expected: Some(size),
                sha256: None,
            };
            let begun = self.begin(by, &new)?;
            if let Ok(id) = &begun {
                self.errands().imports.insert(id.clone(), file);
            }
            Ok(begun)
        })??;
        self.wake_models.notify_one();
        Ok(id)
    }

    pub fn pause_transfer(&self, id: &str) -> Result<(), AppError> {
        self.change(Ability::Connect, "model.pause", |_, by| {
            self.registry().move_transfer(id, TransferState::Paused, None, by.now_ms)
        })?;
        self.stop_moving(id);
        Ok(())
    }

    /// Melanjutkan unduhan yang dijeda atau gagal. Impor yang gagal harus dipilih lagi filenya.
    pub fn resume_transfer(&self, id: &str) -> Result<(), AppError> {
        self.change_now(Ability::Connect, "model.resume", |_, by| {
            self.registry().move_transfer(id, TransferState::Queued, None, by.now_ms)
        })?;
        self.wake_models.notify_one();
        Ok(())
    }

    /// Membatalkan pemindahan dan menghapus yang sudah tersimpan.
    pub fn cancel_transfer(&self, id: &str) -> Result<(), AppError> {
        self.change(Ability::Connect, "model.cancel", |_, by| {
            self.registry().move_transfer(id, TransferState::Cancelled, None, by.now_ms)
        })?;
        self.errands().imports.remove(id);
        self.stop_moving(id);
        let _ = fs::remove_file(self.local.part(id));
        Ok(())
    }

    /// Mengantrekan uji load.
    pub fn check_model(&self, id: &str) -> Result<(), AppError> {
        self.change(Ability::Connect, "model.load_check", |_, _| self.registry().model(id).map(drop))?;
        if !self.local.parts.launcher.is_supported() {
            return Err(GatewayError::Unavailable.into());
        }
        self.queue_check(id);
        Ok(())
    }

    /// Menghapus model dan filenya dari perangkat ini.
    pub fn remove_model(&self, id: &str) -> Result<(), AppError> {
        let sha256 =
            self.change(Ability::Connect, "model.remove", |_, by| self.registry().remove_model(by, id))?;
        let removed = fs::remove_file(self.local.blob(&sha256));
        match removed {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(ModelError::NotSaved.into()),
            _ => Ok(()),
        }
    }

    /// Melepas model dari memori begitu tidak sedang bekerja.
    pub fn unload_model(&self) -> Result<(), AppError> {
        self.change(Ability::ChangeWork, "model.unload", |_, _| Ok(()))?;
        self.local.want_release();
        Ok(())
    }

    fn begin(&self, by: &Actor<'_>, new: &NewTransfer<'_>) -> Result<Result<String, ModelError>, StoreError> {
        match self.registry().begin_transfer(by, new) {
            Err(StoreError::AlreadyExists) => Ok(Err(ModelError::AlreadyMoving)),
            begun => begun.map(Ok),
        }
    }

    fn entry(&self, id: &str) -> Option<&'static Entry> {
        self.local.parts.catalog.iter().find(|entry| entry.id == id)
    }

    fn stop_moving(&self, id: &str) {
        if let Some((moving, stop)) = &self.errands().moving
            && moving == id
        {
            stop.notify_one();
        }
    }

    fn queue_check(&self, id: &str) {
        let mut errands = self.errands();
        if !errands.checks.iter().any(|waiting| waiting == id) {
            errands.checks.push(id.to_owned());
        }
        self.wake_checks.notify_one();
    }

    fn errands(&self) -> MutexGuard<'_, Errands> {
        self.errands.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

// Jalur kerja

impl AppService {
    /// Mengerjakan satu unduhan atau impor. `false` bila tidak ada yang boleh berjalan sekarang.
    pub(crate) async fn move_once(&self, on_start: impl Fn()) -> bool {
        if self.sessions.authorize(Need::Local).is_err() {
            return false;
        }
        let can_download = self.sessions.authorize(Need::Fresh).is_ok();
        let claimed = self.registry().claim_transfer(can_download, self.now_ms());
        let Ok(Some(transfer)) = claimed else { return false };
        let stop = Arc::new(Notify::new());
        self.errands().moving = Some((transfer.id.clone(), stop.clone()));
        on_start();
        let moved = tokio::select! {
            biased;
            () = stop.notified() => Err(Halt::Stopped),
            moved = self.fetch(&transfer) => moved,
        };
        self.errands().moving = None;
        match moved {
            Ok(model_id) => {
                if self.local.parts.launcher.is_supported() {
                    self.queue_check(&model_id);
                }
            }
            Err(Halt::Failed(error)) => {
                if !error.keeps_part() || matches!(transfer.source, TransferSource::Import(_)) {
                    let _ = fs::remove_file(self.local.part(&transfer.id));
                }
                // Ditolak bila pengguna membatalkannya pada saat yang sama.
                let failed = Some(error.code());
                let _ =
                    self.registry().move_transfer(&transfer.id, TransferState::Failed, failed, self.now_ms());
            }
            Err(Halt::Stopped) => {
                let is_paused = self
                    .registry()
                    .transfer(&transfer.id)
                    .is_ok_and(|now| now.state == TransferState::Paused);
                if !is_paused {
                    let _ = fs::remove_file(self.local.part(&transfer.id));
                }
            }
        }
        true
    }

    async fn fetch(&self, transfer: &Transfer) -> Result<String, Halt> {
        let entry = match &transfer.source {
            TransferSource::Catalog(id) => Some(self.entry(id).ok_or(ModelError::SourceChanged)?),
            TransferSource::Import(_) => None,
        };
        let part = self.local.part(&transfer.id);
        // File yang sudah lengkap, misalnya karena aplikasi mati tepat sebelum model dicatat, tidak diunduh lagi.
        let kept = entry.map(|entry| (self.local.blob(entry.sha256), entry.needs.weights));
        let kept = kept.and_then(|(blob, size)| is_whole(&blob, size).then_some(blob));
        let staged = if let Some(blob) = kept {
            blob
        } else {
            self.receive(transfer, entry, &part).await?;
            part
        };
        self.advance(transfer, TransferState::Verifying)?;
        let path = staged.clone();
        let (sha256, header, size) =
            spawn_blocking(move || inspect(&path)).await.map_err(|_| ModelError::NotSaved)??;
        if entry.is_some_and(|entry| entry.sha256 != sha256) {
            let _ = fs::remove_file(&staged);
            return Err(ModelError::HashMismatch.into());
        }
        let blob = self.local.blob(&sha256);
        if staged != blob {
            fs::rename(&staged, &blob)?;
        }
        self.record(transfer, &sha256, &header, size)
    }

    /// Menyalin isinya ke file sementara, melanjutkan yang sudah ada bila sumbernya mengizinkan.
    async fn receive(&self, transfer: &Transfer, entry: Option<&Entry>, part: &Path) -> Result<(), Halt> {
        let size = transfer.expected.ok_or(ModelError::SourceChanged)?;
        let mut received = fs::metadata(part).map_or(0, |part| part.len());
        // Katalog bisa menunjuk isi lain setelah aplikasi diperbarui.
        let is_same = entry.is_some_and(|entry| transfer.sha256.as_deref() == Some(entry.sha256));
        if !is_same || received > size {
            received = 0;
        }
        if !has_room(&self.local.device(), size - received) {
            return Err(ModelError::DiskFull.into());
        }
        let mut stream = None;
        if let Some(entry) = entry {
            if received < size {
                let file = HubFile::new(entry.repo, entry.revision, entry.file, entry.sha256, size)
                    .map_err(HubError::from)?;
                let download = self.local.parts.hub.open(&file, received).await?;
                received = download.starts_at();
                stream = Some(Stream::Hub(Box::new(download)));
            }
        } else {
            let file = self.errands().imports.remove(&transfer.id).ok_or(ModelError::NotSaved)?;
            stream = Some(Stream::File(tokio::fs::File::from_std(file)));
        }
        let Some(mut stream) = stream else { return Ok(()) };

        let mut file = private(part)?;
        file.set_len(received)?;
        file.seek(SeekFrom::Start(received))?;
        let mut file = tokio::fs::File::from_std(file);
        let copied = self.copy(transfer, &mut stream, &mut file, received, size).await;
        // Juga setelah terputus, supaya yang sudah diterima bisa dilanjutkan.
        file.flush().await?;
        file.sync_all().await?;
        copied
    }

    async fn copy(
        &self,
        transfer: &Transfer,
        stream: &mut Stream,
        file: &mut tokio::fs::File,
        mut received: u64,
        size: u64,
    ) -> Result<(), Halt> {
        let mut looked = Instant::now();
        while let Some(chunk) = stream.chunk().await? {
            received += chunk.len() as u64;
            if received > size {
                return Err(ModelError::HashMismatch.into());
            }
            file.write_all(&chunk).await?;
            if looked.elapsed() >= LOOK_EVERY {
                looked = Instant::now();
                self.look_around(transfer, received)?;
            }
        }
        if received == size { Ok(()) } else { Err(ModelError::HashMismatch.into()) }
    }

    /// Sesi yang berakhir menghentikan pemindahan. Kunci aplikasi tidak.
    fn look_around(&self, transfer: &Transfer, received: u64) -> Result<(), Halt> {
        let now_ms = self.now_ms();
        if !self.sessions.status().is_ok_and(|status| status.state.is_live()) {
            let _ = match transfer.source {
                TransferSource::Catalog(_) => {
                    self.registry().move_transfer(&transfer.id, TransferState::Paused, None, now_ms)
                }
                TransferSource::Import(_) => {
                    let code = Some("INTERRUPTED");
                    self.registry().move_transfer(&transfer.id, TransferState::Failed, code, now_ms)
                }
            };
            return Err(Halt::Stopped);
        }
        if !has_room(&self.local.device(), 0) {
            return Err(ModelError::DiskFull.into());
        }
        self.registry().note_progress(&transfer.id, received, now_ms).map_err(|_| Halt::Stopped)
    }

    /// Ditolak bila pemindahannya sudah dijeda atau dibatalkan.
    fn advance(&self, transfer: &Transfer, to: TransferState) -> Result<(), Halt> {
        self.registry().move_transfer(&transfer.id, to, None, self.now_ms()).map_err(|_| Halt::Stopped)
    }

    fn record(&self, transfer: &Transfer, sha256: &str, header: &Header, size: u64) -> Result<String, Halt> {
        // Impor yang isinya sama dengan katalog mendapat nama dan asal dari katalog.
        let known = self.local.parts.catalog.iter().find(|entry| entry.sha256 == sha256);
        let file_name = match &transfer.source {
            TransferSource::Import(name) => name,
            TransferSource::Catalog(id) => id,
        };
        let new = NewModel {
            title: known.map_or_else(|| file_name.trim_end_matches(".gguf"), |entry| entry.title),
            architecture: &header.architecture,
            quantization: header.quantization,
            origin: known.map(|entry| Origin { repo: entry.repo.into(), revision: entry.revision.into() }),
            license: known.map(|entry| entry.license),
            file_name: known.map_or(file_name, |entry| entry.file),
            sha256,
            size,
            needs: header.needs,
        };
        let registry = self.registry();
        registry.install_model(&transfer.id, &new, self.now_ms()).map_err(|_| {
            // Dibatalkan saat diperiksa. File yang tidak dicatat siapa pun tidak ditinggalkan.
            if !registry.models().is_ok_and(|models| models.iter().any(|model| model.sha256 == sha256)) {
                let _ = fs::remove_file(self.local.blob(sha256));
            }
            Halt::Stopped
        })
    }

    /// Menguji satu model yang diminta. `false` bila tidak ada, atau sesinya tidak mengizinkan.
    pub(crate) async fn check_once(&self, on_start: impl Fn()) -> bool {
        if self.sessions.authorize(Need::Local).is_err() {
            return false;
        }
        let Some(id) = self.errands().checks.first().cloned() else { return false };
        on_start();
        let model = self.registry().model(&id);
        if let Ok(model) = model {
            let context = self.local.context_for(&model);
            let result = self.local.check(&model, context).await;
            let (context, result) = match result {
                Ok((offered, load_ms)) => (offered, Ok(load_ms)),
                Err(error) => (context.max(256), Err(error.code().to_owned())),
            };
            let check =
                LoadCheck { runtime_build: BUILD.into(), context, result, checked_at_ms: self.now_ms() };
            // Gagal bila modelnya dihapus selama diuji.
            let _ = self.registry().record_load_check(&id, &check);
        }
        self.errands().checks.retain(|waiting| *waiting != id);
        // Pilihan model di panel tugas ikut berubah.
        if let Some(open) = self.open().as_mut() {
            let _ = self.refresh(open);
        }
        true
    }
}

fn has_room(device: &Device, to_store: u64) -> bool {
    device.disk_free.is_none_or(|free| to_store.saturating_add(DISK_MARGIN) <= free)
}

/// Selain file biasa, pembacaan bisa menggantung, misalnya pada pipa.
fn open_regular(path: &Path) -> Option<(File, u64)> {
    if !fs::metadata(path).ok()?.is_file() {
        return None;
    }
    let file = File::open(path).ok()?;
    let found = file.metadata().ok()?;
    (found.is_file() && found.len() > 0).then_some((file, found.len()))
}

/// File sementara yang hanya bisa dibaca pengguna OS. Isi lamanya dipertahankan. Bukan `append`, karena Windows lalu
/// menolak mengubah ukurannya.
fn private(path: &Path) -> io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// Hash seluruh isi, header, dan ukurannya.
fn inspect(path: &Path) -> Result<(String, Header, u64), ModelError> {
    let size = fs::metadata(path)?.len();
    let header = read_header(BufReader::new(File::open(path)?), size)?;
    Ok((digest_of(File::open(path)?)?, header, size))
}

/// Nama file dari luar, untuk ditampilkan.
fn readable(name: &str) -> String {
    let name: String = shown(name).replace(['\n', '\t'], " ").chars().take(TITLE_CHARS).collect();
    if name.trim().is_empty() { "model.gguf".into() } else { name }
}
