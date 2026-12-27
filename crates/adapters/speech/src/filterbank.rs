use std::{f32::consts::TAU, sync::Arc};

use realfft::{RealFftPlanner, RealToComplex};

pub const BANDS: usize = 80;

const SAMPLE_RATE: f32 = 16_000.0;
const WINDOW: usize = 400;
const STEP: usize = 160;
const FFT: usize = 512;
const LOWEST: f32 = 20.0;
const PREEMPHASIS: f32 = 0.97;
const POVEY: f32 = 0.85;

pub struct Filterbank {
    window: Vec<f32>,
    bands: Vec<Vec<(usize, f32)>>,
    fft: Arc<dyn RealToComplex<f32>>,
}

impl Filterbank {
    pub fn new() -> Self {
        let window = (0..WINDOW)
            .map(|i| (0.5 - 0.5 * (TAU * i as f32 / (WINDOW - 1) as f32).cos()).powf(POVEY))
            .collect();
        let (low, high) = (mel(LOWEST), mel(SAMPLE_RATE / 2.0));
        let width = (high - low) / (BANDS + 1) as f32;
        let bands = (0..BANDS)
            .map(|band| {
                let left = low + band as f32 * width;
                (0..FFT / 2)
                    .filter_map(|bin| {
                        let at = (mel(bin as f32 * SAMPLE_RATE / FFT as f32) - left) / width;
                        let weight = at.min(2.0 - at);
                        (weight > 0.0).then_some((bin, weight))
                    })
                    .collect()
            })
            .collect();
        Self {
            window,
            bands,
            fft: RealFftPlanner::new().plan_fft_forward(FFT),
        }
    }

    pub fn features(&self, samples: &[f32]) -> Vec<f32> {
        let mut features = Vec::new();
        let mut spectrum = self.fft.make_output_vec();
        let mut start = 0;
        while let Some(frame) = samples.get(start..start + WINDOW) {
            start += STEP;
            let mean = frame.iter().sum::<f32>() / WINDOW as f32;
            let mut buffer = vec![0.0; FFT];
            let mut previous = frame[0] - mean;
            for (i, sample) in frame.iter().enumerate() {
                let sample = sample - mean;
                buffer[i] = (sample - PREEMPHASIS * previous) * self.window[i];
                previous = sample;
            }
            if self.fft.process(&mut buffer, &mut spectrum).is_err() {
                continue;
            }
            features.extend(self.bands.iter().map(|band| {
                let energy: f32 = band
                    .iter()
                    .map(|(bin, weight)| spectrum[*bin].norm_sqr() * weight)
                    .sum();
                energy.max(f32::EPSILON).ln()
            }));
        }
        center(&mut features);
        features
    }
}

fn mel(frequency: f32) -> f32 {
    1127.0 * (1.0 + frequency / 700.0).ln()
}

fn center(features: &mut [f32]) {
    let frames = features.len() / BANDS;
    for band in 0..BANDS {
        let mean = features.iter().skip(band).step_by(BANDS).sum::<f32>() / frames.max(1) as f32;
        for value in features.iter_mut().skip(band).step_by(BANDS) {
            *value -= mean;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tone_stands_out_in_its_band() {
        let tone = |frequency: f32| {
            let mut samples = vec![0.0; 8_000];
            samples.extend((0..8_000).map(|i| (TAU * frequency * i as f32 / SAMPLE_RATE).sin()));
            let features = Filterbank::new().features(&samples);
            assert_eq!(features.len(), 98 * BANDS);
            let last = &features[97 * BANDS..];
            (0..BANDS)
                .max_by(|a, b| last[*a].total_cmp(&last[*b]))
                .unwrap()
        };
        let (low, high) = (tone(300.0), tone(3_000.0));
        assert!((8..=14).contains(&low), "{low}");
        assert!((50..=57).contains(&high), "{high}");
    }

    #[test]
    fn short_clips_have_no_features() {
        assert!(Filterbank::new().features(&[0.0; 100]).is_empty());
    }
}
