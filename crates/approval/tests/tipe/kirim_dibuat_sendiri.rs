use cosmus_approval::{EgressPermit, EgressScope};

fn main() {
    let _ = EgressPermit { scope: EgressScope { run_id: String::new(), digest: [0; 32] } };
}
