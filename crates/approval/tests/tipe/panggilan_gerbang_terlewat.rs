use cosmus_approval::{Barred, CallLive, CallScope, Session};
use cosmus_domain::work::Role;

struct Careless;

impl CallLive for Careless {
    fn now_ms(&self) -> i64 {
        0
    }
    fn session(&self) -> Option<Session> {
        None
    }
    fn role_of(&self, _: &str) -> Option<Role> {
        None
    }
    fn consume(&self, _: &CallScope) -> Result<(), Barred> {
        Ok(())
    }
}

fn main() {}
