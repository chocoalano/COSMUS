use cosmus_approval::{ApprovedStep, StepScope};

fn misuse(scope: StepScope) -> ApprovedStep {
    ApprovedStep { scope, spot: None, since: std::time::Instant::now() }
}

fn main() {}
