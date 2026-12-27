use std::{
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
use tracing::{debug, warn};

use crate::{
    pieces::Pieces,
    synthesizer::{Noise, Synthesize, Synthesizer, failed, finish, missing, open, unknown},
};

const RATE: u32 = 24_000;
const DEPTH: usize = 32;
const LAYERS: usize = 6;
const HEADS: usize = 16;
const HEAD: usize = 64;
const DECODER_STATE: usize = 526_720;
const SPREAD: f32 = 0.547_722_6;
const FRAMES_PER_SECOND: f64 = 12.5;
const LETTERS_PER_SECOND: f64 = 7.0;
const MIN_FRAMES: usize = 6;
const END: f32 = -4.0;
const SEEDS: [u64; 3] = [0x5eed, 0xfeed, 0xbead];

#[derive(Debug, Clone, PartialEq)]
pub struct PocketSettings {
    pub directory: PathBuf,
    pub pitch: f64,
    pub threads: usize,
}

#[derive(Debug)]
pub struct Pocket(Synthesizer);

impl Pocket {
    pub const VOICE: &'static str = "erinome";

    pub async fn load(
        environment: Environment,
        settings: PocketSettings,
    ) -> Result<Self, TtsError> {
        Synthesizer::start("pocket", move || Engine::load(&environment, settings))
            .await
            .map(Self)
    }
}

#[async_trait]
impl TextToSpeech for Pocket {
    async fn synthesize(
        &self,
        text: &SpeakableText,
        voice: &VoiceId,
    ) -> Result<AudioClip, TtsError> {
        self.0.synthesize(text, voice).await
    }
}

struct Engine {
    speaker: Session,
    decoder: Session,
    pieces: Pieces,
    voice: Vec<f32>,
    pitch: f64,
}

impl Engine {
    fn load(environment: &Environment, settings: PocketSettings) -> Result<Self, TtsError> {
        let directory = &settings.directory;
        let session =
            |name: &str| open(environment, &directory.join(name), settings.threads).map_err(failed);
        let pieces = fs::read_to_string(existing(&directory.join("tokenizer.json"))?)
            .map_err(failed)
            .and_then(|text| Pieces::parse(&text).map_err(failed))?;
        let voice = fs::read(existing(&directory.join("voice.bin"))?).map_err(failed)?;
        let voice: Vec<f32> = voice
            .as_chunks()
            .0
            .iter()
            .map(|bytes| f32::from_le_bytes(*bytes))
            .collect();
        if voice.is_empty() || !voice.len().is_multiple_of(LAYERS * 2 * HEADS * HEAD) {
            return Err(failed("o arquivo da voz está incompleto"));
        }
        Ok(Self {
            speaker: session("flow_lm.onnx")?,
            decoder: session("mimi_decoder.onnx")?,
            pieces,
            voice,
            pitch: settings.pitch,
        })
    }

    fn speak(&mut self, text: &str, seed: u64) -> ort::Result<Option<Vec<f32>>> {
        let words = text.split_whitespace().count();
        let tail = if words <= 4 { 5 } else { 3 };
        let seconds = text.chars().count() as f64 / LETTERS_PER_SECOND + 2.0;
        let limit = (seconds * FRAMES_PER_SECOND) as usize;
        let mut noise = Noise::new(seed);
        let mut draw = || Tensor::from_array(([1, DEPTH], noise.take(DEPTH, SPREAD)));

        let tokens = self.pieces.encode(text);
        let shape = [
            LAYERS,
            2,
            1,
            self.voice.len() / (LAYERS * 2 * HEADS * HEAD),
            HEADS,
            HEAD,
        ];
        let mut outputs = self.speaker.run(ort::inputs![
            "tokens" => Tensor::from_array(([1, tokens.len()], tokens))?,
            "latent" => Tensor::<f32>::from_array(([1_usize, 0, DEPTH], Vec::new()))?,
            "noise" => draw()?,
            "cache" => Tensor::from_array((shape, self.voice.clone()))?,
        ])?;
        let mut cache = outputs.remove("cache_out");
        drop(outputs);

        let mut latent = vec![f32::NAN; DEPTH];
        let mut speech = Vec::new();
        let mut ended = None;
        for frame in 0..limit {
            let Some(previous) = cache.take() else {
                return Ok(None);
            };
            let mut outputs = self.speaker.run(ort::inputs![
                "tokens" => Tensor::<i64>::from_array(([1_usize, 0], Vec::new()))?,
                "latent" => Tensor::from_array(([1, 1, DEPTH], latent))?,
                "noise" => draw()?,
                "cache" => previous,
            ])?;
            let end = outputs["eos"].try_extract_tensor::<f32>()?.1[0];
            if ended.is_none() && frame >= MIN_FRAMES && end > END {
                ended = Some(frame);
            }
            if ended.is_some_and(|ended| frame >= ended + tail) {
                break;
            }
            latent = outputs["latent_out"]
                .try_extract_tensor::<f32>()?
                .1
                .to_vec();
            speech.extend_from_slice(&latent);
            cache = outputs.remove("cache_out");
        }
        if ended.is_none() {
            return Ok(None);
        }
        let frames = speech.len() / DEPTH;
        let outputs = self.decoder.run(ort::inputs![
            "latent" => Tensor::from_array(([1, frames, DEPTH], speech))?,
            "state" => Tensor::from_array(([DECODER_STATE], vec![0.0_f32; DECODER_STATE]))?,
            "offset" => Tensor::from_array(([1], vec![0_i64]))?,
        ])?;
        Ok(Some(
            outputs["audio"].try_extract_tensor::<f32>()?.1.to_vec(),
        ))
    }
}

impl Synthesize for Engine {
    fn synthesize(&mut self, text: &str, voice: &VoiceId) -> Result<AudioClip, TtsError> {
        if voice.0 != Pocket::VOICE {
            return Err(unknown(voice));
        }
        let started = Instant::now();
        let text = sentence(text);
        for seed in SEEDS {
            if let Some(samples) = self.speak(&text, seed).map_err(failed)? {
                let clip = finish(&samples, f64::from(RATE) * self.pitch, &text)?;
                debug!(total = ?started.elapsed(), audio = ?clip.duration(), "sentence synthesized");
                return Ok(clip);
            }
            warn!("the voice did not reach the end of the sentence");
        }
        Err(failed("a voz não terminou a frase"))
    }
}

fn existing(file: &Path) -> Result<&Path, TtsError> {
    if file.exists() {
        Ok(file)
    } else {
        Err(missing(file))
    }
}

fn sentence(text: &str) -> String {
    let text = text.trim();
    let mut letters = text.chars();
    let first = letters.next().map(|first| first.to_uppercase().to_string());
    let mut sentence = first.unwrap_or_default() + letters.as_str();
    if sentence.ends_with(char::is_alphanumeric) {
        sentence.push('.');
    }
    sentence
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sentences_start_and_end_properly() {
        assert_eq!(sentence(" ótimo dia"), "Ótimo dia.");
        assert_eq!(sentence("Tudo bem?"), "Tudo bem?");
        assert_eq!(sentence(""), "");
    }

    #[tokio::test]
    async fn a_missing_model_is_explained() {
        let settings = PocketSettings {
            directory: PathBuf::from("/nonexistent"),
            pitch: 1.0,
            threads: 1,
        };
        let environment = ort::environment::init().build().unwrap();
        let error = Pocket::load(environment, settings).await.unwrap_err();
        assert!(error.to_string().contains("download-models.sh"), "{error}");
    }
}
