//! Desktop dan kalender yang tidak melihat dan tidak menyentuh apa pun. Dipakai di platform tanpa adapter, dan di
//! profil yang menahan kemampuan ini.

use std::ops::Range;

use cosmus_approval::{Action, App, ApprovedStep, Control, Mark, SeenApp, SeenElement};

use crate::{
    Agenda, AgendaAccess, AgendaItem, AgendaKind, BridgeError, Clarity, Desktop, FoundApp, OsSession,
    Outcome, Permission,
};

#[derive(Debug, Default, Clone, Copy)]
pub struct Nothing;

impl Desktop for Nothing {
    fn is_supported(&self) -> bool {
        false
    }

    fn permission(&self) -> Permission {
        Permission::Missing
    }

    fn request_permission(&self) {}

    fn screen_permission(&self) -> Permission {
        Permission::Missing
    }

    fn request_screen_permission(&self) {}

    fn input_permission(&self) -> Permission {
        Permission::Missing
    }

    fn check_reader(&self) -> Result<Clarity, BridgeError> {
        Err(BridgeError::Unsupported)
    }

    fn session(&self) -> OsSession {
        crate::os_session()
    }

    fn running(&self) -> Vec<FoundApp> {
        Vec::new()
    }

    fn app(&self, _: &App) -> Option<SeenApp> {
        None
    }

    fn element(&self, _: &App, _: &Action) -> Option<SeenElement> {
        None
    }

    fn controls(&self, _: &App) -> Result<Vec<Control>, BridgeError> {
        Err(BridgeError::Unsupported)
    }

    fn marks(&self, _: &App) -> Result<Vec<Mark>, BridgeError> {
        Err(BridgeError::Unsupported)
    }

    fn talks(&self, _: &App) -> Result<Vec<Mark>, BridgeError> {
        Err(BridgeError::Unsupported)
    }

    fn perform(&self, step: ApprovedStep, _: &dyn Fn() -> bool) -> Outcome {
        drop(step);
        Outcome::NotDone(BridgeError::Unsupported)
    }
}

impl Agenda for Nothing {
    fn access(&self, _: AgendaKind) -> AgendaAccess {
        AgendaAccess::Unsupported
    }

    fn request(&self, _: AgendaKind) -> Result<(), BridgeError> {
        Err(BridgeError::Unsupported)
    }

    fn between(&self, _: AgendaKind, _: Range<i64>) -> Result<Vec<AgendaItem>, BridgeError> {
        Err(BridgeError::Unsupported)
    }
}
