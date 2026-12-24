use audioadapter_buffers::direct::InterleavedSlice;
use daemon_domain::audio::{AudioClip, AudioError};
use rubato::{Fft, FixedSync, Resampler};

const CHUNK: usize = 1024;

/// Converts a whole clip to the sample rate of the device.
pub(crate) fn resample(clip: &AudioClip, target: u32) -> Result<Vec<f32>, AudioError> {
    let samples = clip.samples();
    if clip.sample_rate() == target || samples.is_empty() {
        return Ok(samples.to_vec());
    }
    convert(samples, clip.sample_rate(), target)
        .map_err(|error| AudioError::Playback(format!("reamostragem: {error}")))
}

fn convert(samples: &[f32], from: u32, to: u32) -> Result<Vec<f32>, Box<dyn std::error::Error>> {
    let mut resampler = Fft::<f32>::new(from as usize, to as usize, CHUNK, 1, FixedSync::Both)?;
    let input = InterleavedSlice::new(samples, 1, samples.len())?;
    let output = resampler.process_all(&input, samples.len(), None)?;
    Ok(output.take_data())
}

/// Converts a continuous stream, block by block.
pub(crate) struct StreamResampler {
    /// Absent when the rates are already equal.
    fft: Option<Fft<f32>>,
    pending: Vec<f32>,
}

impl StreamResampler {
    pub fn new(from: u32, to: u32) -> Result<Self, AudioError> {
        let fft = if from == to {
            None
        } else {
            let fft = Fft::new(from as usize, to as usize, CHUNK, 1, FixedSync::Input)
                .map_err(|error| AudioError::Capture(format!("reamostragem: {error}")))?;
            Some(fft)
        };
        Ok(Self {
            fft,
            pending: Vec::new(),
        })
    }

    pub fn push(&mut self, samples: &[f32], output: &mut Vec<f32>) {
        let Some(fft) = &mut self.fft else {
            output.extend_from_slice(samples);
            return;
        };
        self.pending.extend_from_slice(samples);
        let mut consumed = 0;
        loop {
            let needed = fft.input_frames_next();
            let Some(block) = self.pending.get(consumed..consumed + needed) else {
                break;
            };
            consumed += needed;
            // The block has the exact size requested, so neither step can fail.
            if let Ok(input) = InterleavedSlice::new(block, 1, needed)
                && let Ok(converted) = fft.process(&input, None)
            {
                output.extend(converted.take_data());
            }
        }
        self.pending.drain(..consumed);
    }
}

#[cfg(test)]
mod tests {
    use std::f32::consts::TAU;

    use super::*;

    #[test]
    fn duration_and_level_are_preserved() {
        let tone: Vec<f32> = (0..24_000)
            .map(|i| (TAU * 440.0 * i as f32 / 24_000.0).sin() * 0.5)
            .collect();
        let clip = AudioClip::new(tone, 24_000).unwrap();
        for rate in [24_000, 44_100, 48_000] {
            let output = resample(&clip, rate).unwrap();
            assert_eq!(output.len(), rate as usize);
            let middle = &output[output.len() / 4..output.len() * 3 / 4];
            let peak = middle.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
            assert!((peak - 0.5).abs() < 0.02, "{rate}: {peak}");
        }
    }

    #[test]
    fn streams_keep_their_duration() {
        for rate in [16_000, 44_100, 48_000] {
            let mut resampler = StreamResampler::new(rate, 16_000).unwrap();
            let mut output = Vec::new();
            for block in vec![0.25; rate as usize * 2].chunks(333) {
                resampler.push(block, &mut output);
            }
            let missing = 32_000_usize.abs_diff(output.len());
            assert!(missing < 1_000, "{rate}: {missing}");
            assert!((output[16_000] - 0.25).abs() < 0.01);
        }
    }
}
