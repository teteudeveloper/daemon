use std::{fmt, sync::Arc, time::Duration};

/// Mono audio, samples in the -1.0..=1.0 range. Cloning is cheap.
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

/// Samples are private speech, so they never show up in logs.
impl fmt::Debug for AudioClip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AudioClip")
            .field("sample_rate", &self.sample_rate)
            .field("duration", &self.duration())
            .finish_non_exhaustive()
    }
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
