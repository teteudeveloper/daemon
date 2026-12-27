use std::{sync::Arc, time::Duration};

use daemon_config::Config;
use daemon_domain::{
    audio::AudioClip,
    language::{Language, language_of},
    listening::{SpeechEvent, UtteranceId},
    speech::{SttError, SttHint, SttPass},
    state::AssistantState,
    text::fold,
    wake::WakeMatcher,
};
use tracing::{debug, error, info, warn};

use crate::understanding::{
    controls::{self, Control},
    ending,
    noise::is_noise,
};

use super::{
    Assistant, Draft, Heard,
    interruption::{is_echo, takes_the_floor},
    now,
    speaking::ECHO_TAIL,
};

const SECOND_LOOK_TOLERANCE: f64 = 0.1;
const LONG_SPEECH: Duration = Duration::from_secs(12);
const DRAFT_DELAY: Duration = Duration::from_millis(400);
const MODEL_STAYS: Duration = Duration::from_secs(25 * 60);

impl Assistant {
    pub(super) async fn on_speech(&mut self, event: SpeechEvent) {
        if self.state == AssistantState::Muted || self.is_remote {
            return;
        }
        match event {
            SpeechEvent::Started { id, at } if at >= self.listening_since => {
                self.heard = Some(Heard {
                    id,
                    at,
                    accepted: false,
                    interrupts: false,
                    overlaps: self.pending.is_some()
                        && at < self.listening_since + ECHO_TAIL
                        && self.is_open(),
                    rejected: false,
                    draft: None,
                });
            }
            SpeechEvent::Started { .. } => {}
            SpeechEvent::Glimpse { id, clip } => {
                let undecided = |heard: &Heard| heard.id == id && !heard.accepted;
                if self.heard.as_ref().is_some_and(undecided) {
                    self.accept(clip).await;
                }
            }
            SpeechEvent::Paused { id, clip } => self.on_pause(id, clip).await,
            SpeechEvent::Opening { id, clip, settled } => {
                self.on_opening(id, clip, settled).await;
            }
            SpeechEvent::Finished { id, clip, settled } => {
                let heard = self.heard.take_if(|heard| heard.id == id);
                if let Some(mut heard) = heard.filter(|heard| heard.accepted) {
                    let draft = heard.draft.take().filter(|_| settled);
                    if heard.interrupts {
                        self.on_interruption(clip, draft).await;
                    } else {
                        self.on_utterance(&heard, clip, draft).await;
                    }
                }
            }
            SpeechEvent::Dropped { id } => {
                self.heard.take_if(|heard| heard.id == id);
                if self.state == AssistantState::Listening {
                    self.enter(AssistantState::Idle);
                }
            }
        }
    }

    pub(super) async fn on_opening(&mut self, id: UtteranceId, clip: AudioClip, settled: bool) {
        let Some(heard) = self.heard.as_ref().filter(|heard| heard.id == id) else {
            return;
        };
        if heard.accepted {
            return;
        }
        let known = heard.rejected && settled;
        if known || !self.accept(clip).await {
            self.capture.discard(id);
            self.heard = None;
        }
    }

    pub(super) async fn on_pause(&mut self, id: UtteranceId, clip: AudioClip) {
        let Some(heard) = self.heard.as_ref().filter(|heard| heard.id == id) else {
            return;
        };
        let accepted = heard.accepted || self.accept(clip.clone()).await;
        let draft = accepted.then(|| self.draft(id, clip));
        if let Some(heard) = &mut self.heard {
            heard.rejected = !accepted;
            heard.draft = draft;
        }
    }

    pub(super) fn draft(&self, id: UtteranceId, clip: AudioClip) -> Draft {
        let (stt, hint) = (Arc::clone(&self.stt), self.hint(SttPass::Full));
        let conclude = self.capture.conclusion(id);
        let is_long = clip.duration() > LONG_SPEECH;
        Draft(tokio::spawn(async move {
            if is_long {
                tokio::time::sleep(DRAFT_DELAY).await;
            }
            let transcript = stt.transcribe(clip, hint).await?;
            if let Some(patience) = ending::patience(&transcript.text) {
                conclude(patience);
            }
            Ok(transcript)
        }))
    }

    pub(super) async fn accept(&mut self, clip: AudioClip) -> bool {
        let accepted = match self.state {
            AssistantState::AwaitingConfirmation { .. } | AssistantState::FollowUp { .. } => true,
            _ if self.is_open() => true,
            _ => self.is_called(clip).await,
        };
        if accepted {
            if let Some(heard) = &mut self.heard {
                heard.accepted = true;
            }
            if self.state == AssistantState::Idle {
                self.enter(AssistantState::Listening);
                if self
                    .model_used
                    .is_none_or(|last| now() >= last + MODEL_STAYS)
                {
                    self.prepare_model();
                }
            }
        }
        accepted
    }

    pub(super) async fn is_called(&self, clip: AudioClip) -> bool {
        match self.stt.transcribe(clip, self.hint(SttPass::Wake)).await {
            Ok(transcript) => self.matcher.find(&transcript.text).is_some(),
            Err(error) => {
                warn!(%error, "could not look for the name");
                false
            }
        }
    }

    pub(super) fn hint(&self, pass: SttPass) -> SttHint {
        SttHint {
            pass,
            default_language: if self.pending.is_some() {
                self.language.clone()
            } else {
                Language::from_tag(&self.config.assistant.default_language)
            },
            assistant_name: Some(self.config.assistant.name.clone()),
            vocabulary: Arc::clone(&self.vocabulary),
        }
    }

    pub(super) async fn on_utterance(
        &mut self,
        heard: &Heard,
        clip: AudioClip,
        draft: Option<Draft>,
    ) {
        self.overlap = None;
        self.unanswered = None;
        let previous = self.state;
        let is_confirmation = matches!(previous, AssistantState::AwaitingConfirmation { .. });
        if !self.identity.accepts(&clip, is_confirmation).await {
            info!("ignored an unknown voice");
            if previous == AssistantState::Listening {
                self.enter(AssistantState::Idle);
            }
            return;
        }
        if !is_confirmation {
            self.enter(AssistantState::Transcribing);
        }
        let lesson = (!is_confirmation && self.identity.is_learning()).then(|| clip.clone());
        let (request, was_named) = self.understand(clip, draft).await;
        let saying = self.voice.saying();
        let itself = self.is_open()
            && !was_named
            && (is_echo(&request, &saying)
                || (heard.overlaps && !takes_the_floor(&request, &saying)));

        if let Some(lesson) = lesson
            && !itself
        {
            if controls::recognize(&request) == Some(Control::Stop) || fold(&request) == "cancela" {
                self.identity.give_up();
                self.respond("Certo, deixei como estava.").await;
            } else {
                self.on_lesson(lesson).await;
            }
            return;
        }
        match previous {
            AssistantState::AwaitingConfirmation { .. } => {
                self.on_reply(&request, heard.at, heard.overlaps).await;
            }
            AssistantState::FollowUp { .. }
                if itself || (is_noise(&request, true) && !was_named) =>
            {
                self.enter(previous);
            }
            AssistantState::FollowUp { .. } => {
                self.unnamed_requests = if was_named {
                    0
                } else {
                    self.unnamed_requests + 1
                };
                self.on_request(&request).await;
            }
            _ if self.is_open() && !was_named => {
                if itself || is_noise(&request, false) {
                    debug!("nothing was asked");
                    self.enter(AssistantState::Idle);
                } else {
                    self.on_request(&request).await;
                }
            }
            _ if !was_named => {
                debug!("the name was not confirmed");
                self.enter(AssistantState::Idle);
            }
            _ => {
                self.unnamed_requests = 0;
                self.on_request(&request).await;
            }
        }
    }

    pub(super) async fn on_interruption(&mut self, clip: AudioClip, draft: Option<Draft>) {
        self.enter(AssistantState::Transcribing);
        self.unnamed_requests = 0;
        if !self.identity.accepts(&clip, false).await {
            info!("ignored an unknown voice");
            match self.unanswered.take() {
                Some(unanswered) => self.on_request(&unanswered).await,
                None => self.follow_up(),
            }
            return;
        }
        let (request, was_named) = self.understand(clip, draft).await;
        let control = controls::recognize(&request);
        let is_meant = was_named || (self.is_open() && !is_noise(&request, false));
        if let Some(unanswered) = self.unanswered.take()
            && control.is_none()
        {
            let whole = if is_meant {
                format!("{unanswered} {request}")
            } else {
                unanswered
            };
            self.on_request(whole.trim()).await;
        } else if self.is_open() && !is_meant {
            self.follow_up();
        } else if self.is_open() || was_named || control == Some(Control::Stop) {
            self.on_request(&request).await;
        } else {
            self.on_request("").await;
        }
    }

    pub(super) async fn understand(
        &mut self,
        clip: AudioClip,
        draft: Option<Draft>,
    ) -> (String, bool) {
        let started = now();
        let transcript = match draft {
            Some(mut draft) => (&mut draft.0)
                .await
                .unwrap_or_else(|error| Err(SttError::Failed(error.to_string()))),
            None => self.stt.transcribe(clip, self.hint(SttPass::Full)).await,
        };
        info!(waited = ?(now() - started), "request transcribed");
        let text = match transcript {
            Ok(transcript) => {
                let is_portuguese = language_of(&transcript.text) == Some(Language::Portuguese);
                self.language = if self.pending.is_some() {
                    self.language.clone()
                } else if self.voice.speaks(&transcript.language) && !is_portuguese {
                    transcript.language
                } else {
                    Language::Portuguese
                };
                transcript.text
            }
            Err(error) => {
                error!(%error, "transcription failed");
                self.show_failure();
                String::new()
            }
        };
        self.unnamed(text)
    }

    pub(super) fn language_written(&self, text: &str) -> Language {
        let usual = Language::from_tag(&self.config.assistant.default_language);
        language_of(text)
            .unwrap_or(usual)
            .spoken_by(|language| self.voice.speaks(language))
    }

    pub(super) fn unnamed(&self, text: String) -> (String, bool) {
        let named = second_look(&self.config, &self.matcher).find(&text);
        let was_named = named.is_some();
        let request = match named {
            Some(found) if controls::closes_who_was_named(&found.request) => {
                "encerra o assistente".to_owned()
            }
            Some(found) => found.request,
            None => text,
        };
        (request, was_named)
    }
}

pub fn matcher(config: &Config) -> WakeMatcher {
    WakeMatcher::new(
        &config.assistant.name,
        &config.assistant.aliases,
        config.wake.similarity_threshold,
        usize::try_from(config.wake.max_word_position).unwrap_or(usize::MAX),
    )
}

pub fn second_look(config: &Config, matcher: &WakeMatcher) -> WakeMatcher {
    matcher.with_threshold(config.wake.similarity_threshold - SECOND_LOOK_TOLERANCE)
}
