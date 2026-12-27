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

use crate::synthesizer::{Noise, Synthesize, Synthesizer, failed, finish, missing, open, unknown};

const SEED: u64 = 0x5eed;

#[derive(Debug, Clone, PartialEq)]
pub struct SupertonicSettings {
    pub directory: PathBuf,
    pub speed: f64,
    pub pitch: f64,
    pub steps: u64,
    pub threads: usize,
}

#[derive(Debug)]
pub struct Supertonic(Synthesizer);

impl Supertonic {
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
    characters: Vec<i64>,
    voices: HashMap<String, VoiceFile>,
    settings: SupertonicSettings,
}

fn read<T: DeserializeOwned>(file: &Path) -> Result<T, TtsError> {
    let text = fs::read_to_string(file).map_err(|_| missing(file))?;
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
        let mut latent = Noise::new(SEED).take(depth * frames, 1.0);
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
        let rate = f64::from(self.description.ae.sample_rate) * self.settings.pitch;
        let clip = finish(&samples, rate, text)?;
        debug!(total = ?started.elapsed(), audio = ?clip.duration(), "sentence synthesized");
        Ok(clip)
    }
}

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

#[cfg(test)]
mod tests {
    use super::*;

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
