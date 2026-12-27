//! Audio playback, capture and voice detection.

mod device;
mod echo;
mod microphone;
mod resample;
mod segmenter;
mod speaker;
mod vad;

pub use microphone::Microphone;
pub use speaker::Speaker;
