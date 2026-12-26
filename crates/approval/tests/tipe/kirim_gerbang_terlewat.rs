use cosmus_approval::{EgressGates, EgressScope};

fn main() {
    let open = |_: &EgressScope| Ok(());
    let _ = EgressGates { dispatch: &open };
}
