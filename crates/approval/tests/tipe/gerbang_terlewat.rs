use cosmus_approval::{Action, App, Denied, Live, Lock, SeenApp, SeenElement, Session, Spot, StepScope, Stop};
use cosmus_domain::work::Role;

struct Forgetful;

impl Live for Forgetful {
    fn now_ms(&self) -> i64 {
        0
    }
    fn stop(&self) -> Stop {
        Stop { is_engaged: false, epoch: 1 }
    }
    fn session(&self) -> Option<Session> {
        None
    }
    fn role_of(&self, _: &str) -> Option<Role> {
        None
    }
    fn app(&self, _: &App) -> Option<SeenApp> {
        None
    }
    fn is_permitted(&self) -> bool {
        true
    }
    fn element(&self, _: &Action) -> Option<SeenElement> {
        None
    }
    fn other_runs(&self) -> usize {
        0
    }
    fn consume(&self, _: &StepScope) -> Result<(), Denied> {
        Ok(())
    }
}

fn unused(_: Lock, _: Spot) {}

fn main() {}
