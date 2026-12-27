use std::time::Instant;

use crate::action::ActionId;

/// What the assistant is doing right now. The orchestrator owns the transitions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AssistantState {
    Idle,
    Listening,
    Transcribing,
    Thinking,
    AwaitingConfirmation {
        action_id: ActionId,
        expires_at: Instant,
    },
    Executing {
        action_id: ActionId,
    },
    Speaking,
    FollowUp {
        expires_at: Instant,
    },
    /// The microphone is released, not merely ignored.
    Muted,
}
