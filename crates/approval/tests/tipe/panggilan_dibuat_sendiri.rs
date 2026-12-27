use cosmus_approval::{CallPermit, CallScope};

fn forge(scope: CallScope) -> CallPermit {
    CallPermit { scope }
}

fn main() {}
