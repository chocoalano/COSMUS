//! Kata otomasi harus sama dengan CHECK di skema, dan kelas risiko hanya bisa naik.

use cosmus_domain::automation::{ActionKey, ApprovalState, FlowStatus, Purpose, Risk, StepStatus};

#[test]
fn combining_two_risks_keeps_the_heavier_one() {
    use Risk::{ExternalSend, ReadOnly, UiWrite};
    let seen = [
        (ReadOnly, UiWrite, UiWrite),
        (UiWrite, ReadOnly, UiWrite),
        (UiWrite, ExternalSend, ExternalSend),
        (ExternalSend, UiWrite, ExternalSend),
        (ReadOnly, ReadOnly, ReadOnly),
    ];
    for (one, other, heavier) in seen {
        assert_eq!(one.or(other), heavier);
    }
}

#[test]
fn only_a_step_that_was_never_tried_can_be_cancelled_safely() {
    let untried: Vec<_> = StepStatus::ALL.iter().copied().filter(|status| status.is_untried()).collect();
    assert_eq!(untried, [StepStatus::Pending, StepStatus::AwaitingApproval, StepStatus::Ready]);
    let open: Vec<_> = FlowStatus::ALL.iter().copied().filter(|status| !status.is_final()).collect();
    use FlowStatus::{Draft, PendingApproval, Queued, Running};
    assert_eq!(open, [Draft, PendingApproval, Queued, Running]);
}

#[test]
fn proof_that_is_about_something_names_its_subject() {
    let named: Vec<_> = Purpose::ALL.iter().copied().filter(|purpose| purpose.has_subject()).collect();
    use Purpose::{AutomationRun, DeleteWorkspace, EnableCloud, ExternalSend, GrantTarget, PairTelegram};
    assert_eq!(named, [DeleteWorkspace, EnableCloud, GrantTarget, AutomationRun, ExternalSend, PairTelegram]);
}

#[test]
fn unknown_words_are_refused() {
    assert_eq!(ActionKey::parse("shell.run"), None);
    assert_eq!(ApprovalState::parse("Approved"), None);
    assert_eq!(ActionKey::ALL.len(), 11);
}
