//! Supertonic 3: reads the letters directly, without a phonetic dictionary, and
//! refines the voice from noise in a few steps.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    time::Instant,
};

use async_trait::async_trait;
use daemon_domain::{
    audio::AudioClip,
    normalize::SpeakableText,
    speech::{TextToSpeech, TtsError, VoiceId},
};
use ort::{environment::Environment, session::Session, value::Tensor};
use serde::{Deserialize, de::DeserializeOwned};
use tracing::debug;
use unicode_normalization::UnicodeNormalization;

use crate::synthesizer::{Synthesize, Synthesizer, failed, open, unknown};

/// The same noise every time, so that a sentence always sounds the same.
const SEED: u64 = 0x5eed;
/// Quieter than this is silence at the edges, which would slow the speech down.
const SILENCE: f32 = 0.004;
/// Left before the voice, in seconds, so that it does not start abruptly.
const START: f64 = 0.03;
/// The breath after a sentence, and after a comma.
const BREATH: f64 = 0.28;
const SHORT_BREATH: f64 = 0.1;
/// How loud the voice should be, whichever it is, without distorting.
const LOUDNESS: f32 = 0.11;
const PEAK: f32 = 0.9;

#[derive(Debug, Clone, PartialEq)]
pub struct SupertonicSettings {
    /// Holds the models and the `voices` directory.
    pub directory: PathBuf,
    pub speed: f64,
    /// Above 1, a higher and younger voice, at the same speed.
    pub pitch: f64,
    /// More of them sound better and take longer.
    pub steps: u64,
    pub threads: usize,
}

/// Voices are identified by language and name, as in "pt/F1".
#[derive(Debug)]
pub struct Supertonic(Synthesizer);

impl Supertonic {
    /// Returns when the model is loaded and ready to speak.
    pub async fn load(
        environment: Environment,
        settings: SupertonicSettings,
    ) -> Result<Self, TtsError> {
        Synthesizer::start("supertonic", move || Engine::load(&environment, settings))
            .await
            .map(Self)
    }
}

#[async_trait]
impl TextToSpeech for Supertonic {
    async fn synthesize(
        &self,
        text: &SpeakableText,
        voice: &VoiceId,
    ) -> Result<AudioClip, TtsError> {
        self.0.synthesize(text, voice).await
    }
}

#[derive(Debug, Deserialize)]
struct Description {
    ae: Encoder,
    ttl: Latent,
}

#[derive(Debug, Deserialize)]
struct Encoder {
    sample_rate: u32,
    base_chunk_size: usize,
}

#[derive(Debug, Deserialize)]
struct Latent {
    chunk_compress_factor: usize,
    latent_dim: usize,
}

#[derive(Debug, Deserialize)]
struct VoiceFile {
    style_ttl: Style,
    style_dp: Style,
}

#[derive(Debug, Deserialize)]
struct Style {
    data: Vec<Vec<Vec<f32>>>,
    dims: Vec<usize>,
}

impl Style {
    fn tensor(&self) -> ort::Result<Tensor<f32>> {
        let data: Vec<f32> = self.data.iter().flatten().flatten().copied().collect();
        Tensor::from_array((self.dims.clone(), data))
    }
}

struct Engine {
    duration: Session,
    encoder: Session,
    estimator: Session,
    vocoder: Session,
    description: Description,
    /// The number of each character.
    characters: Vec<i64>,
    voices: HashMap<String, VoiceFile>,
    settings: SupertonicSettings,
}

fn read<T: DeserializeOwned>(file: &Path) -> Result<T, TtsError> {
    let text = fs::read_to_string(file).map_err(|_| {
        TtsError::ModelUnavailable(format!(
            "{} não existe; execute scripts/download-models.sh",
            file.display()
        ))
    })?;
    serde_json::from_str(&text).map_err(failed)
}

impl Engine {
    fn load(environment: &Environment, settings: SupertonicSettings) -> Result<Self, TtsError> {
        let directory = settings.directory.clone();
        let description = read(&directory.join("tts.json"))?;
        let characters = read(&directory.join("unicode_indexer.json"))?;
        let session =
            |name: &str| open(environment, &directory.join(name), settings.threads).map_err(failed);
        Ok(Self {
            duration: session("duration_predictor.onnx")?,
            encoder: session("text_encoder.onnx")?,
            estimator: session("vector_estimator.onnx")?,
            vocoder: session("vocoder.onnx")?,
            description,
            characters,
            voices: HashMap::new(),
            settings,
        })
    }

    fn infer(&mut self, text: &str, language: &str, name: &str) -> ort::Result<Vec<f32>> {
        let tokens = tokens(text, language, &self.characters);
        let length = tokens.len();
        let style = &self.voices[name];
        let ids = Tensor::from_array(([1, length], tokens))?;
        let text_mask = Tensor::from_array(([1, 1, length], vec![1.0_f32; length]))?;
        let outputs = self.duration.run(ort::inputs![
            "text_ids" => &ids,
            "style_dp" => &style.style_dp.tensor()?,
            "text_mask" => &text_mask,
        ])?;
        let predicted = outputs["duration"].try_extract_tensor::<f32>()?.1[0];
        let seconds = f64::from(predicted) * self.settings.pitch / self.settings.speed;

        let voice = style.style_ttl.tensor()?;
        let outputs = self.encoder.run(ort::inputs![
            "text_ids" => &ids,
            "style_ttl" => &voice,
            "text_mask" => &text_mask,
        ])?;
        let (shape, meaning) = outputs["text_emb"].try_extract_tensor::<f32>()?;
        let meaning = Tensor::from_array((shape.to_vec(), meaning.to_vec()))?;

        let Description { ae, ttl } = &self.description;
        let samples = (seconds * f64::from(ae.sample_rate)) as usize;
        let frames = samples
            .div_ceil(ae.base_chunk_size * ttl.chunk_compress_factor)
            .max(1);
        let depth = ttl.latent_dim * ttl.chunk_compress_factor;
        let mask = Tensor::from_array(([1, 1, frames], vec![1.0_f32; frames]))?;
        let steps = Tensor::from_array(([1], vec![self.settings.steps as f32]))?;
        let mut latent = noise(depth * frames);
        for step in 0..self.settings.steps {
            let outputs = self.estimator.run(ort::inputs![
                "noisy_latent" => Tensor::from_array(([1, depth, frames], latent))?,
                "text_emb" => &meaning,
                "style_ttl" => &voice,
                "latent_mask" => &mask,
                "text_mask" => &text_mask,
                "current_step" => Tensor::from_array(([1], vec![step as f32]))?,
                "total_step" => &steps,
            ])?;
            latent = outputs["denoised_latent"]
                .try_extract_tensor::<f32>()?
                .1
                .to_vec();
        }
        let outputs = self.vocoder.run(ort::inputs![
            "latent" => Tensor::from_array(([1, depth, frames], latent))?,
        ])?;
        let wave = outputs["wav_tts"].try_extract_tensor::<f32>()?.1;
        Ok(wave[..samples.min(wave.len())].to_vec())
    }

    fn ensure_voice(&mut self, voice: &VoiceId, name: &str) -> Result<(), TtsError> {
        if self.voices.contains_key(name) {
            return Ok(());
        }
        // The name becomes part of a path, so it cannot leave the directory.
        if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric()) {
            return Err(unknown(voice));
        }
        let file = self.settings.directory.join("voices").join(name);
        let style = read(&file.with_extension("json")).map_err(|_| unknown(voice))?;
        self.voices.insert(name.to_owned(), style);
        Ok(())
    }
}

impl Synthesize for Engine {
    fn synthesize(&mut self, text: &str, voice: &VoiceId) -> Result<AudioClip, TtsError> {
        let (language, name) = voice.0.split_once('/').ok_or_else(|| unknown(voice))?;
        self.ensure_voice(voice, name)?;
        let started = Instant::now();
        let samples = self.infer(text, language, name).map_err(failed)?;
        // Playing it faster raises the whole voice, and it was made slower by as
        // much. Nothing is lost, unlike when a finished voice is processed.
        let rate = f64::from(self.description.ae.sample_rate) * self.settings.pitch;
        let breath = if text.trim_end().ends_with([',', ';', ':']) {
            SHORT_BREATH
        } else {
            BREATH
        };
        let mut samples = trim(&samples, (rate * START) as usize).to_vec();
        level(&mut samples);
        samples.resize(samples.len() + (rate * breath) as usize, 0.0);
        let clip = AudioClip::new(samples, rate.round() as u32).map_err(failed)?;
        debug!(total = ?started.elapsed(), audio = ?clip.duration(), "sentence synthesized");
        Ok(clip)
    }
}

/// The letters and accents apart, between marks that tell the language.
fn tokens(text: &str, language: &str, characters: &[i64]) -> Vec<i64> {
    let text = text.trim();
    let end = if text.ends_with(|c: char| c.is_alphanumeric()) {
        "."
    } else {
        ""
    };
    format!("<{language}>{text}{end}</{language}>")
        .nfkd()
        .map(|c| characters.get(c as usize).copied().unwrap_or(-1))
        .collect()
}

fn trim(samples: &[f32], margin: usize) -> &[f32] {
    let is_voice = |sample: &f32| sample.abs() > SILENCE;
    let Some(start) = samples.iter().position(is_voice) else {
        return samples;
    };
    let end = samples.iter().rposition(is_voice).unwrap_or(start);
    &samples[start.saturating_sub(margin)..(end + margin).min(samples.len())]
}

/// Brings the voice to a comfortable volume.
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

/// Normally distributed.
fn noise(length: usize) -> Vec<f32> {
    let mut state = SEED;
    let mut uniform = || {
        // SplitMix64.
        state = state.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = state;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((mixed ^ (mixed >> 31)) >> 11) as f64 / (1_u64 << 53) as f64
    };
    (0..length)
        .map(|_| {
            // Box-Muller. The first one cannot be zero, because of the logarithm.
            let radius = (-2.0 * (1.0 - uniform()).ln()).sqrt();
            (radius * (std::f64::consts::TAU * uniform()).cos()) as f32
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noise_is_normal() {
        let noise = noise(20_000);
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

    #[test]
    fn accents_are_separate_and_sentences_end() {
        let characters: Vec<i64> = (0..0x400).collect();
        let text: String = tokens("olá", "pt", &characters)
            .iter()
            .filter_map(|c| char::from_u32(*c as u32))
            .collect();
        assert_eq!(text, "<pt>ola\u{301}.</pt>");
    }

    #[tokio::test]
    async fn a_missing_model_is_explained() {
        let settings = SupertonicSettings {
            directory: PathBuf::from("/nonexistent"),
            speed: 1.0,
            pitch: 1.0,
            steps: 1,
            threads: 1,
        };
        let environment = ort::environment::init().build().unwrap();
        let error = Supertonic::load(environment, settings).await.unwrap_err();
        assert!(error.to_string().contains("download-models.sh"), "{error}");
    }
}
