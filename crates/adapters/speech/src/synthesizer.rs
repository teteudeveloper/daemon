use std::{fmt::Display, path::Path};

use daemon_domain::{
    audio::AudioClip,
    normalize::SpeakableText,
    speech::{TtsError, VoiceId},
};
use ort::{environment::Environment, session::Session};
use tokio::sync::{mpsc, oneshot};

use crate::worker::Worker;

const QUEUE: usize = 4;
const SILENCE: f32 = 0.004;
const START: f64 = 0.03;
const BREATH: f64 = 0.28;
const SHORT_BREATH: f64 = 0.1;
const LOUDNESS: f32 = 0.11;
const PEAK: f32 = 0.9;

pub(crate) trait Synthesize {
    fn synthesize(&mut self, text: &str, voice: &VoiceId) -> Result<AudioClip, TtsError>;
}

#[derive(Debug)]
pub(crate) struct Synthesizer {
    worker: Worker<Request>,
}

#[derive(Debug)]
struct Request {
    text: SpeakableText,
    voice: VoiceId,
    reply: oneshot::Sender<Result<AudioClip, TtsError>>,
}

impl Synthesizer {
    pub async fn start<E: Synthesize>(
        name: &'static str,
        load: impl FnOnce() -> Result<E, TtsError> + Send + 'static,
    ) -> Result<Self, TtsError> {
        let (ready, loaded) = oneshot::channel();
        let worker = Worker::spawn(name, QUEUE, move |queue| match load() {
            Ok(engine) => {
                if ready.send(Ok(())).is_ok() {
                    serve(engine, queue);
                }
            }
            Err(error) => {
                let _ = ready.send(Err(error));
            }
        })
        .map_err(failed)?;
        loaded.await.map_err(|_| stopped())??;
        Ok(Self { worker })
    }

    pub async fn synthesize(
        &self,
        text: &SpeakableText,
        voice: &VoiceId,
    ) -> Result<AudioClip, TtsError> {
        let (reply, answer) = oneshot::channel();
        let request = Request {
            text: text.clone(),
            voice: voice.clone(),
            reply,
        };
        self.worker.send(request).await.map_err(|_| stopped())?;
        answer.await.map_err(|_| stopped())?
    }
}

fn serve(mut engine: impl Synthesize, mut queue: mpsc::Receiver<Request>) {
    while let Some(request) = queue.blocking_recv() {
        if request.reply.is_closed() {
            continue;
        }
        let result = engine.synthesize(request.text.as_str(), &request.voice);
        let _ = request.reply.send(result);
    }
}

pub(crate) fn open(
    environment: &Environment,
    model: &Path,
    threads: usize,
) -> ort::Result<Session> {
    Session::builder(environment)?
        .with_intra_threads(threads)?
        .with_config_entry("session.intra_op.allow_spinning", "0")?
        .commit_from_file(model)
}

pub(crate) fn failed(error: impl Display) -> TtsError {
    TtsError::Failed(error.to_string())
}

fn stopped() -> TtsError {
    TtsError::Failed("o sintetizador parou".to_owned())
}

pub(crate) fn unknown(voice: &VoiceId) -> TtsError {
    TtsError::UnknownVoice(voice.0.clone())
}

pub(crate) fn missing(file: &Path) -> TtsError {
    TtsError::ModelUnavailable(format!(
        "{} não existe; execute scripts/download-models.sh",
        file.display()
    ))
}

pub(crate) fn finish(samples: &[f32], rate: f64, text: &str) -> Result<AudioClip, TtsError> {
    let breath = if text.trim_end().ends_with([',', ';', ':']) {
        SHORT_BREATH
    } else {
        BREATH
    };
    let mut samples = trim(samples, (rate * START) as usize).to_vec();
    level(&mut samples);
    samples.resize(samples.len() + (rate * breath) as usize, 0.0);
    AudioClip::new(samples, rate.round() as u32).map_err(failed)
}

fn trim(samples: &[f32], margin: usize) -> &[f32] {
    let is_voice = |sample: &f32| sample.abs() > SILENCE;
    let Some(start) = samples.iter().position(is_voice) else {
        return samples;
    };
    let end = samples.iter().rposition(is_voice).unwrap_or(start);
    &samples[start.saturating_sub(margin)..(end + margin).min(samples.len())]
}

fn level(samples: &mut [f32]) {
    let voiced: Vec<f32> = samples
        .iter()
        .map(|sample| sample * sample)
        .filter(|power| *power > SILENCE * SILENCE * 9.0)
        .collect();
    let peak = samples.iter().fold(0.0_f32, |peak, x| peak.max(x.abs()));
    if voiced.is_empty() || peak == 0.0 {
        return;
    }
    let loudness = (voiced.iter().sum::<f32>() / voiced.len() as f32).sqrt();
    let gain = (LOUDNESS / loudness).min(PEAK / peak);
    for sample in samples {
        *sample *= gain;
    }
}

#[derive(Debug)]
pub(crate) struct Noise(u64);

impl Noise {
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    fn uniform(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    }

    pub fn take(&mut self, length: usize, spread: f32) -> Vec<f32> {
        (0..length)
            .map(|_| {
                let radius = (-2.0 * (1.0 - self.uniform()).ln()).sqrt();
                (radius * (std::f64::consts::TAU * self.uniform()).cos()) as f32 * spread
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_normal() {
        let noise = Noise::new(1).take(20_000, 1.0);
        let mean = noise.iter().sum::<f32>() / 20_000.0;
        let spread = noise.iter().map(|x| x * x).sum::<f32>() / 20_000.0;
        assert!(mean.abs() < 0.03 && (spread - 1.0).abs() < 0.05);
    }

    #[test]
    fn silence_around_the_voice_is_removed() {
        let mut samples = vec![0.0; 100];
        samples[40] = 0.5;
        samples[50] = -0.5;
        assert_eq!(trim(&samples, 5).len(), 20);
        assert_eq!(trim(&[0.0; 10], 5).len(), 10);
    }

    #[test]
    fn the_volume_is_even_and_never_distorts() {
        let mut low = [0.05, -0.05];
        level(&mut low);
        assert!((low[0] - LOUDNESS).abs() < 1e-5);
        let mut uneven = vec![0.02; 1000];
        uneven[0] = 0.8;
        level(&mut uneven);
        assert!(uneven[0] <= PEAK + 1e-5);
    }
}
