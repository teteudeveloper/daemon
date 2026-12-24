//! What the microphone reports and how the orchestrator controls it.

use std::time::Instant;

use crate::audio::AudioClip;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UtteranceId(pub u64);

#[derive(Debug, Clone, PartialEq)]
pub enum SpeechEvent {
    /// Someone started talking.
    Started { id: UtteranceId, at: Instant },
    /// Enough speech to look for the name, sent before the person finishes.
    Opening { id: UtteranceId, clip: AudioClip },
    /// The whole utterance, after the pause that ended it.
    Finished { id: UtteranceId, clip: AudioClip },
    /// It was only a noise, or listening was interrupted.
    Dropped { id: UtteranceId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Listening,
    /// Audio is thrown away, so the assistant does not hear itself.
    Paused,
    /// The microphone is given back to the system.
    Released,
}

pub trait AudioInput: Send + Sync {
    fn set_mode(&self, mode: InputMode);

    /// Erases an utterance from memory and ignores the rest of it.
    fn discard(&self, id: UtteranceId);
}
