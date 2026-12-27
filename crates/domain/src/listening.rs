//! What the microphone reports and how the orchestrator controls it.

use std::time::{Duration, Instant};

use crate::audio::AudioClip;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UtteranceId(pub u64);

#[derive(Debug, Clone, PartialEq)]
pub enum SpeechEvent {
    /// Someone started talking.
    Started { id: UtteranceId, at: Instant },
    /// The first words, which usually include the name. Finding it now saves
    /// doing it later, but not finding it means nothing yet.
    Glimpse { id: UtteranceId, clip: AudioClip },
    /// A pause that may be the end. Transcribing right away saves the time spent
    /// making sure that the person really finished.
    Paused { id: UtteranceId, clip: AudioClip },
    /// Enough speech to look for the name, sent before the person finishes.
    Opening {
        id: UtteranceId,
        clip: AudioClip,
        /// Nothing was said since the last `Paused`.
        settled: bool,
    },
    /// The whole utterance, after the pause that ended it.
    Finished {
        id: UtteranceId,
        clip: AudioClip,
        /// Nothing was said since the last `Paused`.
        settled: bool,
    },
    /// It was only a noise, or listening was interrupted.
    Dropped { id: UtteranceId },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Listening,
    /// The assistant is busy or speaking, but can be interrupted. Its own voice
    /// is cancelled; where that is not possible, it is the same as `Paused`.
    Overhearing,
    /// Audio is thrown away, so the assistant does not hear itself.
    Paused,
    /// The microphone is given back to the system. What was being said counts
    /// as finished.
    Released,
}

pub trait AudioInput: Send + Sync {
    fn set_mode(&self, mode: InputMode);

    /// How long a silence must be to mean that the person has finished.
    fn set_patience(&self, _: Duration) {}

    /// The words of an utterance tell that it is probably over, so a shorter
    /// silence is enough, unless the person goes on.
    fn conclude(&self, _: UtteranceId, _after: Duration) {}

    /// How loud what it hears is, from 0 to 1.
    fn level(&self) -> f32 {
        0.0
    }

    /// Erases an utterance from memory and ignores the rest of it.
    fn discard(&self, id: UtteranceId);
}
