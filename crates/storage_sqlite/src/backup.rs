//! Paket cadangan satu workspace. Formatnya ada di `docs/03-database.md` bagian "Format cadangan".

use std::{
    fs::{self, File},
    io::{ErrorKind, Read, Write},
    path::{Path, PathBuf},
};

use cosmus_domain::new_id;
use cosmus_secure_store::{
    DataKey, KeyError, PASSPHRASE_CHARS, Vault, Zeroizing, open_with_passphrase, put_key,
    seal_with_passphrase, stored_key,
};
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};

use crate::{
    Actor, Binding, Continuity, Outcome, Registry, StoreError, WORKSPACE_MIGRATIONS, Workspace,
    audit::Entry,
    connection,
    copies::{names, replaced_folder},
    dek_name, hex, is_uuid, same_key,
    work::Finish,
    workspaces::{free_slug, has_access},
};

const STAGING: &str = "pemulihan";
const FOUND: &str = "Ruang kerja pulihan";
const MAGIC: &[u8; 8] = b"COSMUSB1";
pub(crate) const DATABASE: &str = "workspace.db";
/// Cukup untuk sekitar seratus ribu artefak.
const HEADER_BYTES: u32 = 16 * 1024 * 1024;
/// Bukti kehadiran langsung dipakai, jadi masa berlakunya hanya dicatat.
const PROOF_LIFE_MS: i64 = 300_000;
const PROOF_SUBJECT: &str = "workspace";
const EXPORT: &str = "backup.export";
const RESTORED: &str = "workspace.restored";
const OLDER_ACCEPTED: &str = "workspace.older_accepted";
const KEY_RECOVERED: &str = "workspace.key_recovered";

/// Yang dilakukan sebuah pemulihan.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Restored {
    pub workspace_id: String,
    /// Kunci dari cadangan membuka data yang sudah ada di sini. Data itu lebih baru, jadi tetap dipakai.
    pub kept_newer: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackupState {
    /// Belum pernah dibuat dan belum ditolak, jadi pengguna masih diingatkan.
    None,
    Declined,
    Made {
        at_ms: i64,
    },
}

/// Isi kepala paket sesudah DEK. Seluruhnya terkunci dengan passphrase.
#[derive(Serialize, Deserialize)]
struct Manifest {
    workspace_id: String,
    issuer: String,
    tenant_id: String,
    title: String,
    created_by: String,
    created_at_ms: i64,
    files: Vec<Item>,
}

#[derive(Serialize, Deserialize)]
struct Item {
    name: String,
    bytes: u64,
    sha256: String,
}

impl Workspace {
    pub fn backup_state(&self) -> Result<BackupState, StoreError> {
        let row = self.conn.query_row(
            "SELECT backup_state, backed_up_at_ms FROM workspace_preferences",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get(1)?)),
        )?;
        Ok(match (row.0.as_str(), row.1) {
            ("made", Some(at_ms)) => BackupState::Made { at_ms },
            ("declined", _) => BackupState::Declined,
            _ => BackupState::None,
        })
    }

    /// Pengguna sadar melanjutkan tanpa cadangan.
    pub fn decline_backup(&self, by: &Actor<'_>) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "UPDATE workspace_preferences SET backup_state = 'declined' WHERE backup_state = 'none'",
            [],
        )?;
        self.audit(&tx, Some(by), by.now_ms, about_backup("backup.decline", Outcome::Allowed))?;
        tx.commit()?;
        Ok(())
    }

    /// Menulis paket ke `destination`, yang dipilih pengguna di dialog simpan. File lama baru diganti setelah paket
    /// yang baru lengkap. `proof_method` berasal dari bukti kehadiran yang sudah diperiksa.
    pub fn export_backup(
        &self,
        by: &Actor<'_>,
        proof_method: &str,
        title: &str,
        passphrase: &str,
        destination: &Path,
    ) -> Result<(), StoreError> {
        if !is_strong(passphrase) {
            return Err(StoreError::WeakPassphrase);
        }
        if !self.audit_intact()? {
            return Err(StoreError::AuditBroken);
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT INTO presence_proofs (id, principal_id, session_id, method, purpose, subject_id, verified_at_ms, \
             expires_at_ms) VALUES (?1, ?2, ?3, ?4, 'export_backup', ?5, ?6, ?7)",
            params![
                new_id(),
                by.principal_id,
                by.session_id,
                proof_method,
                PROOF_SUBJECT,
                by.now_ms,
                by.now_ms + PROOF_LIFE_MS
            ],
        )?;
        self.audit(&tx, Some(by), by.now_ms, about_backup(EXPORT, Outcome::Allowed))?;
        tx.commit()?;

        let part = destination.with_added_extension(format!("{}.part", new_id()));
        let copy = self.artifacts.with_file_name("ekspor.db");
        // Paketnya dibuka lagi seperti saat dipulihkan, karena cadangan yang tidak bisa dibaca bukan cadangan.
        let trial = self.artifacts.with_file_name("periksa");
        let made = self.pack(by, title, passphrase, &copy, &part).and_then(|()| {
            drop(StagedBackup::read_into(&trial, &part, passphrase)?);
            Ok(fs::rename(&part, destination)?)
        });
        remove_file(&copy)?;
        if made.is_err() {
            // Alasan kegagalan yang pertama lebih berguna daripada kegagalan bersih-bersihnya.
            let _ = remove_file(&part);
            self.audit(&self.conn, Some(by), by.now_ms, about_backup(EXPORT, Outcome::Failed))?;
            return made;
        }
        self.conn.execute(
            "UPDATE workspace_preferences SET backup_state = 'made', backed_up_at_ms = ?1",
            [by.now_ms],
        )?;
        Ok(())
    }

    fn pack(
        &self,
        by: &Actor<'_>,
        title: &str,
        passphrase: &str,
        copy: &Path,
        part: &Path,
    ) -> Result<(), StoreError> {
        remove_file(copy)?;
        connection::snapshot(&self.conn, &self.key, copy)?;
        let mut sources = vec![(DATABASE.to_owned(), copy.to_owned())];
        match fs::read_dir(&self.artifacts) {
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            entries => {
                for entry in entries? {
                    // Selain UUID hanya ada `.part` dari penulisan yang terhenti.
                    let name = entry?.file_name().into_string().unwrap_or_default();
                    if is_uuid(&name) {
                        sources.push((format!("artifacts/{name}"), self.artifacts.join(name)));
                    }
                }
            }
        }
        let mut files = Vec::new();
        for (name, path) in &sources {
            let (bytes, sha256) = copy_hashed(&mut File::open(path)?, &mut std::io::sink())?;
            files.push(Item { name: name.clone(), bytes, sha256 });
        }
        let binding = crate::stored_binding(&self.conn)?.ok_or(StoreError::BindingMismatch)?;
        let manifest = Manifest {
            workspace_id: binding.workspace_id,
            issuer: binding.issuer,
            tenant_id: binding.tenant_id,
            title: title.to_owned(),
            created_by: by.principal_id.to_owned(),
            created_at_ms: by.now_ms,
            files,
        };
        let mut head = Zeroizing::new(self.key.expose().to_vec());
        serde_json::to_writer(&mut *head, &manifest).map_err(|_| StoreError::DamagedRow)?;
        let sealed = seal_with_passphrase(passphrase, MAGIC, &head)?;
        let length = u32::try_from(sealed.len())
            .ok()
            .filter(|length| *length <= HEADER_BYTES)
            .ok_or(StoreError::BackupTooLarge)?;

        let mut out = connection::create_private(part)?;
        out.write_all(MAGIC)?;
        out.write_all(&length.to_be_bytes())?;
        out.write_all(&sealed)?;
        for (_, path) in &sources {
            copy_hashed(&mut File::open(path)?, &mut out)?;
        }
        out.sync_all()?;
        Ok(())
    }

    /// Melanjutkan dengan data yang lebih lama dari yang terakhir dipakai di sini, seperti memulihkannya dari cadangan.
    pub fn accept_older(&self, by: &Actor<'_>, proof_method: &str) -> Result<(), StoreError> {
        self.strip_authority(by, OLDER_ACCEPTED, proof_method)
    }

    /// Mematikan semua yang bisa menghasilkan efek tanpa pertanyaan baru. Datanya tetap ada.
    fn strip_authority(&self, by: &Actor<'_>, action: &str, proof_method: &str) -> Result<(), StoreError> {
        self.recover_runs(by.now_ms)?;
        self.close_flows(by.now_ms)?;
        self.close_vigils("restored", by.now_ms)?;
        let tx = self.conn.unchecked_transaction()?;
        let queued: Vec<String> = tx
            .prepare("SELECT id FROM task_runs WHERE status = 'queued'")?
            .query_map([], |row| row.get(0))?
            .collect::<Result<_, _>>()?;
        for id in queued {
            self.close_queued(&tx, &id, &Finish::Cancelled, by.now_ms)?;
        }
        tx.execute_batch(
            "UPDATE workspace_preferences SET egress_mode = 'local_only', cloud_proof_id = NULL;
             UPDATE model_profiles SET active = 0 WHERE route = 'cloud';
             UPDATE automation_targets SET enabled = 0, reads_on_request = 0;
             UPDATE automation_workflows SET state = 'draft', active_version_id = NULL WHERE state = 'active';
             UPDATE schedules SET state = 'paused', next_due_ms = NULL WHERE state = 'active';
             UPDATE tasks SET starts_for = NULL WHERE starts_for IS NOT NULL AND deleted_at_ms IS NULL;
             UPDATE notification_sources SET state = 'disabled';
             UPDATE notification_rules SET enabled = 0;
             UPDATE telegram_connections SET state = 'disabled';
             DELETE FROM recording_settings;
             DELETE FROM chat_orders;
             DELETE FROM chat_replies;
             DELETE FROM chat_managers;
             DELETE FROM chat_buttons;
             UPDATE telegram_pairings SET state = 'revoked', grant_read_approval = 0;
             DELETE FROM telegram_callback_grants;
             UPDATE telegram_outbox SET status = CASE status WHEN 'sending' THEN 'unknown' ELSE 'cancelled' END
               WHERE status IN ('queued','sending');",
        )?;
        tx.execute(
            "UPDATE egress_approvals SET revoked_at_ms = ?1 WHERE revoked_at_ms IS NULL",
            [by.now_ms],
        )?;
        let details = json!({ "proof": proof_method });
        let entry = Entry { action, subject: ("workspace", None), outcome: Outcome::Allowed, details };
        self.audit(&tx, Some(by), by.now_ms, entry)?;
        tx.commit()?;
        Ok(())
    }
}

/// Paket yang sudah dibuka dan diperiksa di folder sementara. Foldernya dihapus bila tidak jadi dipakai.
pub struct StagedBackup {
    pub(crate) folder: PathBuf,
    manifest: Manifest,
    binding: Binding,
    pub(crate) dek: DataKey,
}

impl Drop for StagedBackup {
    fn drop(&mut self) {
        // Sisa yang gagal dihapus dibersihkan pada pemulihan berikutnya, dan isinya tetap terenkripsi.
        let _ = fs::remove_dir_all(&self.folder);
    }
}

impl StagedBackup {
    pub fn workspace_id(&self) -> &str {
        &self.binding.workspace_id
    }

    /// Salinan di perangkat ini tidak menyimpan nama ruang kerjanya.
    fn title(&self, workspace: &Workspace) -> Result<String, StoreError> {
        if self.manifest.title.is_empty() { found_title(workspace) } else { Ok(self.manifest.title.clone()) }
    }

    /// Membuka paket dan memeriksa ukuran, digest, skema, relasi, serta rantai auditnya. Belum mengubah apa pun di
    /// luar folder sementara.
    pub fn read(data_dir: &Path, file: &Path, passphrase: &str) -> Result<Self, StoreError> {
        Self::read_into(&data_dir.join(STAGING), file, passphrase)
    }

    /// Folder sementara yang kosong untuk sebuah salinan.
    pub(crate) fn empty(
        data_dir: &Path,
        binding: &Binding,
        by: &Actor<'_>,
        dek: DataKey,
    ) -> Result<Self, StoreError> {
        let manifest = Manifest {
            workspace_id: binding.workspace_id.clone(),
            issuer: binding.issuer.clone(),
            tenant_id: binding.tenant_id.clone(),
            title: String::new(),
            created_by: by.principal_id.to_owned(),
            created_at_ms: by.now_ms,
            files: Vec::new(),
        };
        Self::at(&data_dir.join(STAGING), manifest, dek)
    }

    fn at(folder: &Path, manifest: Manifest, dek: DataKey) -> Result<Self, StoreError> {
        match fs::remove_dir_all(folder) {
            Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        connection::prepare_dir(folder)?;
        let binding = Binding {
            workspace_id: manifest.workspace_id.clone(),
            issuer: manifest.issuer.clone(),
            tenant_id: manifest.tenant_id.clone(),
        };
        Ok(Self { folder: folder.to_owned(), manifest, binding, dek })
    }

    fn read_into(folder: &Path, file: &Path, passphrase: &str) -> Result<Self, StoreError> {
        // Selain file biasa, pembacaan bisa menggantung, misalnya pada pipa.
        if !file.metadata()?.is_file() {
            return Err(StoreError::BackupRefused);
        }
        let mut file = File::open(file)?;
        let mut left = file.metadata()?.len();
        let mut start = [0; 12];
        file.read_exact(&mut start).map_err(cut_short)?;
        let (magic, length) = start.split_at(MAGIC.len());
        let length = u32::from_be_bytes(length.try_into().expect("empat byte sesudah penanda"));
        left = left.checked_sub(12 + u64::from(length)).ok_or(StoreError::BackupRefused)?;
        if magic != MAGIC || length > HEADER_BYTES {
            return Err(StoreError::BackupRefused);
        }
        let mut sealed = vec![0; length as usize];
        file.read_exact(&mut sealed).map_err(cut_short)?;
        let head = open_with_passphrase(passphrase, MAGIC, &sealed).map_err(|_| StoreError::BackupRefused)?;
        let (dek, manifest) = head.split_first_chunk::<32>().ok_or(StoreError::BackupRefused)?;
        let manifest: Manifest = serde_json::from_slice(manifest).map_err(|_| StoreError::BackupRefused)?;

        let names: Vec<&str> = manifest.files.iter().map(|item| item.name.as_str()).collect();
        let has_known_names = names.first() == Some(&DATABASE)
            && names[1..].iter().all(|name| name.strip_prefix("artifacts/").is_some_and(is_uuid));
        let total = manifest.files.iter().try_fold(0_u64, |sum, item| sum.checked_add(item.bytes));
        if !is_uuid(&manifest.workspace_id) || !has_known_names || total != Some(left) {
            return Err(StoreError::BackupRefused);
        }

        let staged = Self::at(folder, manifest, DataKey::from_bytes(*dek))?;
        connection::prepare_dir(&staged.folder.join("artifacts"))?;
        for item in &staged.manifest.files {
            let mut out = connection::create_private(&staged.folder.join(&item.name))?;
            let (bytes, sha256) = copy_hashed(&mut (&mut file).take(item.bytes), &mut out)?;
            if bytes != item.bytes || sha256 != item.sha256 {
                return Err(StoreError::BackupRefused);
            }
            out.sync_all()?;
        }
        staged.check().map_err(damaged)?;
        Ok(staged)
    }

    fn open(&self) -> Result<Workspace, StoreError> {
        Workspace::at(&self.folder.join(DATABASE), same_key(&self.dek), &self.binding)
    }

    pub(crate) fn check(&self) -> Result<(), StoreError> {
        verify(&self.open()?)
    }
}

/// Memeriksa halaman, relasi, skema, dan rantai audit sebuah salinan.
pub(crate) fn verify(workspace: &Workspace) -> Result<(), StoreError> {
    let conn = &workspace.conn;
    let answer: String = conn.query_row("PRAGMA integrity_check(1)", [], |row| row.get(0))?;
    let has_broken_pages = conn.prepare("PRAGMA cipher_integrity_check")?.exists([])?;
    let has_broken_links = conn.prepare("PRAGMA foreign_key_check")?.exists([])?;
    let expected = Connection::open_in_memory()?;
    connection::migrate(&expected, WORKSPACE_MIGRATIONS)?;
    // Skema yang dilonggarkan akan menghapus lapis kedua di docs/06-security.md tanpa terlihat.
    let is_whole = answer == "ok"
        && !has_broken_pages
        && !has_broken_links
        && schema(conn)? == schema(&expected)?
        && workspace.audit_intact()?;
    if is_whole { Ok(()) } else { Err(StoreError::BackupRefused) }
}

impl Registry {
    /// Memasang salinan yang sudah diperiksa sebagai workspace di perangkat ini, tanpa wewenang aktif. Workspace yang
    /// masih bisa dipakai hanya diganti bila `replace`. Data lama selalu dipindahkan, tidak dihapus.
    pub fn adopt_backup(
        &self,
        data_dir: &Path,
        vault: &dyn Vault,
        by: &Actor<'_>,
        proof_method: &str,
        staged: &StagedBackup,
        replace: bool,
    ) -> Result<Restored, StoreError> {
        let (binding, id) = (&staged.binding, staged.binding.workspace_id.as_str());
        if staged.manifest.created_by != by.principal_id {
            return Err(StoreError::BackupNotYours);
        }
        if !has_access(&self.conn, by.principal_id, &binding.issuer, &binding.tenant_id)? {
            return Err(StoreError::TenantAccessLost);
        }
        let target = data_dir.join("workspaces").join(id);
        let stored = match stored_key(vault, &dek_name(id)) {
            Err(KeyError::Corrupt) => None,
            stored => stored?,
        };
        let has_data = fs::exists(target.join(DATABASE))?;
        let is_owner = |workspace: &Workspace| -> Result<bool, StoreError> {
            Ok(workspace.role_of(by.principal_id)?.as_deref() == Some("owner"))
        };
        let opens_with = |key: DataKey| {
            let current = Workspace::at(&target.join(DATABASE), key, binding).ok()?;
            verify(&current).is_ok().then_some(current)
        };
        if has_data && !replace {
            let current = stored.as_ref().and_then(|key| opens_with(same_key(key)));
            if current.is_some_and(|current| {
                self.has_route(id).unwrap_or(true)
                    && !matches!(current.continuity(vault), Ok(Continuity::Broken))
            }) {
                return Err(StoreError::AlreadyExists);
            }
        }

        let workspace = staged.open()?;
        if !is_owner(&workspace)? {
            return Err(StoreError::BackupNotYours);
        }
        let is_unlocked = stored.as_ref().is_some_and(|key| key.expose() == staged.dek.expose());
        if has_data
            && !replace
            && !is_unlocked
            && let Some(current) = opens_with(same_key(&staged.dek))
            && is_owner(&current)?
        {
            current.strip_authority(by, KEY_RECOVERED, proof_method)?;
            self.keep_key(vault, id, &staged.dek, by.now_ms)?;
            current.anchor(vault, by.now_ms)?;
            self.route(by, binding, &staged.title(&current)?, KEY_RECOVERED, proof_method)?;
            return Ok(Restored { workspace_id: id.to_owned(), kept_newer: true });
        }
        workspace.strip_authority(by, RESTORED, proof_method)?;
        // Gambarnya tidak ikut cadangan.
        workspace.conn.execute("DELETE FROM recording_frames", [])?;

        self.keep_key(vault, id, &staged.dek, by.now_ms)?;
        // Proses yang mati sesudah ini menemukan folder lama tidak cocok dengan penandanya, lalu memulihkannya lagi.
        workspace.anchor(vault, by.now_ms)?;
        let title = staged.title(&workspace)?;
        drop(workspace);
        connection::prepare_dir(&data_dir.join("workspaces"))?;
        if fs::exists(&target)? {
            fs::rename(&target, replaced_folder(data_dir, id, by.now_ms)?)?;
        }
        fs::rename(&staged.folder, &target)?;

        // Rutenya terakhir, sehingga proses yang mati di atas tidak meninggalkan workspace kosong di daftar.
        self.route(by, binding, &title, RESTORED, proof_method)?;
        Ok(Restored { workspace_id: id.to_owned(), kept_newer: false })
    }

    fn has_route(&self, id: &str) -> Result<bool, StoreError> {
        let known = "SELECT 1 FROM workspaces WHERE id = ?1 AND status <> 'archived'";
        Ok(self.conn.prepare(known)?.exists([id])?)
    }

    /// Foldernya mungkin masih ada bila penghapusannya terhenti, dan tidak boleh muncul lagi.
    fn is_deleted(&self, id: &str) -> Result<bool, StoreError> {
        let deleted = "SELECT 1 FROM workspaces WHERE id = ?1 AND deleted_at_ms IS NOT NULL";
        Ok(self.conn.prepare(deleted)?.exists([id])?)
    }

    /// Menyimpan kunci sebuah workspace. Isi vault yang berbeda dipindahkan, karena data lama mungkin membutuhkannya.
    fn keep_key(&self, vault: &dyn Vault, id: &str, key: &DataKey, now_ms: i64) -> Result<(), StoreError> {
        let name = dek_name(id);
        if matches!(stored_key(vault, &name), Ok(Some(stored)) if stored.expose() == key.expose()) {
            return Ok(());
        }
        if let Some(old) = vault.read(&name).map_err(|_| StoreError::VaultUnavailable)? {
            let moved =
                vault.write(&format!("{name}.lama-{now_ms}"), &old).and_then(|()| vault.delete(&name));
            moved.map_err(|_| StoreError::VaultUnavailable)?;
        }
        Ok(put_key(vault, &name, key)?)
    }

    /// Workspace di folder data yang belum ada di daftar, dan memang berisi akun ini sebagai anggota aktif di
    /// organisasi yang memberinya akses. Dipakai sesudah registry hilang atau rusak.
    pub fn find_workspaces(
        &self,
        data_dir: &Path,
        vault: &dyn Vault,
        by: &Actor<'_>,
    ) -> Result<Vec<String>, StoreError> {
        let mut found = Vec::new();
        for id in names(&data_dir.join("workspaces"))?.iter().filter(|name| is_uuid(name)) {
            if self.has_route(id)? || self.is_deleted(id)? {
                continue;
            }
            let Ok(Some(key)) = stored_key(vault, &dek_name(id)) else { continue };
            let path = crate::workspace_path(data_dir, id)?;
            // Yang tidak bisa dibaca dilewati, supaya satu yang rusak tidak menyembunyikan yang lain.
            let Ok(Some(binding)) = Workspace::binding_at(&path, &key) else { continue };
            if binding.workspace_id != *id
                || !has_access(&self.conn, by.principal_id, &binding.issuer, &binding.tenant_id)?
            {
                continue;
            }
            let Ok(workspace) = Workspace::at(&path, key, &binding) else { continue };
            if !matches!(workspace.role_of(by.principal_id), Ok(Some(_))) {
                continue;
            }
            let title = found_title(&workspace)?;
            self.route(by, &binding, &title, "workspace.found", "none")?;
            found.push(title);
        }
        Ok(found)
    }

    fn route(
        &self,
        by: &Actor<'_>,
        binding: &Binding,
        title: &str,
        action: &str,
        proof_method: &str,
    ) -> Result<(), StoreError> {
        let id = binding.workspace_id.as_str();
        let tx = self.conn.unchecked_transaction()?;
        let slug = free_slug(&tx, &binding.issuer, &binding.tenant_id, title)?;
        tx.execute(
            "INSERT INTO workspaces (id, issuer, tenant_id, slug, title, dek_ref, status, created_at_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'active', ?7) ON CONFLICT (id) DO UPDATE SET status = 'active', \
             title = CASE WHEN deleted_at_ms IS NULL THEN title ELSE excluded.title END, \
             slug = CASE WHEN deleted_at_ms IS NULL THEN slug ELSE excluded.slug END, \
             deleted_at_ms = NULL, cleared_at_ms = NULL",
            params![id, binding.issuer, binding.tenant_id, slug, title, dek_name(id), by.now_ms],
        )?;
        tx.execute(
            "INSERT INTO workspace_access (workspace_id, issuer, tenant_id, principal_id, created_at_ms) \
             VALUES (?1, ?2, ?3, ?4, ?5) ON CONFLICT DO NOTHING",
            params![id, binding.issuer, binding.tenant_id, by.principal_id, by.now_ms],
        )?;
        let details = json!({ "workspace_id": id, "proof": proof_method });
        self.record(
            &tx,
            Some(by.principal_id),
            Some(by.session_id),
            action,
            Outcome::Allowed,
            details,
            by.now_ms,
        )?;
        tx.commit()?;
        Ok(())
    }
}

/// Nama ruang kerja hanya ada di registry, jadi proyek pertamanya yang dipakai untuk mengenalinya.
fn found_title(workspace: &Workspace) -> Result<String, StoreError> {
    let first = workspace.projects()?.into_iter().next();
    Ok(first.map_or_else(
        || FOUND.to_owned(),
        |project| format!("{FOUND}: {}", project.name.chars().take(120).collect::<String>()),
    ))
}

/// Minimal dua belas karakter dan tidak hanya mengulang beberapa huruf.
pub fn is_strong(passphrase: &str) -> bool {
    let mut seen: Vec<char> = passphrase.chars().collect();
    let length = seen.len();
    seen.sort_unstable();
    seen.dedup();
    length >= PASSPHRASE_CHARS && seen.len() >= 5
}

fn about_backup(action: &str, outcome: Outcome) -> Entry<'_> {
    Entry { action, subject: ("workspace", None), outcome, details: json!({}) }
}

fn schema(conn: &Connection) -> Result<Vec<(String, Option<String>)>, StoreError> {
    let mut statement = conn.prepare("SELECT name, sql FROM sqlite_master ORDER BY name")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

pub(crate) fn copy_hashed(from: &mut impl Read, to: &mut impl Write) -> Result<(u64, String), StoreError> {
    let (mut digest, mut total, mut buffer) = (Sha256::new(), 0, vec![0; 64 * 1024]);
    loop {
        let read = from.read(&mut buffer)?;
        if read == 0 {
            return Ok((total, hex(&digest.finalize())));
        }
        digest.update(&buffer[..read]);
        to.write_all(&buffer[..read])?;
        total += read as u64;
    }
}

fn remove_file(path: &Path) -> Result<(), StoreError> {
    match fs::remove_file(path) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn cut_short(error: std::io::Error) -> StoreError {
    if error.kind() == ErrorKind::UnexpectedEof { StoreError::BackupRefused } else { error.into() }
}

/// Isi yang tidak bisa dibaca berarti paketnya rusak. Kegagalan perangkat ini sendiri tetap disebut apa adanya.
pub(crate) fn damaged(error: StoreError) -> StoreError {
    match error {
        StoreError::WrongKey
        | StoreError::NotEncrypted
        | StoreError::BindingMismatch
        | StoreError::DamagedRow => StoreError::BackupRefused,
        StoreError::Database(error) if error.sqlite_error_code() != Some(rusqlite::ErrorCode::DiskFull) => {
            StoreError::BackupRefused
        }
        other => other,
    }
}
