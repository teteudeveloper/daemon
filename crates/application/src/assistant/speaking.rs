use std::time::Duration;

use daemon_domain::{
    listening::InputMode,
    speech::{SttHint, SttPass},
    state::AssistantState,
    wake::WakeMatcher,
};
use tracing::{error, info};

use super::{
    Assistant, Heard, Said,
    interruption::{Called, Ears, Interruption},
    now, second_look,
};

/// Lets the last sound of the speaker fade before the microphone reopens.
const ECHO_TAIL: Duration = Duration::from_millis(250);
/// Requests accepted in a row without the name. Without a limit, a television
/// could keep a conversation going by itself.
const MAX_UNNAMED: u32 = 3;
/// The title is polite now and then, and tiresome in every sentence.
const TITLE_INTERVAL: Duration = Duration::from_secs(5 * 60);

impl Assistant {
    /// Answers and stays available for a continuation.
    pub(super) async fn respond(&mut self, text: &str) {
        // Some actions, such as suspending, leave nothing to be said.
        if text.is_empty() || self.say(text).await != Said::Interrupted {
            self.follow_up();
        }
    }

    /// Stays available for a while without needing the name.
    pub(super) fn follow_up(&mut self) {
        if self.unnamed_requests >= MAX_UNNAMED && !self.is_open() {
            self.unnamed_requests = 0;
            self.enter(AssistantState::Idle);
            return;
        }
        let window = Duration::from_secs(self.config.assistant.follow_up_seconds);
        self.enter(AssistantState::FollowUp {
            expires_at: now() + window,
        });
    }

    /// Speaks until the end or until someone calls.
    pub(super) async fn say(&mut self, text: &str) -> Said {
        let previous = self.state;
        self.enter(AssistantState::Speaking);
        self.capture.set_mode(InputMode::Overhearing);
        let looks = self.looks();
        let ears = Ears {
            events: &mut self.events,
            stt: self.stt.as_ref(),
            capture: &self.capture,
            overlap: &mut self.overlap,
            controls: &mut self.controls,
            open: !self.config.wake.name_required,
            deaf: self.is_remote,
            voice: &self.voice,
            looks,
        };
        let outcome = tokio::select! {
            result = self.voice.say(text) => Ok(result),
            interruption = ears.interruption() => Err(interruption),
        };
        let said = match outcome {
            Ok(Ok(())) => Said::Heard,
            Ok(Err(error)) => {
                error!(error = format!("{error:#}"), "could not speak");
                self.show_failure();
                Said::Failed
            }
            Err(interruption) => {
                self.interrupt(interruption);
                return Said::Interrupted;
            }
        };
        self.listen_again().await;
        self.enter(previous);
        said
    }

    pub(super) fn ears(&mut self, looks: [(SttHint, WakeMatcher); 2]) -> Ears<'_> {
        Ears {
            events: &mut self.events,
            stt: self.stt.as_ref(),
            capture: &self.capture,
            overlap: &mut self.overlap,
            controls: &mut self.controls,
            open: !self.config.wake.name_required,
            deaf: self.is_remote,
            voice: &self.voice,
            looks,
        }
    }

    pub(super) fn looks(&self) -> [(SttHint, WakeMatcher); 2] {
        let careful = second_look(&self.config, &self.matcher);
        [
            (self.hint(SttPass::Wake), self.matcher.clone()),
            (self.hint(SttPass::CarefulWake), careful),
        ]
    }

    /// Goes quiet at once and pays attention to whoever called.
    pub(super) fn interrupt(&mut self, interruption: Interruption) {
        self.voice.output.stop();
        info!("interrupted");
        self.capture.set_mode(InputMode::Listening);
        self.overlap = None;
        let (Called { id, at }, clip) = match interruption {
            Interruption::Called(called, clip) => (called, clip),
            Interruption::Hushed => {
                self.hushed = true;
                self.heard = None;
                self.listening_since = now();
                self.enter(AssistantState::Idle);
                return;
            }
            Interruption::Closed => {
                self.quitting = true;
                self.heard = None;
                self.enter(AssistantState::Idle);
                return;
            }
        };
        self.listening_since = at;
        self.heard = Some(Heard {
            id,
            at,
            accepted: true,
            interrupts: true,
            overlaps: false,
            rejected: false,
            draft: clip.map(|clip| self.draft(id, clip)),
        });
        self.enter(AssistantState::Listening);
    }

    /// Someone is still talking to the assistant, so it should not speak.
    pub(super) fn is_interrupted(&self) -> bool {
        self.quitting || self.hushed || self.heard.as_ref().is_some_and(|heard| heard.interrupts)
    }

    /// What was captured until now may be the assistant itself, unless someone
    /// was already talking over its last words.
    pub(super) async fn listen_again(&mut self) {
        if self.is_remote {
            return;
        }
        if let Some(Called { id, at }) = self.overlap.take().filter(|_| self.is_open()) {
            self.capture.set_mode(InputMode::Listening);
            self.listening_since = at;
            self.heard = Some(Heard {
                id,
                at,
                accepted: true,
                interrupts: false,
                overlaps: true,
                rejected: false,
                draft: None,
            });
            return;
        }
        self.capture.set_mode(InputMode::Paused);
        tokio::time::sleep(ECHO_TAIL).await;
        self.capture.set_mode(InputMode::Listening);
        self.heard = None;
        self.listening_since = now();
    }

    /// What to call the user, noting that it was said.
    pub(super) fn title(&mut self) -> &str {
        self.last_title = Some(now());
        &self.config.assistant.address_user_as
    }

    /// Adds the user's title to a short answer, where it sounds natural and
    /// was not said for a while.
    pub(super) fn address(&mut self, summary: &str) -> String {
        let recent = self
            .last_title
            .is_some_and(|last| now() < last + TITLE_INTERVAL);
        match summary.strip_suffix('.') {
            Some(sentence) if !recent && !sentence.contains(". ") => {
                format!("{sentence}, {}.", self.title())
            }
            _ => summary.to_owned(),
        }
    }
}
