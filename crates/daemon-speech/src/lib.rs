//! Speech in both directions: Whisper listens, Supertonic or Kokoro speaks.

mod chunks;
mod kokoro;
mod phonemes;
mod supertonic;
mod synthesizer;
mod vocabulary;
mod whisper;
mod worker;

pub use kokoro::{Kokoro, KokoroSettings};
pub use supertonic::{Supertonic, SupertonicSettings};
pub use whisper::{Whisper, WhisperSettings};
