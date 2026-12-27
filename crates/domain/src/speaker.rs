use std::fmt;

use async_trait::async_trait;

use crate::audio::AudioClip;

#[derive(Clone, PartialEq)]
pub struct VoicePrint(Vec<f32>);

impl VoicePrint {
    pub fn new(values: Vec<f32>) -> Option<Self> {
        let length = values.iter().map(|value| value * value).sum::<f32>().sqrt();
        (length.is_finite() && length > 0.0)
            .then(|| Self(values.into_iter().map(|value| value / length).collect()))
    }

    pub fn average(prints: &[Self]) -> Option<Self> {
        let mut total = vec![0.0; prints.first()?.0.len()];
        for print in prints {
            for (sum, value) in total.iter_mut().zip(&print.0) {
                *sum += value;
            }
        }
        Self::new(total)
    }

    pub fn similarity(&self, other: &Self) -> f32 {
        if self.0.len() != other.0.len() {
            return 0.0;
        }
        self.0.iter().zip(&other.0).map(|(a, b)| a * b).sum()
    }

    pub fn values(&self) -> &[f32] {
        &self.0
    }
}

impl fmt::Debug for VoicePrint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VoicePrint").finish_non_exhaustive()
    }
}

#[derive(Debug, thiserror::Error)]
#[error("não foi possível reconhecer a voz: {0}")]
pub struct SpeakerError(pub String);

#[async_trait]
pub trait SpeakerRecognizer: Send + Sync {
    async fn print(&self, clip: AudioClip) -> Result<VoicePrint, SpeakerError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prints_are_compared_by_direction() {
        let print = |values: &[f32]| VoicePrint::new(values.to_vec()).unwrap();
        let (a, louder, other) = (print(&[1.0, 0.0]), print(&[9.0, 0.0]), print(&[0.0, 1.0]));
        assert!((a.similarity(&louder) - 1.0).abs() < 1e-6);
        assert!(a.similarity(&other).abs() < 1e-6);
        assert!(a.similarity(&print(&[1.0, 0.0, 0.0])).abs() < 1e-6);
        let average = VoicePrint::average(&[a.clone(), other]).unwrap();
        assert!((average.similarity(&a) - 0.707).abs() < 0.001);
        assert!(VoicePrint::new(vec![0.0, 0.0]).is_none());
        assert!(VoicePrint::average(&[]).is_none());
    }
}
