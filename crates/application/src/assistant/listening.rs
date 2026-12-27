use std::{sync::Arc, time::Duration};

use daemon_config::Config;
use daemon_domain::{
    audio::AudioClip,
    language::Language,
    listening::{SpeechEvent, UtteranceId},
    speech::{SttError, SttHint, SttPass},
    state::AssistantState,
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
};

/// The main model confirms the name with more tolerance than the first check,
/// since it may spell an unusual name differently.
const SECOND_LOOK_TOLERANCE: f64 = 0.1;
/// Transcribing a long speech again at each pause is a waste.
const LONG_SPEECH: Duration = Duration::from_secs(12);
const DRAFT_DELAY: Duration = Duration::from_millis(400);
/// How long the model can be trusted to still be loaded after its last use.
/// Shorter than the time the server keeps it.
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
                    overlaps: false,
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

    /// Decides whether the speech in progress is meant for the assistant.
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

    /// Gets ahead with the transcription, in case the person has finished.
    /// Nothing is rejected yet, since the name may come after the pause.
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

    /// Transcribes what was said until a pause and, from the words, tells the
    /// microphone how long to wait for more.
    pub(super) fn draft(&self, id: UtteranceId, clip: AudioClip) -> Draft {
        let (stt, hint) = (Arc::clone(&self.stt), self.hint(SttPass::Full));
        let conclude = self.capture.conclusion(id);
        // Most pauses of a long speech are not the end.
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
                // While the person is still talking, so it costs no waiting.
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
            default_language: Language::from_tag(&self.config.assistant.default_language),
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
        if !matches!(previous, AssistantState::AwaitingConfirmation { .. }) {
            self.enter(AssistantState::Transcribing);
        }
        let (request, was_named) = self.understand(clip, draft).await;
        // Without the name, a leftover of its own voice would become a request,
        // and it would talk to itself.
        let saying = self.voice.saying();
        let itself = self.is_open()
            && !was_named
            && (is_echo(&request, &saying)
                || (heard.overlaps && !takes_the_floor(&request, &saying)));

        match previous {
            AssistantState::AwaitingConfirmation { .. } => {
                self.on_reply(&request, heard.at).await;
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
            // The first model heard the name, but the better one did not.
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

    /// What was said to stop the assistant from speaking. The name was already
    /// heard, but both voices overlapped, so the words may not be reliable.
    pub(super) async fn on_interruption(&mut self, clip: AudioClip, draft: Option<Draft>) {
        self.enter(AssistantState::Transcribing);
        self.unnamed_requests = 0;
        let (request, was_named) = self.understand(clip, draft).await;
        let control = controls::recognize(&request);
        let is_meant = was_named || (self.is_open() && !is_noise(&request, false));
        if let Some(unanswered) = self.unanswered.take()
            && control.is_none()
        {
            // The person was not done, or only reacted to the silence.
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
            // It already did the most important, which was to be quiet.
            self.on_request("").await;
        }
    }

    /// The request, without the name, and whether the name was said.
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
                // Languages without a voice are answered in Portuguese.
                self.language = if self.voice.speaks(&transcript.language) {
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

    /// Takes the name out of a request, and tells whether it was there.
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

/// The tolerance used on what the main model understood.
pub fn second_look(config: &Config, matcher: &WakeMatcher) -> WakeMatcher {
    matcher.with_threshold(config.wake.similarity_threshold - SECOND_LOOK_TOLERANCE)
}
