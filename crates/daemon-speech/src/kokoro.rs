use std::{
    collections::HashMap,
    fmt::Display,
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
use tokio::sync::{mpsc, oneshot};
use tracing::debug;

use crate::{
    chunks::split,
    phonemes::{Accent, phonemize},
    vocabulary::token,
    worker::Worker,
};

const SAMPLE_RATE: u32 = 24_000;
/// Each voice has one style vector for every possible number of tokens.
const STYLE_SIZE: usize = 256;
/// Sentences waiting for synthesis; more than this only wastes work if cancelled.
const QUEUE: usize = 4;

#[derive(Debug, Clone, PartialEq)]
pub struct KokoroSettings {
    /// Holds `model.onnx` and the `voices` directory.
    pub directory: PathBuf,
    pub speed: f64,
    /// Above 1, a higher and younger voice, at the same speed.
    pub pitch: f64,
    pub threads: usize,
}

/// Keeps the model loaded in a thread of its own, away from the async runtime.
#[derive(Debug)]
pub struct Kokoro {
    worker: Worker<Request>,
}

#[derive(Debug)]
struct Request {
    text: SpeakableText,
    voice: VoiceId,
    reply: oneshot::Sender<Result<AudioClip, TtsError>>,
}

impl Kokoro {
    /// Returns when the model is loaded and ready to speak.
    pub async fn load(
        environment: Environment,
        settings: KokoroSettings,
    ) -> Result<Self, TtsError> {
        let (ready, loaded) = oneshot::channel();
        let worker = Worker::spawn("kokoro", QUEUE, move |queue| {
            match Engine::load(&environment, settings) {
                Ok(engine) => {
                    if ready.send(Ok(())).is_ok() {
                        serve(engine, queue);
                    }
                }
                Err(error) => {
                    // Nobody is waiting if the caller gave up loading.
                    let _ = ready.send(Err(error));
                }
            }
        })
        .map_err(failed)?;
        loaded.await.map_err(|_| stopped())??;
        Ok(Self { worker })
    }
}

#[async_trait]
impl TextToSpeech for Kokoro {
    async fn synthesize(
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

fn serve(mut engine: Engine, mut queue: mpsc::Receiver<Request>) {
    while let Some(request) = queue.blocking_recv() {
        // Speech that was interrupted no longer needs to be synthesized.
        if request.reply.is_closed() {
            continue;
        }
        let result = engine.synthesize(request.text.as_str(), &request.voice);
        let _ = request.reply.send(result);
    }
}

struct Engine {
    session: Session,
    voices: HashMap<VoiceId, Vec<f32>>,
    settings: KokoroSettings,
}

impl Engine {
    fn load(environment: &Environment, settings: KokoroSettings) -> Result<Self, TtsError> {
        let model = settings.directory.join("model.onnx");
        if !model.is_file() {
            return Err(TtsError::ModelUnavailable(format!(
                "{} não existe; execute scripts/download-models.sh",
                model.display()
            )));
        }
        let started = Instant::now();
        let session = open(environment, &model, settings.threads).map_err(failed)?;
        debug!(elapsed = ?started.elapsed(), "speech model loaded");
        Ok(Self {
            session,
            voices: HashMap::new(),
            settings,
        })
    }

    fn synthesize(&mut self, text: &str, voice: &VoiceId) -> Result<AudioClip, TtsError> {
        let accent = Accent::of_voice(&voice.0).ok_or_else(|| unknown(voice))?;
        self.ensure_voice(voice)?;

        let started = Instant::now();
        let phonemes = phonemize(text, accent)?;
        let phonemized = started.elapsed();
        let mut samples = Vec::new();
        for chunk in split(&phonemes) {
            samples.extend(self.infer(&chunk, voice)?);
        }
        // Playing it faster raises the whole voice, and it was made slower by as
        // much. Nothing is lost, unlike when a finished voice is processed.
        let sample_rate = (f64::from(SAMPLE_RATE) * self.settings.pitch).round() as u32;
        let clip = AudioClip::new(samples, sample_rate).map_err(failed)?;
        debug!(
            ?phonemized,
            total = ?started.elapsed(),
            audio = ?clip.duration(),
            "sentence synthesized"
        );
        Ok(clip)
    }

    fn infer(&mut self, phonemes: &str, voice: &VoiceId) -> Result<Vec<f32>, TtsError> {
        let tokens: Vec<i64> = phonemes.chars().filter_map(token).collect();
        let style = self
            .voices
            .get(voice)
            .and_then(|styles| {
                styles
                    .as_chunks::<STYLE_SIZE>()
                    .0
                    .get(tokens.len().checked_sub(1)?)
            })
            .ok_or_else(|| TtsError::Failed("frase com tamanho inválido".to_owned()))?
            .to_vec();
        // The model expects a zero before and after the sentence.
        let mut input = Vec::with_capacity(tokens.len() + 2);
        input.push(0);
        input.extend(tokens);
        input.push(0);

        let speed = (self.settings.speed / self.settings.pitch) as f32;
        run(&mut self.session, input, style, speed).map_err(failed)
    }

    fn ensure_voice(&mut self, voice: &VoiceId) -> Result<(), TtsError> {
        if self.voices.contains_key(voice) {
            return Ok(());
        }
        let mut mixed: Vec<f32> = Vec::new();
        let parts: Vec<&str> = voice.0.split('+').collect();
        for part in &parts {
            // The name becomes part of a path, so it cannot leave the directory.
            let is_plain =
                !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
            if !is_plain {
                return Err(unknown(voice));
            }
            let file = self.settings.directory.join("voices").join(part);
            let bytes = fs::read(file.with_extension("bin")).map_err(|_| unknown(voice))?;
            let styles = read_floats(&bytes);
            if mixed.is_empty() {
                mixed = vec![0.0; styles.len()];
            }
            for (sum, value) in mixed.iter_mut().zip(styles) {
                *sum += value / parts.len() as f32;
            }
        }
        self.voices.insert(voice.clone(), mixed);
        Ok(())
    }
}

fn open(environment: &Environment, model: &Path, threads: usize) -> ort::Result<Session> {
    Session::builder(environment)?
        .with_intra_threads(threads)?
        // Idle threads would otherwise spin and burn CPU between sentences.
        .with_config_entry("session.intra_op.allow_spinning", "0")?
        .commit_from_file(model)
}

fn run(
    session: &mut Session,
    tokens: Vec<i64>,
    style: Vec<f32>,
    speed: f32,
) -> ort::Result<Vec<f32>> {
    let outputs = session.run(ort::inputs![
        "input_ids" => Tensor::from_array(([1, tokens.len()], tokens))?,
        "style" => Tensor::from_array(([1, STYLE_SIZE], style))?,
        "speed" => Tensor::from_array(([1], vec![speed]))?,
    ])?;
    let (_, samples) = outputs[0].try_extract_tensor::<f32>()?;
    Ok(samples.to_vec())
}

fn read_floats(bytes: &[u8]) -> Vec<f32> {
    bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|bytes| f32::from_le_bytes(*bytes))
        .collect()
}

fn failed(error: impl Display) -> TtsError {
    TtsError::Failed(error.to_string())
}

fn stopped() -> TtsError {
    TtsError::Failed("o sintetizador parou".to_owned())
}

fn unknown(voice: &VoiceId) -> TtsError {
    TtsError::UnknownVoice(voice.0.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_missing_model_is_explained() {
        let environment = ort::environment::init().build().unwrap();
        let error = Kokoro::load(
            environment,
            KokoroSettings {
                directory: PathBuf::from("/nonexistent"),
                speed: 1.0,
                pitch: 1.0,
                threads: 1,
            },
        )
        .await
        .unwrap_err();
        assert!(error.to_string().contains("download-models.sh"), "{error}");
    }

    #[test]
    fn voice_files_are_little_endian_floats() {
        assert_eq!(read_floats(&[0, 0, 128, 63, 0, 0, 0, 191]), [1.0, -0.5]);
    }
}
