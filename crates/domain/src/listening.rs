use std::time::{Duration, Instant};

use crate::audio::AudioClip;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UtteranceId(pub u64);

#[derive(Debug, Clone, PartialEq)]
pub enum SpeechEvent {
    Started {
        id: UtteranceId,
        at: Instant,
    },
    Glimpse {
        id: UtteranceId,
        clip: AudioClip,
    },
    Paused {
        id: UtteranceId,
        clip: AudioClip,
    },
    Opening {
        id: UtteranceId,
        clip: AudioClip,
        settled: bool,
    },
    Finished {
        id: UtteranceId,
        clip: AudioClip,
        settled: bool,
    },
    Dropped {
        id: UtteranceId,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputMode {
    Listening,
    Overhearing,
    Paused,
    Released,
}

pub trait AudioInput: Send + Sync {
    fn set_mode(&self, mode: InputMode);

    fn set_patience(&self, _: Duration) {}

    fn conclude(&self, _: UtteranceId, _after: Duration) {}

    fn level(&self) -> f32 {
        0.0
    }

    fn discard(&self, id: UtteranceId);
}
