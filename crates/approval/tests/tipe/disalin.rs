use cosmus_approval::ApprovedStep;

fn misuse(step: ApprovedStep) -> (ApprovedStep, ApprovedStep) {
    (step.clone(), step)
}

fn main() {}
