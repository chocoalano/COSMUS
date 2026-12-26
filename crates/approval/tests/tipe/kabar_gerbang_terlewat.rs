use cosmus_approval::{RelayGates, RelayScope};

fn main() {
    let open = |_: &RelayScope| Ok(());
    let _ = RelayGates { dispatch: &open };
}
