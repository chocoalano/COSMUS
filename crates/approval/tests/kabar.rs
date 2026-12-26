//! Izin satu pesan Telegram. AC-20.

use std::cell::RefCell;

use cosmus_approval::{Denied, RelayGates, RelayScope, authorize_relay};

#[test]
fn a_message_needs_both_gates_and_the_queue_is_marked_last() {
    for (session, dispatch) in [(true, true), (true, false), (false, true), (false, false)] {
        let visited = RefCell::new(Vec::new());
        let gate = |name: &'static str, is_open: bool| {
            let visited = &visited;
            move |scope: &RelayScope| {
                assert_eq!((scope.message_id.as_str(), scope.digest), ("pesan-1", [7; 32]));
                visited.borrow_mut().push(name);
                if is_open { Ok(()) } else { Err(Denied::ApprovalRequired) }
            }
        };
        let (first, last) = (gate("session", session), gate("dispatch", dispatch));
        let scope = RelayScope { message_id: "pesan-1".into(), digest: [7; 32] };
        let permit = authorize_relay(&RelayGates { session: &first, dispatch: &last }, scope);
        assert_eq!(permit.is_ok(), session && dispatch);
        if let Ok(permit) = permit {
            assert_eq!(permit.digest(), &[7; 32]);
        }
        let expected: &[&str] = if session { &["session", "dispatch"] } else { &["session"] };
        assert_eq!(*visited.borrow(), expected);
    }
}
