//! Izin satu pengiriman ke provider cloud. AC-37.

use std::cell::RefCell;

use cosmus_approval::{Denied, EgressGates, EgressScope, authorize_egress};

#[test]
fn a_permit_needs_both_gates_and_names_what_was_approved() {
    for (session, dispatch) in [(true, true), (true, false), (false, true), (false, false)] {
        let visited = RefCell::new(Vec::new());
        let gate = |name: &'static str, is_open: bool| {
            let visited = &visited;
            move |scope: &EgressScope| {
                assert_eq!((scope.run_id.as_str(), scope.digest), ("run-1", [7; 32]));
                visited.borrow_mut().push(name);
                if is_open { Ok(()) } else { Err(Denied::ApprovalRequired) }
            }
        };
        let (first, last) = (gate("session", session), gate("dispatch", dispatch));
        let scope = EgressScope { run_id: "run-1".into(), digest: [7; 32] };
        let permit = authorize_egress(&EgressGates { session: &first, dispatch: &last }, scope);
        assert_eq!(permit.is_ok(), session && dispatch);
        if let Ok(permit) = permit {
            assert_eq!(permit.digest(), &[7; 32]);
        }
        // Panggilan baru ditandai terkirim setelah syarat lain lolos.
        let expected: &[&str] = if session { &["session", "dispatch"] } else { &["session"] };
        assert_eq!(*visited.borrow(), expected);
    }
}
