use std::time::Instant;

use daemon_domain::{audit::Stage, listening::InputMode, state::AssistantState};
use daemon_ipc::ControlCommand;
use tracing::info;

use super::{Assistant, now};

impl Assistant {
    pub(super) async fn on_control(&mut self, command: ControlCommand) {
        let muted = self.capture.is_muted();
        match command {
            ControlCommand::Mute | ControlCommand::Toggle if !muted => self.capture.mute(),
            // The eyes open, which says enough.
            ControlCommand::Unmute | ControlCommand::Toggle if muted => self.unmute(),
            ControlCommand::Quit => self.quitting = true,
            // Someone just opened the application.
            ControlCommand::Greet => {
                if muted {
                    self.unmute();
                }
                if self.pending.is_none() {
                    let text = format!("Olá, {}.", self.title());
                    self.respond(&text).await;
                }
            }
            _ => {}
        }
    }

    pub(super) fn unmute(&mut self) {
        self.capture.unmute(InputMode::Listening);
        self.listening_since = now();
        if self.state == AssistantState::Muted {
            self.enter(AssistantState::Idle);
        }
    }

    /// With the microphone off and nothing left to answer, there is only
    /// waiting for it to come back.
    pub(super) fn settle(&mut self) {
        if self.capture.is_muted() && self.heard.is_none() && self.pending.is_none() {
            self.enter(AssistantState::Muted);
        }
    }

    pub(super) async fn on_deadline(&mut self) {
        if self.state == AssistantState::Idle {
            self.end_conversation();
            return;
        }
        let expired = self.pending.take();
        self.enter(AssistantState::Idle);
        if let Some(awaiting) = expired {
            self.record_answer(&awaiting, Stage::Expired);
            info!("confirmation expired");
            self.forsake(&awaiting, "the user did not confirm it in time");
            // The device shows it, and here there may be nobody.
            if std::mem::take(&mut self.is_remote) {
                return;
            }
            let user = &self.config.assistant.address_user_as;
            let text = format!("Não ouvi a confirmação, {user}. Cancelei.");
            self.say(&text).await;
        }
    }

    /// Keeps the current conversation before the service ends.
    pub async fn finish(&mut self) {
        self.end_conversation();
        self.finish_saving().await;
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        match self.state {
            AssistantState::AwaitingConfirmation { expires_at, .. }
            | AssistantState::FollowUp { expires_at } => Some(expires_at),
            AssistantState::Idle => self.history.ends_at(),
            _ => None,
        }
    }
}
