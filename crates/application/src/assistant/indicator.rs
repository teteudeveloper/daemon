use std::{sync::Arc, time::Duration};

use daemon_domain::{listening::AudioInput, state::AssistantState};
use daemon_ipc::{Face, Status};
use tokio::sync::watch;

const METER: Duration = Duration::from_millis(60);

pub fn face(state: &AssistantState) -> Face {
    match state {
        AssistantState::Idle => Face::Idle,
        // It also hears without the name after an answer, and this must show.
        AssistantState::Listening
        | AssistantState::Transcribing
        | AssistantState::FollowUp { .. } => Face::Listening,
        AssistantState::Thinking | AssistantState::Executing { .. } => Face::Thinking,
        AssistantState::Speaking => Face::Speaking,
        AssistantState::AwaitingConfirmation { .. } => Face::Confirming,
        AssistantState::Muted => Face::Muted,
    }
}

/// Keeps the volume of the voice in the status, while it matters.
pub async fn meter(status: Arc<watch::Sender<Status>>, input: Arc<dyn AudioInput>) {
    let mut changes = status.subscribe();
    loop {
        let listening = |status: &Status| status.face == Face::Listening;
        if changes.wait_for(listening).await.is_err() {
            return;
        }
        status.send_modify(|status| status.level = input.level());
        tokio::time::sleep(METER).await;
    }
}
