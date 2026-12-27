use std::time::Instant;

use crate::action::ActionId;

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
    Muted,
}
