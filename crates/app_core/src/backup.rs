//! Ekspor dan pemulihan cadangan. Keduanya butuh sesi yang baru diperiksa ESAS dan bukti kehadiran.

use std::{
    path::Path,
    sync::{PoisonError, atomic::Ordering},
};

use cosmus_domain::work::Ability;
use cosmus_presence::{Act, Purpose as Presence};
use cosmus_sso_client::{Confirmation, LoginAttempt, Need, SessionError, VerifiedSession};
use cosmus_storage_sqlite::{
    Continuity, LocalCopy, Restored, StagedBackup, StoreError, Workspace, local_copies,
};
use secrecy::{ExposeSecret, SecretString};

use crate::{AppError, AppService, OpenedWorkspace, actor};

impl AppService {
    /// Login ulang sebagai bukti kehadiran, untuk perangkat tanpa verifikasi OS.
    pub async fn confirm_with_login(
        &self,
        attempt: LoginAttempt,
        act: impl Into<Act>,
    ) -> Result<Confirmation, AppError> {
        Ok(self.sessions.confirm_with_login(attempt, act).await?)
    }

    pub fn decline_backup(&self) -> Result<(), AppError> {
        self.change(Ability::Backup, "backup.decline", |workspace, by| workspace.decline_backup(by))
    }

    /// Menulis cadangan workspace yang terbuka ke file pilihan pengguna. Berjalan beberapa detik.
    pub fn export_backup(
        &self,
        passphrase: &SecretString,
        destination: &Path,
        proof: Confirmation,
    ) -> Result<(), AppError> {
        let session = self.confirmed(&proof, Presence::ExportBackup)?;
        self.change(Ability::Backup, "backup.export", |_, _| Ok(()))?;
        let (id, title) = {
            let open = self.open();
            let info = &open.as_ref().ok_or(StoreError::Missing)?.info;
            (info.id.clone(), info.title.clone())
        };
        let binding = self.registry().workspace_binding(&session.principal().id, &id)?;
        // Koneksi sendiri, supaya layar dan worker tidak menunggu penulisan paket.
        let workspace = Workspace::open(&self.data_dir, &*self.vault, &binding)?;
        let made = workspace.export_backup(
            &actor(&session),
            proof.method(),
            &title,
            passphrase.expose_secret(),
            destination,
        );
        if let Some(open) = self.open().as_mut() {
            self.refresh(open)?;
        }
        Ok(made?)
    }

    /// Memulihkan workspace dari file cadangan, tanpa wewenang aktif. Berjalan beberapa detik. Workspace yang masih
    /// bisa dipakai hanya diganti bila `replace`.
    pub fn restore_backup(
        &self,
        file: &Path,
        passphrase: &SecretString,
        proof: Confirmation,
        replace: bool,
    ) -> Result<Restored, AppError> {
        let session = self.confirmed(&proof, Presence::RestoreBackup)?;
        let _one = self.restoring.lock().unwrap_or_else(PoisonError::into_inner);
        let staged = StagedBackup::read(&self.data_dir, file, passphrase.expose_secret())?;
        self.adopt(&session, proof.method(), &staged, replace)
    }

    /// Salinan ruang kerja ini di perangkat ini, yang terbaru lebih dulu.
    pub fn copies(&self, workspace_id: &str) -> Result<Vec<LocalCopy>, AppError> {
        let session = self.sessions.authorize(Need::Local)?;
        self.registry().workspace_binding(&session.principal().id, workspace_id)?;
        Ok(local_copies(&self.data_dir, workspace_id)?)
    }

    /// Mengganti isi ruang kerja dengan salah satu salinannya. Yang sekarang dipindahkan dan bisa dikembalikan.
    pub fn restore_copy(
        &self,
        workspace_id: &str,
        copy: LocalCopy,
        proof: Confirmation,
    ) -> Result<Restored, AppError> {
        let session = self.confirmed(&proof, Presence::RestoreBackup)?;
        let binding = self.registry().workspace_binding(&session.principal().id, workspace_id)?;
        let _one = self.restoring.lock().unwrap_or_else(PoisonError::into_inner);
        let by = actor(&session);
        let staged = StagedBackup::of_copy(&self.data_dir, &*self.vault, &binding, copy, &by)?;
        self.adopt(&session, proof.method(), &staged, true)
    }

    fn adopt(
        &self,
        session: &VerifiedSession,
        method: &str,
        staged: &StagedBackup,
        replace: bool,
    ) -> Result<Restored, AppError> {
        // Penanda yang dibaca sebelum ini milik data yang akan diganti.
        self.anchors.fetch_add(1, Ordering::AcqRel);
        self.anchored().clear();
        {
            let mut open = self.open();
            if open.as_ref().is_some_and(|open| open.info.id == staged.workspace_id()) {
                *open = None;
            }
        }
        let by = actor(session);
        let restored =
            self.registry().adopt_backup(&self.data_dir, &*self.vault, &by, method, staged, replace);
        match &restored {
            Ok(_) => self.journal.note(session.now_ms(), "workspace.restored"),
            Err(_) => self.journal.failure(session.now_ms(), "workspace.restored", "STORAGE_UNAVAILABLE"),
        }
        Ok(restored?)
    }

    /// Melanjutkan dengan data yang lebih lama dari yang terakhir dipakai di sini. Semua izinnya dimatikan dulu.
    pub fn open_older(&self, workspace_id: &str, proof: Confirmation) -> Result<OpenedWorkspace, AppError> {
        let session = self.confirmed(&proof, Presence::RestoreBackup)?;
        let binding = self.registry().workspace_binding(&session.principal().id, workspace_id)?;
        {
            let _one = self.restoring.lock().unwrap_or_else(PoisonError::into_inner);
            let workspace = Workspace::open(&self.data_dir, &*self.vault, &binding)?;
            workspace.role_of(&session.principal().id)?.ok_or(StoreError::Missing)?;
            if workspace.continuity(&*self.vault)? != Continuity::Broken {
                return Err(StoreError::InvalidState.into());
            }
            self.anchors.fetch_add(1, Ordering::AcqRel);
            self.anchored().clear();
            workspace.accept_older(&actor(&session), proof.method())?;
            workspace.anchor(&*self.vault, session.now_ms())?;
        }
        self.journal.note(session.now_ms(), "workspace.older_accepted");
        self.open_workspace(workspace_id)
    }

    /// Menghapus ruang kerja yang sedang terbuka dari perangkat ini, bersama kunci dan salinannya. `name` diketik
    /// pengguna. File cadangan yang pernah diekspor tidak ikut terhapus.
    pub fn delete_workspace(
        &self,
        workspace_id: &str,
        name: &str,
        proof: Confirmation,
    ) -> Result<(), AppError> {
        let session = self.confirmed(&proof, Act::on(Presence::DeleteWorkspace, workspace_id))?;
        self.change(Ability::Backup, "workspace.delete", |_, _| Ok(()))?;
        let (now_ms, by) = (session.now_ms(), actor(&session));
        {
            let mut open = self.open();
            let current = open.as_ref().filter(|open| open.info.id == workspace_id);
            let current = current.ok_or(StoreError::Missing)?;
            // Akibat langkah yang sedang dikirim harus sempat dicatat dan dilihat orangnya.
            let is_busy = !current.running.is_empty() || current.workspace.is_automating()?;
            if is_busy {
                return Err(StoreError::InvalidState.into());
            }
            self.registry().delete_workspace(&by, proof.method(), workspace_id, name)?;
            *open = None;
        }
        let _one = self.restoring.lock().unwrap_or_else(PoisonError::into_inner);
        self.forget_workspace(workspace_id);
        self.journal.note(now_ms, "workspace.deleted");
        self.finish_deletions(now_ms);
        Ok(())
    }

    /// Penanda yang dibaca sebelum ini tidak boleh ditulis lagi sesudah ruang kerjanya dihapus.
    pub(crate) fn forget_workspace(&self, id: &str) {
        self.anchors.fetch_add(1, Ordering::AcqRel);
        self.anchored().remove(id);
        self.drop_leftovers(id);
    }

    /// Menyelesaikan penghapusan ruang kerja. Yang gagal dicoba lagi saat aplikasi dibuka berikutnya, dan kuncinya
    /// sudah lebih dulu hilang.
    pub(crate) fn finish_deletions(&self, now_ms: i64) {
        if self.registry().finish_deletions(&self.data_dir, &*self.vault, now_ms).is_err() {
            self.journal.failure(now_ms, "workspace.delete_unfinished", "STORAGE_UNAVAILABLE");
        }
    }

    /// Memasukkan ruang kerja di perangkat ini yang belum ada di daftar, misalnya sesudah daftarnya dibuat ulang.
    pub fn find_workspaces(&self) -> Result<Vec<String>, AppError> {
        let session = self.sessions.authorize(Need::Fresh)?;
        Ok(self.registry().find_workspaces(&self.data_dir, &*self.vault, &actor(&session))?)
    }

    pub(crate) fn confirmed(
        &self,
        proof: &Confirmation,
        act: impl Into<Act>,
    ) -> Result<VerifiedSession, AppError> {
        self.settle();
        let session = self.sessions.authorize(Need::Fresh)?;
        if proof.is_for(act) { Ok(session) } else { Err(SessionError::ProofRefused.into()) }
    }
}
