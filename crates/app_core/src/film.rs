//! Rekam layar: gambar jendela aplikasinya selama sesi Kendali AI yang disetujui untuk direkam. Rekamannya tersegel di
//! ruang kerja, dan tidak pernah dikirim ke model, Telegram, atau agen coding. Aturannya di `docs/06-security.md` bagian
//! "Rekam layar".

use std::future;

use cosmus_approval::Stop;
use cosmus_domain::{automation::ActionKey, film::FRAME_EVERY, work::Ability};
use cosmus_sso_client::Need;
use cosmus_storage_sqlite::{AppGrant, Frame, StoreError};
use sha2::{Digest, Sha256};
use tokio::time::sleep;
use zeroize::Zeroizing;

use crate::{
    AppError, AppService,
    control::{Drive, UNSAVED},
    flows::grant_of,
};

/// Apakah sebuah sesi akan direkam, menurut yang berlaku saat persetujuannya disiapkan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recording {
    Off,
    On,
    /// Aplikasinya belum diizinkan untuk dilihat layarnya.
    AppNotSeen,
    /// Izin Perekaman Layar dari OS belum ada.
    PermissionMissing,
}

impl AppService {
    /// Berlaku untuk seluruh ruang kerja. Mematikannya juga menghentikan rekaman yang sedang berjalan.
    pub fn set_records(&self, is_on: bool) -> Result<(), AppError> {
        let action = if is_on { "film.on" } else { "film.off" };
        self.change(Ability::Automate, action, |workspace, by| workspace.set_records(by, is_on))
    }

    /// Satu gambar rekaman, mulai dari 1.
    pub fn film_frame(&self, run_id: &str, number: usize) -> Result<Frame, AppError> {
        self.settle();
        self.sessions.authorize(Need::Local)?;
        Ok(self.open().as_ref().ok_or(StoreError::Missing)?.workspace.frame(run_id, number)?)
    }

    pub fn remove_film(&self, run_id: &str) -> Result<(), AppError> {
        self.change(Ability::Automate, "film.remove", |workspace, by| workspace.remove_film(by, run_id))
    }

    pub(crate) fn recording(&self, grant: &AppGrant) -> Result<Recording, AppError> {
        let is_on = self.open().as_ref().ok_or(StoreError::Missing)?.workspace.records()?;
        Ok(if !is_on {
            Recording::Off
        } else if !grant.allowed.contains(&ActionKey::ScreenRead) {
            Recording::AppNotSeen
        } else if !self.has_screen_permission() {
            Recording::PermissionMissing
        } else {
            Recording::On
        })
    }

    /// Tidak pernah selesai, supaya rekaman yang berhenti tidak mengakhiri sesinya.
    pub(crate) async fn film(&self, drive: &Drive<'_>) {
        if drive.control.mandate.is_recorded {
            self.keep_filming(drive).await;
        }
        future::pending().await
    }

    /// Berakhir saat rekamannya penuh atau tidak bisa disimpan.
    async fn keep_filming(&self, drive: &Drive<'_>) {
        let run_id = &drive.job.run_id;
        let mut last = None;
        loop {
            if self.may_film(drive)
                && let app = drive.control.mandate.target.app.clone()
                && let Ok(Ok(picture)) = self.on_desktop(move |desktop| desktop.picture(&app)).await
            {
                let picture = Zeroizing::new(picture);
                let digest = Sha256::digest(&*picture);
                // Selama jendelanya digambar, sesinya bisa dihentikan atau izinnya dicabut.
                if last != Some(digest) && self.may_film(drive) {
                    let kept = self.within(drive.workspace_id, |open, now_ms| {
                        open.workspace.keep_frame(run_id, &picture, now_ms)
                    });
                    match kept {
                        Ok(true) => last = Some(digest),
                        Ok(false) => return,
                        Err(_) => {
                            self.journal.run(self.now_ms(), "film.unsaved", run_id, Some(UNSAVED));
                            return;
                        }
                    }
                }
            }
            sleep(FRAME_EVERY).await;
        }
    }

    fn may_film(&self, drive: &Drive<'_>) -> bool {
        let control = drive.control;
        let target = &control.mandate.target;
        let is_allowed = self.within(drive.workspace_id, |open, _| {
            let grant = grant_of(&open.workspace, &target.id)?;
            Ok(open.workspace.records()?
                && grant.is_enabled
                && grant.version == target.grant_version
                && grant.allowed.contains(&ActionKey::ScreenRead))
        });
        self.automation_stop() == (Stop { is_engaged: false, epoch: control.epoch })
            && self.is_attended()
            && self.has_screen_permission()
            && is_allowed.unwrap_or(false)
    }
}
