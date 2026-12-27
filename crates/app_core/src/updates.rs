//! Pembaruan dari berkas yang dipilih orangnya. COSMUS tidak pernah mencari atau mengunduh versi baru sendiri.

use std::{
    env::consts::{ARCH, OS},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard, PoisonError},
};

use cosmus_platform_bridge::{Bundle, os_version};
use cosmus_sso_client::Need;
use cosmus_storage_sqlite::schemas;
use cosmus_updater::{Installed, PublicKey, Staged, UpdateError, Version, stage};

use crate::{AppError, AppService};

/// Versi baru dibuka di sini. Sesudah dipasang, isinya versi sebelumnya.
const FOLDER: &str = "pembaruan";
const BUNDLE: &str = "pembaruan/bundel";

/// Yang tertanam di build ini dan yang terpasang di perangkat ini.
#[derive(Default)]
pub(crate) struct Updates {
    key: Option<PublicKey>,
    current: Option<Bundle>,
    /// Satu pemeriksaan dalam satu waktu, karena semuanya memakai folder yang sama.
    checking: Mutex<()>,
    staged: Mutex<Option<Staged>>,
}

impl Updates {
    /// Tidak ditahan selama memeriksa, karena layarnya ikut membaca ini.
    fn staged(&self) -> MutexGuard<'_, Option<Staged>> {
        self.staged.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpdateState {
    /// Versi yang terpasang, dengan nomor build-nya.
    pub current: String,
    /// Versi yang sudah diperiksa dan menunggu dipasang.
    pub offered: Option<String>,
}

fn version_of(bundle: &Bundle) -> Option<Version> {
    format!("{}+{}", bundle.version, bundle.build).parse().ok()
}

impl AppService {
    /// `key` adalah kunci publik rilis. Tanpa kunci itu, atau di luar paket aplikasi, tidak ada yang bisa dipasang dari
    /// dalam COSMUS.
    #[must_use]
    pub fn with_updates(mut self, key: Option<&str>, current: Option<Bundle>) -> Self {
        self.updates = Updates { key: key.and_then(PublicKey::parse), current, ..Updates::default() };
        self.drop_unfinished_update();
        self
    }

    /// Versi yang sudah dibuka tetapi tidak jadi dipasang sebelum COSMUS ditutup. Versi sebelumnya tetap disimpan.
    fn drop_unfinished_update(&self) {
        let kept = Bundle::at(&self.data_dir.join(BUNDLE)).as_ref().and_then(version_of);
        let current = self.updates.current.as_ref().and_then(version_of);
        if current.is_some() && (kept.is_none() || kept >= current) {
            let _ = std::fs::remove_dir_all(self.data_dir.join(FOLDER));
        }
    }

    /// Kosong bila build ini tidak bisa diperbarui dari dalam aplikasinya.
    pub fn update_state(&self) -> Option<UpdateState> {
        let current = version_of(self.updates.current.as_ref().filter(|_| self.updates.key.is_some())?)?;
        let offered = self.updates.staged();
        let offered = offered.as_ref().map(|staged| staged.release().version.to_string());
        Some(UpdateState { current: current.to_string(), offered })
    }

    /// Memeriksa berkasnya dan membukanya di folder data. Aplikasi yang terpasang belum berubah. Berjalan beberapa
    /// detik.
    pub fn check_update(&self, file: &Path) -> Result<(), AppError> {
        self.sessions.authorize(Need::Local)?;
        let checked = self.stage_update(file);
        match &checked {
            Ok(()) => self.journal.note(self.now_ms(), "update.checked"),
            Err(error) => self.journal.failure(self.now_ms(), "update.refused", error.code()),
        }
        Ok(checked?)
    }

    fn stage_update(&self, file: &Path) -> Result<(), UpdateError> {
        let Updates { key: Some(key), current: Some(current), checking, .. } = &self.updates else {
            return Err(UpdateError::NotReplaceable);
        };
        let installed = Installed {
            id: &current.id,
            version: version_of(current).ok_or(UpdateError::NotReplaceable)?,
            target: &format!("{OS}-{ARCH}"),
            system: os_version().parse().map_err(|_| UpdateError::OldSystem)?,
            schemas: schemas(),
        };
        let _one = checking.lock().unwrap_or_else(PoisonError::into_inner);
        *self.updates.staged() = None;
        let new = stage(file, key, &installed, &self.data_dir.join(FOLDER))?;
        // Keterangan paketnya harus menyebut hal yang sama dengan aplikasi di dalamnya.
        let bundle = Bundle::at(&new.bundle());
        let is_as_said = bundle.as_ref().is_some_and(|bundle| {
            bundle.id == new.release().id && version_of(bundle) == Some(new.release().version)
        });
        let refusal = if !is_as_said {
            Some(UpdateError::Damaged)
        } else if !bundle.is_some_and(|bundle| bundle.is_from_same_maker(current)) {
            Some(UpdateError::OtherMaker)
        } else {
            None
        };
        if let Some(error) = refusal {
            new.discard();
            return Err(error);
        }
        *self.updates.staged() = Some(new);
        Ok(())
    }

    pub fn discard_update(&self) {
        let staged = self.updates.staged().take();
        if let Some(staged) = staged {
            staged.discard();
        }
    }

    /// Menukar aplikasinya dengan versi yang sudah diperiksa, lalu mengembalikan tempatnya untuk dibuka lagi. Proses
    /// ini masih versi lama, jadi harus segera ditutup. Data dicadangkan versi baru sebelum susunannya diubah.
    pub fn install_update(&self) -> Result<PathBuf, AppError> {
        self.sessions.authorize(Need::Local)?;
        let is_busy = match self.open().as_ref() {
            Some(open) => open.workspace.pulse()?.running > 0,
            None => false,
        };
        if is_busy {
            return Err(UpdateError::Busy.into());
        }
        let staged = self.updates.staged().take();
        let (Some(staged), Some(current)) = (staged, &self.updates.current) else {
            return Err(UpdateError::NotReplaceable.into());
        };
        match staged.swap(&current.path) {
            Ok(_) => {
                self.journal.note(self.now_ms(), "update.installed");
                Ok(current.path.clone())
            }
            Err(error) => {
                self.journal.failure(self.now_ms(), "update.failed", error.code());
                Err(error.into())
            }
        }
    }
}
