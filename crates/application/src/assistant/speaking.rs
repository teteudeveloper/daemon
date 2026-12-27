use std::time::Duration;

use daemon_domain::{
    language::Language,
    listening::InputMode,
    speech::{SttHint, SttPass},
    state::AssistantState,
    wake::WakeMatcher,
};
use tracing::{error, info};

use crate::translation::{Phrase, translate};

use super::{
    Assistant, Heard, Said,
    interruption::{Called, Ears, Interruption},
    now, second_look,
};

pub(super) const ECHO_TAIL: Duration = Duration::from_millis(250);
const MAX_UNNAMED: u32 = 3;
const TITLE_INTERVAL: Duration = Duration::from_secs(5 * 60);

impl Assistant {
    pub(super) async fn respond(&mut self, text: &str) {
        if text.is_empty() || self.say(text).await != Said::Interrupted {
            self.follow_up();
        }
    }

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

    pub(super) fn is_foreign(&self) -> bool {
        self.language != Language::Portuguese && self.voice.speaks(&self.language)
    }

    pub(super) async fn say(&mut self, text: &str) -> Said {
        if self.is_foreign()
            && let Some(translated) = translate(&self.agent, text, &self.language).await
        {
            return self.say_in(&translated, &self.language.clone()).await;
        }
        self.say_in(text, &Language::Portuguese).await
    }

    pub(super) async fn say_phrase(&mut self, phrase: Phrase, text: &str) -> Said {
        let language = self.language.clone();
        match phrase.in_language(&language) {
            Some(known) if self.is_foreign() => self.say_in(known, &language).await,
            _ => self.say_in(text, &Language::Portuguese).await,
        }
    }

    pub(super) async fn respond_phrase(&mut self, phrase: Phrase, text: &str) {
        if self.say_phrase(phrase, text).await != Said::Interrupted {
            self.follow_up();
        }
    }

    pub(super) async fn say_in(&mut self, text: &str, language: &Language) -> Said {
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
            identity: &self.identity,
            looks,
        };
        let outcome = tokio::select! {
            result = self.voice.say(text, language) => Ok(result),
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
            identity: &self.identity,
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

    pub(super) fn is_interrupted(&self) -> bool {
        self.quitting || self.hushed || self.heard.as_ref().is_some_and(|heard| heard.interrupts)
    }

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
        if !(self.asking && self.is_open()) {
            self.capture.set_mode(InputMode::Paused);
            tokio::time::sleep(ECHO_TAIL).await;
        }
        self.capture.set_mode(InputMode::Listening);
        self.heard = None;
        self.listening_since = now();
    }

    pub(super) fn title(&mut self) -> String {
        self.last_title = Some(now());
        self.config.assistant.vocative()
    }

    pub(super) fn address(&mut self, summary: &str) -> String {
        let recent = self
            .last_title
            .is_some_and(|last| now() < last + TITLE_INTERVAL);
        match summary.strip_suffix('.') {
            Some(sentence) if !recent && !sentence.contains(". ") => {
                format!("{sentence}{}.", self.title())
            }
            _ => summary.to_owned(),
        }
    }
}
