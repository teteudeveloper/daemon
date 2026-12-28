use std::{
    mem,
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, Instant},
};

use async_trait::async_trait;
use daemon_domain::{
    audio::{AudioClip, AudioError, AudioOutput},
    audit::Stage,
    listening::InputMode,
    state::AssistantState,
};
use daemon_ipc::ControlCommand;
use tokio::sync::mpsc;
use tracing::info;

use super::{Assistant, interruption::is_echo, now};
use crate::{
    channels::{RemoteEvent, RemoteInput, RemoteRequest},
    understanding::{ending, noise::is_noise},
};

const PAUSE: Duration = Duration::from_millis(550);
const ECHO: Duration = Duration::from_secs(1);

struct RemoteOutput {
    events: mpsc::Sender<RemoteEvent>,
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
        let _ = self.events.try_send(RemoteEvent::Silence);
    }
}

impl Assistant {
    pub(super) async fn on_remote(&mut self, request: RemoteRequest) {
        let RemoteRequest {
            input,
            continues,
            reply,
        } = request;
        info!("request from another device");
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

        let mut spoken = false;
        let request = match input {
            RemoteInput::Text(text) => {
                if self.pending.is_none() {
                    self.language = self.language_written(&text);
                }
                self.unnamed(text).0
            }
            RemoteInput::Speech(clip) => {
                if self.pending.is_none() {
                    self.enter(AssistantState::Transcribing);
                }
                spoken = true;
                let started = at.checked_sub(clip.duration());
                let after_answer = self
                    .remote_ended
                    .zip(started)
                    .is_some_and(|(ended, started)| started < ended + ECHO);
                let said = self.voice.saying();
                let request = self.understand(clip, None).await.0;
                if self.pending.is_none() && after_answer && is_echo(&request, &said) {
                    String::new()
                } else {
                    request
                }
            }
        };
        let request = match unanswered {
            Some(start) if is_noise(&request, false) => start,
            Some(start) => format!("{start} {request}"),
            None => request,
        };
        let _ = reply.send(RemoteEvent::Heard(request.clone())).await;
        if self.pending.is_some() {
            self.on_reply(&request, at, false).await;
        } else if is_noise(&request, false) {
        } else if spoken && !self.is_finished(&request, at).await {
            self.unanswered = Some(request);
        } else {
            self.on_request(&request).await;
        }

        self.voice.output = speaker;
        self.remote_ended = Some(now());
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

    async fn is_finished(&mut self, request: &str, since: Instant) -> bool {
        let longest = Duration::from_secs_f64(self.config.assistant.answer_after_seconds);
        let patience = ending::patience(request).unwrap_or(longest);
        let deadline = since + patience.saturating_sub(PAUSE);
        while !self.quitting {
            tokio::select! {
                () = tokio::time::sleep_until(deadline.into()) => return true,
                Some((command, done)) = self.controls.recv() => {
                    let _ = done.send(());
                    if command == ControlCommand::Stop {
                        return false;
                    }
                    self.on_control(command).await;
                }
            }
        }
        false
    }
}
