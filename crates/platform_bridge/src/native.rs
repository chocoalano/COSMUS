//! Desktop macOS yang sebenarnya. Tiap langkah memeriksa ulang aplikasinya sendiri, tanpa memercayai pemanggil.

use std::time::Instant;

use cosmus_approval::{
    Action, App, ApprovedStep, Control, Mark, SeenApp, SeenElement, Signer, Standing, StartedStep, standing,
};
use objc2::rc::autoreleasepool;

use crate::{
    BridgeError, Clarity, Desktop, FoundApp, OsSession, Outcome, Permission, macos, macos_apps as apps,
    macos_ax::{self, Screen},
    macos_screen::{self, Eye, Reach},
};

#[derive(Debug, Default, Clone)]
pub struct NativeDesktop {
    /// Hanya diisi tes: identitas untuk proses ini sendiri, dan penanda tangan yang terlihat di OS.
    own: Option<(App, Signer)>,
}

impl NativeDesktop {
    /// Desktop yang hanya mengenal jendela milik proses ini sendiri, dengan identitas `app` yang sekarang ditandatangani
    /// `signer`.
    #[cfg(feature = "test-support")]
    pub fn for_own_window(app: App, signer: Signer) -> Self {
        Self { own: Some((app, signer)) }
    }

    fn look(&self, app: &App) -> Option<(SeenApp, Option<i32>)> {
        let Some((own, signer)) = &self.own else { return apps::look(app) };
        let pid = i32::try_from(std::process::id()).ok();
        let seen = SeenApp { signer: Some(signer.clone()), copies: 1, is_developer_tool: false };
        (own == app).then_some((seen, pid))
    }

    /// PID aplikasi yang tepat satu, dari penanda tangan yang sama, dan tidak terlarang untuk aksi ini.
    fn verified(&self, app: &App, is_read_only: bool) -> Result<i32, BridgeError> {
        let (seen, pid) = self.look(app).ok_or(BridgeError::AppChanged)?;
        match standing(app, seen.is_developer_tool) {
            Standing::Allowed => {}
            Standing::ReadOnly if is_read_only => {}
            Standing::ReadOnly | Standing::Blocked => return Err(BridgeError::Forbidden),
        }
        if seen.copies > 1 {
            return Err(BridgeError::Ambiguous);
        }
        pid.filter(|_| seen.signer.as_ref() == Some(&app.signer)).ok_or(BridgeError::AppChanged)
    }

    fn screen(&self, app: &App, is_read_only: bool) -> Result<Screen, BridgeError> {
        let pid = self.verified(app, is_read_only)?;
        if self.permission() == Permission::Missing {
            return Err(BridgeError::PermissionMissing);
        }
        Screen::of(pid)
    }

    fn eye(&self, app: &App, is_read_only: bool) -> Result<Eye, BridgeError> {
        let pid = self.verified(app, is_read_only)?;
        if self.screen_permission() == Permission::Missing {
            return Err(BridgeError::ScreenPermissionMissing);
        }
        Ok(Eye { pid, reach: self.reach(), screen: self.screen(app, is_read_only).ok() })
    }

    fn reach(&self) -> Reach {
        #[cfg(feature = "test-support")]
        if self.own.is_some() {
            return Reach::OwnProcess;
        }
        Reach::Apps
    }

    fn act(&self, step: &StartedStep, may_go_on: &dyn Fn() -> bool) -> Result<Outcome, BridgeError> {
        let (app, action) = (&step.scope().step.target.app, &step.scope().step.action);
        let is_read_only = action.risk().is_read_only();
        if matches!(action, Action::Launch) {
            return match self.look(app) {
                Some((seen, _)) if seen.copies == 0 => {
                    if standing(app, seen.is_developer_tool) != Standing::Allowed {
                        return Err(BridgeError::Forbidden);
                    }
                    apps::launch(app, may_go_on)
                }
                // Sudah terbuka. Tidak ada yang perlu dilakukan.
                _ => self.verified(app, is_read_only).map(|_| Outcome::Verified),
            };
        }
        let before = || {
            // Selama mencari kontrolnya, aplikasi itu bisa diganti dengan yang lain.
            self.verified(app, is_read_only)?;
            if may_go_on() { Ok(()) } else { Err(BridgeError::Withdrawn) }
        };
        if action.is_on_screen() {
            self.eye(app, is_read_only)?.act(action, step.spot(), &before)
        } else {
            self.screen(app, is_read_only)?.act(action, &before)
        }
    }
}

impl Desktop for NativeDesktop {
    fn permission(&self) -> Permission {
        if self.own.is_some() { Permission::Granted } else { macos_ax::permission() }
    }

    fn request_permission(&self) {
        macos_ax::request_permission();
    }

    fn screen_permission(&self) -> Permission {
        if self.own.is_some() { Permission::Granted } else { macos_screen::permission() }
    }

    fn request_screen_permission(&self) {
        macos_screen::request_permission();
    }

    fn input_permission(&self) -> Permission {
        if self.own.is_some() { Permission::Granted } else { crate::macos_hand::permission() }
    }

    fn check_reader(&self) -> Result<Clarity, BridgeError> {
        autoreleasepool(|_| macos_screen::check_reader())
    }

    fn session(&self) -> OsSession {
        macos::os_session()
    }

    fn running(&self) -> Vec<FoundApp> {
        autoreleasepool(|_| apps::running())
    }

    fn app(&self, app: &App) -> Option<SeenApp> {
        autoreleasepool(|_| self.look(app).map(|(seen, _)| seen))
    }

    fn element(&self, app: &App, action: &Action) -> Option<SeenElement> {
        let is_read_only = action.risk().is_read_only();
        autoreleasepool(|_| {
            if action.is_on_screen() {
                self.eye(app, is_read_only).ok()?.see(action).ok()
            } else {
                self.screen(app, is_read_only).ok()?.see(action).ok()
            }
        })
    }

    fn controls(&self, app: &App) -> Result<Vec<Control>, BridgeError> {
        autoreleasepool(|_| self.screen(app, true)?.controls())
    }

    fn marks(&self, app: &App) -> Result<Vec<Mark>, BridgeError> {
        autoreleasepool(|_| self.eye(app, true)?.marks())
    }

    fn talks(&self, app: &App) -> Result<Vec<Mark>, BridgeError> {
        autoreleasepool(|_| self.eye(app, true)?.talks())
    }

    fn perform(&self, step: ApprovedStep, may_go_on: &dyn Fn() -> bool) -> Outcome {
        let Some(step) = step.start(Instant::now()) else {
            return Outcome::NotDone(BridgeError::Withdrawn);
        };
        let may_go_on =
            || step.is_current_at(Instant::now()) && self.session() == OsSession::Interactive && may_go_on();
        if !may_go_on() {
            return Outcome::NotDone(BridgeError::Withdrawn);
        }
        autoreleasepool(|_| self.act(&step, &may_go_on).unwrap_or_else(Outcome::NotDone))
    }
}
