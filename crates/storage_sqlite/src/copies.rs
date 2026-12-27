//! Salinan workspace di perangkat ini: cadangan otomatis, dan data yang pernah diganti oleh pemulihan. Keduanya
//! terkunci dengan DEK yang sama, jadi menolong saat filenya rusak dan tidak menggantikan cadangan berpassphrase.

use std::{
    fs::{self, File},
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use cosmus_secure_store::{DataKey, Vault, stored_key};
use rusqlite::Connection;

use crate::{
    Actor, Binding, StagedBackup, StoreError, Workspace,
    backup::{DATABASE, copy_hashed, verify},
    connection, dek_name, is_uuid, same_key, workspace_path,
};

const FOLDER: &str = "cadangan";
const REPLACED: &str = "lama-";
const DAY_MS: i64 = 86_400_000;
/// Umur cadangan otomatis terbaru sebelum yang berikutnya dibuat.
const EVERY_MS: i64 = DAY_MS;
const KEPT: usize = 7;
/// Isi yang dihapus pengguna ikut hilang dari salinan paling lama sesudah ini.
const LIFE_MS: i64 = 30 * DAY_MS;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CopyKind {
    Automatic,
    /// Isi yang dipindahkan ketika sebuah pemulihan mengambil tempatnya.
    Replaced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LocalCopy {
    pub kind: CopyKind,
    pub at_ms: i64,
}

impl LocalCopy {
    pub(crate) fn folder(self, data_dir: &Path, id: &str) -> Result<PathBuf, StoreError> {
        let live = workspace_folder(data_dir, id)?;
        Ok(match self.kind {
            CopyKind::Automatic => copies_folder(data_dir, id).join(self.at_ms.to_string()),
            CopyKind::Replaced => live.with_added_extension(format!("{REPLACED}{}", self.at_ms)),
        })
    }
}

/// Tempat semua cadangan otomatis sebuah workspace.
pub(crate) fn copies_folder(data_dir: &Path, id: &str) -> PathBuf {
    data_dir.join(FOLDER).join(id)
}

/// Tempat untuk data yang diganti pada `now_ms`.
pub(crate) fn replaced_folder(data_dir: &Path, id: &str, now_ms: i64) -> Result<PathBuf, StoreError> {
    LocalCopy { kind: CopyKind::Replaced, at_ms: now_ms }.folder(data_dir, id)
}

fn workspace_folder(data_dir: &Path, id: &str) -> Result<PathBuf, StoreError> {
    let database = workspace_path(data_dir, id)?;
    Ok(database.parent().expect("path workspace selalu punya folder").to_owned())
}

/// Salinan sebuah workspace, yang terbaru lebih dulu.
pub fn local_copies(data_dir: &Path, id: &str) -> Result<Vec<LocalCopy>, StoreError> {
    let live = workspace_folder(data_dir, id)?;
    let replaced = format!("{id}.{REPLACED}");
    let mut found = Vec::new();
    for name in names(&copies_folder(data_dir, id))? {
        found.extend(name.parse().map(|at_ms| LocalCopy { kind: CopyKind::Automatic, at_ms }));
    }
    for name in names(live.parent().expect("folder workspace selalu punya induk"))? {
        let at = name.strip_prefix(&replaced).and_then(|at| at.parse().ok());
        found.extend(at.map(|at_ms| LocalCopy { kind: CopyKind::Replaced, at_ms }));
    }
    found.sort_by_key(|copy| std::cmp::Reverse(copy.at_ms));
    Ok(found)
}

pub(crate) fn names(folder: &Path) -> Result<Vec<String>, StoreError> {
    let entries = match fs::read_dir(folder) {
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Vec::new()),
        entries => entries?,
    };
    entries.map(|entry| Ok(entry?.file_name().into_string().unwrap_or_default())).collect()
}

/// Menghapus salinan yang sudah lewat masanya. Cadangan otomatis terbaru selalu tinggal, dan data yang kuncinya tidak
/// ada di vault tidak disentuh, karena kuncinya masih bisa kembali.
pub fn prune_copies(data_dir: &Path, vault: &dyn Vault, id: &str, now_ms: i64) -> Result<usize, StoreError> {
    let has_key = stored_key(vault, &dek_name(id))?.is_some();
    let (mut removed, mut automatic) = (0, 0);
    for copy in local_copies(data_dir, id)? {
        let is_old = now_ms - copy.at_ms > LIFE_MS;
        let is_over = match copy.kind {
            CopyKind::Automatic => {
                automatic += 1;
                automatic > 1 && (is_old || automatic > KEPT)
            }
            CopyKind::Replaced => is_old && has_key,
        };
        if is_over {
            fs::remove_dir_all(copy.folder(data_dir, id)?)?;
            removed += 1;
        }
    }
    Ok(removed)
}

/// Menyimpan sebuah salinan yang ditulis `write` ke folder sementara. Yang terputus atau gagal tidak pernah terdaftar.
fn shelve(
    data_dir: &Path,
    id: &str,
    now_ms: i64,
    write: impl FnOnce(&Path) -> Result<(), StoreError>,
) -> Result<(), StoreError> {
    let shelf = data_dir.join(FOLDER);
    connection::prepare_dir(&shelf)?;
    let shelf = shelf.join(id);
    connection::prepare_dir(&shelf)?;
    for name in names(&shelf)?.iter().filter(|name| name.ends_with(".part")) {
        fs::remove_dir_all(shelf.join(name))?;
    }
    let part = shelf.join(format!("{now_ms}.part"));
    let made = connection::prepare_dir(&part)
        .and_then(|()| write(&part))
        .and_then(|()| Ok(fs::rename(&part, shelf.join(now_ms.to_string()))?));
    if made.is_err() {
        let _ = fs::remove_dir_all(&part);
    }
    made
}

/// Salinan data versi sebelumnya, dibuat tepat sebelum migrasinya. Susunannya belum dinaikkan, jadi versi sebelumnya
/// masih bisa memulihkannya. Tanpa salinan ini migrasinya tidak dimulai.
pub(crate) fn keep_before_upgrade(
    conn: &Connection,
    key: &DataKey,
    data_dir: &Path,
    id: &str,
) -> Result<(), StoreError> {
    let since = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    let now_ms = i64::try_from(since.as_millis()).unwrap_or(i64::MAX);
    shelve(data_dir, id, now_ms, |part| {
        let file = part.join(DATABASE);
        connection::snapshot(conn, key, &file)?;
        copy_artifacts(&workspace_folder(data_dir, id)?.join("artifacts"), &part.join("artifacts"))?;
        let copy = connection::open(&file, key)?;
        let answer: String = copy.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
        if answer == "ok" { Ok(()) } else { Err(StoreError::DamagedRow) }
    })
}

impl Workspace {
    /// Membuat cadangan otomatis bila yang terbaru sudah lewat sehari. Salinannya baru terdaftar sesudah dibuka lagi dan
    /// diperiksa, sehingga yang rusak tidak pernah menggeser yang baik.
    pub fn keep_copy(&self, data_dir: &Path, now_ms: i64) -> Result<bool, StoreError> {
        let binding = crate::stored_binding(&self.conn)?.ok_or(StoreError::BindingMismatch)?;
        let id = &binding.workspace_id;
        let newest = local_copies(data_dir, id)?.into_iter().find(|copy| copy.kind == CopyKind::Automatic);
        if newest.is_some_and(|copy| (0..EVERY_MS).contains(&(now_ms - copy.at_ms))) {
            return Ok(false);
        }
        if !self.audit_intact()? {
            return Err(StoreError::AuditBroken);
        }
        shelve(data_dir, id, now_ms, |part| self.copy_into(part, &binding))?;
        Ok(true)
    }

    fn copy_into(&self, folder: &Path, binding: &Binding) -> Result<(), StoreError> {
        let head = self.head()?;
        self.snapshot_to(&folder.join(DATABASE))?;
        copy_artifacts(&self.artifacts, &folder.join("artifacts"))?;
        let copy = Self::at(&folder.join(DATABASE), same_key(&self.key), binding)?;
        verify(&copy)?;
        if copy.head()?.sequence < head.sequence { Err(StoreError::DamagedRow) } else { Ok(()) }
    }
}

/// Artefak tidak pernah berubah sesudah ditulis, dan nama selain UUID adalah penulisan yang terhenti.
fn copy_artifacts(from: &Path, to: &Path) -> Result<(), StoreError> {
    connection::prepare_dir(to)?;
    for name in names(from)?.iter().filter(|name| is_uuid(name)) {
        let mut out = connection::create_private(&to.join(name))?;
        let written = copy_hashed(&mut File::open(from.join(name))?, &mut out)?;
        out.sync_all()?;
        if copy_hashed(&mut File::open(to.join(name))?, &mut std::io::sink())? != written {
            return Err(StoreError::DamagedRow);
        }
    }
    Ok(())
}

impl StagedBackup {
    /// Menyiapkan sebuah salinan di perangkat ini untuk dipulihkan. Salinannya sendiri tidak berubah.
    pub fn of_copy(
        data_dir: &Path,
        vault: &dyn Vault,
        binding: &Binding,
        copy: LocalCopy,
        by: &Actor<'_>,
    ) -> Result<Self, StoreError> {
        let id = &binding.workspace_id;
        let folder = copy.folder(data_dir, id)?;
        if !fs::exists(folder.join(DATABASE))? {
            return Err(StoreError::Missing);
        }
        let key = stored_key(vault, &dek_name(id))?.ok_or(StoreError::KeyLost)?;
        let staged = Self::empty(data_dir, binding, by, key)?;
        // Salinan yang masih punya WAL dibaca lewat Backup API, supaya baris terakhirnya ikut.
        // Yang dinaikkan ke susunan sekarang hanya hasil pulihannya.
        connection::open(&folder.join(DATABASE), &staged.dek)
            .and_then(|source| connection::snapshot(&source, &staged.dek, &staged.folder.join(DATABASE)))
            .map_err(crate::backup::damaged)?;
        copy_artifacts(&folder.join("artifacts"), &staged.folder.join("artifacts"))?;
        staged.check().map_err(crate::backup::damaged)?;
        Ok(staged)
    }
}
