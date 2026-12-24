//! Speech in both directions: Whisper listens, Kokoro speaks.

mod chunks;
mod kokoro;
mod phonemes;
mod vocabulary;
mod whisper;
mod worker;

pub use kokoro::{Kokoro, KokoroSettings};
pub use whisper::{Whisper, WhisperSettings};
