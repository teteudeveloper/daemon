use std::{fmt, sync::Arc, time::Duration};

use async_trait::async_trait;

#[derive(Clone, PartialEq)]
pub struct AudioClip {
    samples: Arc<[f32]>,
    sample_rate: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a taxa de amostragem não pode ser zero")]
pub struct InvalidSampleRate;

impl AudioClip {
    pub fn new(
        samples: impl Into<Arc<[f32]>>,
        sample_rate: u32,
    ) -> Result<Self, InvalidSampleRate> {
        if sample_rate == 0 {
            return Err(InvalidSampleRate);
        }
        Ok(Self {
            samples: samples.into(),
            sample_rate,
        })
    }

    pub fn samples(&self) -> &[f32] {
        &self.samples
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn duration(&self) -> Duration {
        Duration::from_secs_f64(self.samples.len() as f64 / f64::from(self.sample_rate))
    }
}

impl fmt::Debug for AudioClip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioClip")
            .field("sample_rate", &self.sample_rate)
            .field("duration", &self.duration())
            .finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
pub enum AudioError {
    #[error("nenhuma saída de áudio está disponível: {0}")]
    NoOutput(String),
    #[error("não foi possível ouvir o microfone: {0}")]
    Capture(String),
    #[error("falha ao tocar o áudio: {0}")]
    Playback(String),
}

#[async_trait]
pub trait AudioOutput: Send + Sync {
    async fn play(&self, clip: AudioClip) -> Result<(), AudioError>;

    async fn drain(&self) -> Result<(), AudioError>;

    fn stop(&self);

    async fn caption(&self, _text: &str) {}

    fn duck(&self, _quiet: bool) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn duration_follows_the_sample_rate() {
        let clip = AudioClip::new(vec![0.0; 8_000], 16_000).unwrap();
        assert_eq!(clip.duration(), Duration::from_millis(500));
        assert_eq!(AudioClip::new(vec![], 0), Err(InvalidSampleRate));
    }
}
