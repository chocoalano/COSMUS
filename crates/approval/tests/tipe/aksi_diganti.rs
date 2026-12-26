use cosmus_approval::{Action, ApprovedStep};

fn misuse(mut step: ApprovedStep) -> ApprovedStep {
    step.scope().step.action = Action::Launch;
    step
}

fn main() {}
