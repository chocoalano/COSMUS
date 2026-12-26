use cosmus_approval::ApprovedStep;

fn perform(_: ApprovedStep) {}

fn misuse(step: ApprovedStep) {
    perform(step);
    perform(step);
}

fn main() {}
