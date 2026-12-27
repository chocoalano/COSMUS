use cosmus_approval::CallPermit;

fn twice(permit: &CallPermit) -> CallPermit {
    permit.clone()
}

fn main() {}
