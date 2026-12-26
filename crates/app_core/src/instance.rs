//! Satu proses per profil OS. Dua proses akan mengirim refresh token yang sama, dan ESAS menganggapnya kebocoran.

use std::{
    fs::{self, File, OpenOptions, TryLockError},
    path::{Path, PathBuf},
};

use cosmus_storage_sqlite::{StoreError, prepare_dir};

/// Dilepas OS saat proses berhenti dengan cara apa pun, jadi tidak pernah tertinggal.
pub struct InstanceLock {
    #[expect(dead_code, reason = "menahan kunci selama hidup")]
    file: File,
    call: PathBuf,
}

impl InstanceLock {
    /// `None` bila proses lain sudah memakai folder data ini.
    pub fn acquire(data_dir: &Path) -> Result<Option<Self>, StoreError> {
        prepare_dir(data_dir)?;
        let options = OpenOptions::new().create(true).truncate(false).write(true).clone();
        let file = options.open(data_dir.join("cosmus.lock"))?;
        match file.try_lock() {
            Ok(()) => {
                let lock = Self { file, call: call_path(data_dir) };
                lock.was_called();
                Ok(Some(lock))
            }
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Error(error)) => Err(error.into()),
        }
    }

    /// Meminta proses yang memegang kunci menampilkan jendelanya. Berkasnya kosong dan tidak membawa perintah lain.
    pub fn call(data_dir: &Path) -> Result<(), StoreError> {
        File::create(call_path(data_dir))?;
        Ok(())
    }

    pub fn was_called(&self) -> bool {
        fs::remove_file(&self.call).is_ok()
    }
}

fn call_path(data_dir: &Path) -> PathBuf {
    data_dir.join("cosmus.panggil")
}
