//! Speech synthesis: text to phonemes with espeak-ng, phonemes to audio with Kokoro.

mod chunks;
mod kokoro;
mod phonemes;
mod vocabulary;

pub use kokoro::{Kokoro, KokoroSettings};
