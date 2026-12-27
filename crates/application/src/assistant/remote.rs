//! Answering who talks from another device, on that device.

use std::{
    mem,
    sync::{Arc, Mutex, PoisonError},
    time::Instant,
};

use async_trait::async_trait;
use daemon_domain::{
    audio::{AudioClip, AudioError, AudioOutput},
    audit::Stage,
    language::Language,
    listening::InputMode,
    state::AssistantState,
};
use tokio::sync::mpsc;
use tracing::info;

use super::{Assistant, now};
use crate::{
    channels::{RemoteEvent, RemoteInput, RemoteRequest},
    understanding::noise::is_noise,
};

/// Sends the voice to the device, which plays it as it arrives.
struct RemoteOutput {
    events: mpsc::Sender<RemoteEvent>,
    /// When the device should finish playing what was sent.
    ends: Mutex<Instant>,
}

impl RemoteOutput {
    fn new(events: mpsc::Sender<RemoteEvent>) -> Self {
        Self {
            events,
            ends: Mutex::new(now()),
        }
    }
}

#[async_trait]
impl AudioOutput for RemoteOutput {
    async fn caption(&self, text: &str) {
        // If it left, playing reports it.
        let _ = self.events.send(RemoteEvent::Say(text.to_owned())).await;
    }

    async fn play(&self, clip: AudioClip) -> Result<(), AudioError> {
        let duration = clip.duration();
        self.events
            .send(RemoteEvent::Audio(clip))
            .await
            .map_err(|_| AudioError::Playback("o aparelho saiu".to_owned()))?;
        let mut ends = self.ends.lock().unwrap_or_else(PoisonError::into_inner);
        *ends = (*ends).max(now()) + duration;
        Ok(())
    }

    async fn drain(&self) -> Result<(), AudioError> {
        let ends = *self.ends.lock().unwrap_or_else(PoisonError::into_inner);
        tokio::select! {
            () = tokio::time::sleep_until(ends.into()) => Ok(()),
            () = self.events.closed() => {
                Err(AudioError::Playback("o aparelho saiu".to_owned()))
            }
        }
    }

    fn stop(&self) {
        *self.ends.lock().unwrap_or_else(PoisonError::into_inner) = now();
        // With the queue full, the device is not playing anything either.
        let _ = self.events.try_send(RemoteEvent::Silence);
    }
}

impl Assistant {
    /// Attends to one request, while the microphone of the computer is ignored.
    pub(super) async fn on_remote(&mut self, request: RemoteRequest) {
        let RemoteRequest {
            input,
            continues,
            reply,
        } = request;
        info!("request from another device");
        // A question is only answered from where it was asked.
        if !self.is_remote
            && let Some(awaiting) = self.pending.take()
        {
            self.record_answer(&awaiting, Stage::Cancelled);
            self.forsake(&awaiting, "the user moved to another device");
        }
        let at = now();
        self.heard = None;
        self.overlap = None;
        let unanswered = self.unanswered.take().filter(|_| continues);
        self.unnamed_requests = 0;
        self.is_remote = true;
        self.capture.suspend();
        self.voice.give_way(false);
        let output = Arc::new(RemoteOutput::new(reply.clone()));
        let speaker = mem::replace(&mut self.voice.output, output);

        let request = match input {
            RemoteInput::Text(text) => {
                self.language = Language::Portuguese;
                self.unnamed(text).0
            }
            RemoteInput::Speech(clip) => {
                if self.pending.is_none() {
                    self.enter(AssistantState::Transcribing);
                }
                self.understand(clip, None).await.0
            }
        };
        let request = match unanswered {
            Some(start) if is_noise(&request, false) => start,
            Some(start) => format!("{start} {request}"),
            None => request,
        };
        // Whoever left early is noticed when the answer is played.
        let _ = reply.send(RemoteEvent::Heard(request.clone())).await;
        if self.pending.is_some() {
            self.on_reply(&request, at).await;
        } else if !is_noise(&request, false) {
            self.on_request(&request).await;
        }

        self.voice.output = speaker;
        let confirm_seconds = self.pending.as_ref().map(|awaiting| {
            awaiting
                .expires_at()
                .saturating_duration_since(now())
                .as_secs()
        });
        if self.pending.is_none() {
            self.is_remote = false;
            self.enter(AssistantState::Idle);
        }
        self.capture.resume(InputMode::Listening);
        self.heard = None;
        self.listening_since = now();
        let _ = reply.send(RemoteEvent::Done { confirm_seconds }).await;
    }
}
