use cosmus_approval::{RelayPermit, RelayScope};

fn main() {
    let _ = RelayPermit { scope: RelayScope { message_id: String::new(), digest: [0; 32] } };
}
