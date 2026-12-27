use std::{
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use daemon_domain::{
    audio::AudioClip,
    language::{Language, choose_language, is_short},
    speech::{SpeechToText, SttError, SttHint, SttPass, Transcript},
};
use tokio::sync::{mpsc, oneshot};
use tracing::debug;
#[cfg(feature = "vulkan")]
use tracing::{info, warn};
use whisper_rs::{
    FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters, WhisperState,
};

use crate::worker::Worker;

const WAKE_TOKENS: i32 = 64;
const MAX_VOCABULARY: usize = 550;
const SAMPLE_RATE: u32 = 16_000;
const WINDOW: usize = SAMPLE_RATE as usize * 28;
const QUEUE: usize = 4;
const MIN_SAMPLES: usize = SAMPLE_RATE as usize * 11 / 10;
const POSITIONS_PER_SECOND: f64 = 50.0;
const MAX_POSITIONS: i32 = 1500;
const PADDING: Duration = Duration::from_millis(600);
const MAX_NO_SPEECH: f32 = 0.6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WhisperSettings {
    pub directory: PathBuf,
    pub wake_model: String,
    pub main_model: String,
    pub threads: usize,
}

#[derive(Debug)]
pub struct Whisper {
    worker: Worker<Request>,
}

#[derive(Debug)]
struct Request {
    audio: AudioClip,
    hint: SttHint,
    reply: oneshot::Sender<Result<Transcript, SttError>>,
}

impl Whisper {
    pub async fn load(settings: WhisperSettings) -> Result<Self, SttError> {
        let (ready, loaded) = oneshot::channel();
        let worker = Worker::spawn(
            "whisper",
            QUEUE,
            move |mut queue: mpsc::Receiver<Request>| {
                let mut models = match Models::load(&settings) {
                    Ok(models) => models,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready.send(Ok(())).is_err() {
                    return;
                }
                while let Some(request) = queue.blocking_recv() {
                    if !request.reply.is_closed() {
                        let result = models.transcribe(&request.audio, &request.hint);
                        let _ = request.reply.send(result);
                    }
                }
            },
        )
        .map_err(|error| SttError::Failed(error.to_string()))?;
        loaded.await.map_err(|_| stopped())??;
        Ok(Self { worker })
    }
}

#[async_trait]
impl SpeechToText for Whisper {
    async fn transcribe(&self, audio: AudioClip, hint: SttHint) -> Result<Transcript, SttError> {
        let (reply, answer) = oneshot::channel();
        let request = Request { audio, hint, reply };
        self.worker.send(request).await.map_err(|_| stopped())?;
        answer.await.map_err(|_| stopped())?
    }
}

struct Models {
    wake: WhisperState,
    main: WhisperState,
    fits_window: bool,
    threads: usize,
}

impl Models {
    fn load(settings: &WhisperSettings) -> Result<Self, SttError> {
        whisper_rs::install_logging_hooks();
        let started = Instant::now();
        let model = |name: &str| settings.directory.join(format!("ggml-{name}.bin"));
        let gpu = dedicated_gpu();
        let mut models = Self {
            wake: open(&model(&settings.wake_model), None)?,
            main: open(&model(&settings.main_model), gpu)?,
            fits_window: gpu.is_none(),
            threads: settings.threads,
        };
        models.warm_up(settings.threads)?;
        debug!(elapsed = ?started.elapsed(), "transcription models loaded");
        Ok(models)
    }

    fn warm_up(&mut self, threads: usize) -> Result<(), SttError> {
        let silence = [0.0; MIN_SAMPLES];
        let language = Language::from_tag("pt-BR");
        let hint = SttHint {
            pass: SttPass::Wake,
            default_language: language.clone(),
            assistant_name: None,
            vocabulary: "".into(),
        };
        let positions = encoder_positions(Duration::ZERO);
        for model in [&mut self.wake, &mut self.main] {
            run(model, &silence, &language, &hint, threads, positions)?;
        }
        Ok(())
    }

    fn transcribe(&mut self, audio: &AudioClip, hint: &SttHint) -> Result<Transcript, SttError> {
        if audio.sample_rate() != SAMPLE_RATE {
            return Err(SttError::Failed("o áudio deve ter 16 kHz".to_owned()));
        }
        let started = Instant::now();
        let mut samples = audio.samples().to_vec();
        samples.resize(samples.len().max(MIN_SAMPLES), 0.0);

        let transcript = match hint.pass {
            SttPass::Wake => {
                let language = hint.default_language.clone();
                let positions = encoder_positions(audio.duration());
                let text = run(
                    &mut self.wake,
                    &samples,
                    &language,
                    hint,
                    self.threads,
                    positions,
                )?;
                Transcript {
                    text,
                    language,
                    language_confidence: 1.0,
                }
            }
            SttPass::CarefulWake => {
                let language = hint.default_language.clone();
                let positions = self.main_positions(audio.duration());
                let text = run(
                    &mut self.main,
                    &samples,
                    &language,
                    hint,
                    self.threads,
                    positions,
                )?;
                Transcript {
                    text,
                    language,
                    language_confidence: 1.0,
                }
            }
            SttPass::Full => {
                let speech = audio.duration().saturating_sub(PADDING);
                self.transcribe_all(&samples, speech, hint)?
            }
        };
        debug!(
            pass = ?hint.pass,
            audio = ?audio.duration(),
            elapsed = ?started.elapsed(),
            "speech transcribed"
        );
        Ok(transcript)
    }
}

impl Models {
    fn main_positions(&self, audio: Duration) -> i32 {
        if self.fits_window {
            encoder_positions(audio)
        } else {
            0
        }
    }

    fn transcribe_all(
        &mut self,
        samples: &[f32],
        speech: Duration,
        hint: &SttHint,
    ) -> Result<Transcript, SttError> {
        let default = &hint.default_language;
        let threads = self.threads;
        let positions = self.main_positions(speech + PADDING);
        let choose = |state: &mut WhisperState| {
            let (detected, confidence) = detect(state, samples, threads)?;
            let chosen = choose_language(detected, confidence, speech, default);
            Ok::<_, SttError>((chosen, confidence))
        };
        let (wake, main) = (&mut self.wake, &mut self.main);
        let (text, guess) = thread::scope(|scope| {
            let guess = (!is_short(speech)).then(|| scope.spawn(|| choose(wake)));
            let text = run(main, samples, default, hint, threads, positions);
            (text, guess.map(|guess| guess.join().map_err(|_| stopped())))
        });
        let text = text?;
        let assumed = Transcript {
            text,
            language: default.clone(),
            language_confidence: 1.0,
        };
        let Some(guess) = guess else {
            return Ok(assumed);
        };
        let (language, confidence) = guess??;
        if language == *default {
            return Ok(Transcript {
                language_confidence: confidence,
                ..assumed
            });
        }
        let (language, confidence) = choose(main)?;
        if language == *default {
            return Ok(assumed);
        }
        Ok(Transcript {
            text: run(main, samples, &language, hint, threads, positions)?,
            language,
            language_confidence: confidence,
        })
    }
}

fn encoder_positions(audio: Duration) -> i32 {
    const MARGIN: i32 = 128;
    const MIN_POSITIONS: i32 = 384;
    let needed = (audio.as_secs_f64() * POSITIONS_PER_SECOND).ceil() as i32 + MARGIN;
    needed.clamp(MIN_POSITIONS, MAX_POSITIONS)
}

#[cfg(feature = "vulkan")]
fn dedicated_gpu() -> Option<i32> {
    let gpu = crate::graphics::has_vulkan()
        .then(whisper_rs::vulkan::list_devices)
        .unwrap_or_default()
        .into_iter()
        .find(|device| is_dedicated(&device.name));
    match gpu {
        Some(gpu) => {
            info!(name = gpu.name, "transcribing on the graphics card");
            Some(gpu.id)
        }
        None => {
            warn!("no dedicated graphics card found, transcribing on the processor");
            None
        }
    }
}

#[cfg(not(feature = "vulkan"))]
fn dedicated_gpu() -> Option<i32> {
    None
}

#[cfg(any(test, feature = "vulkan"))]
fn is_dedicated(name: &str) -> bool {
    [
        "NVIDIA",
        "Radeon RX",
        "Radeon Pro",
        "Arc(TM)",
        "Intel(R) Arc",
    ]
    .iter()
    .any(|brand| name.contains(brand))
}

fn open(model: &Path, gpu: Option<i32>) -> Result<WhisperState, SttError> {
    if !model.is_file() {
        return Err(SttError::ModelUnavailable(format!(
            "{} (execute scripts/download-models.sh)",
            model.display()
        )));
    }
    let mut parameters = WhisperContextParameters::default();
    parameters.use_gpu(gpu.is_some());
    parameters.gpu_device(gpu.unwrap_or_default());
    parameters.flash_attn(true);
    WhisperContext::new_with_params(model, parameters)
        .and_then(|context| context.create_state())
        .map_err(failed)
}

fn detect(
    state: &mut WhisperState,
    samples: &[f32],
    threads: usize,
) -> Result<(Language, f32), SttError> {
    state.pcm_to_mel(samples, threads).map_err(failed)?;
    let (id, probabilities) = state.lang_detect(0, threads).map_err(failed)?;
    let language = whisper_rs::get_lang_str(id).unwrap_or_default();
    let confidence = usize::try_from(id)
        .ok()
        .and_then(|id| probabilities.get(id))
        .copied()
        .unwrap_or_default();
    Ok((Language::from_tag(language), confidence))
}

fn run(
    state: &mut WhisperState,
    samples: &[f32],
    language: &Language,
    hint: &SttHint,
    threads: usize,
    encoder_positions: i32,
) -> Result<String, SttError> {
    let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
    params.set_n_threads(i32::try_from(threads).unwrap_or(1));
    params.set_language(Some(language.code()));
    params.set_audio_ctx(encoder_positions);
    params.set_no_context(true);
    params.set_no_timestamps(samples.len() < WINDOW);
    params.set_suppress_nst(true);
    params.set_print_special(false);
    params.set_print_progress(false);
    params.set_print_realtime(false);
    params.set_print_timestamps(false);
    if hint.pass != SttPass::Full {
        params.set_temperature_inc(0.0);
        params.set_max_tokens(WAKE_TOKENS);
    }
    if let Some(name) = &hint.assistant_name {
        params.set_initial_prompt(&prompt(name, &hint.vocabulary));
    }
    state.full(params, samples).map_err(failed)?;

    let mut text = String::new();
    for segment in state.as_iter() {
        if segment.no_speech_probability() <= MAX_NO_SPEECH {
            text.push_str(&segment.to_str_lossy().map_err(failed)?);
        }
    }
    Ok(text.trim().to_owned())
}

fn prompt(name: &str, vocabulary: &str) -> String {
    let mut text = format!("O nome do assistente é {name}.");
    if !vocabulary.is_empty() {
        let end = vocabulary.floor_char_boundary(MAX_VOCABULARY);
        text.push_str(&format!(" Ele conhece {}.", &vocabulary[..end]));
    }
    text.replace('\0', "")
}

fn failed(error: whisper_rs::WhisperError) -> SttError {
    SttError::Failed(error.to_string())
}

fn stopped() -> SttError {
    SttError::Failed("o transcritor parou".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_missing_model_is_explained() {
        let error = Whisper::load(WhisperSettings {
            directory: PathBuf::from("/nonexistent"),
            wake_model: "base".to_owned(),
            main_model: "small".to_owned(),
            threads: 1,
        })
        .await
        .unwrap_err();
        assert!(error.to_string().contains("download-models.sh"), "{error}");
    }

    #[test]
    fn integrated_graphics_are_not_dedicated() {
        assert!(is_dedicated("NVIDIA GeForce RTX 3050 6GB Laptop GPU"));
        assert!(is_dedicated("AMD Radeon RX 7600 (RADV NAVI33)"));
        assert!(!is_dedicated("Intel(R) Graphics (RPL-P)"));
        assert!(!is_dedicated("AMD Radeon Graphics (RADV PHOENIX)"));
    }

    #[test]
    fn the_encoder_window_follows_the_audio() {
        assert_eq!(encoder_positions(Duration::from_secs(1)), 384);
        assert_eq!(encoder_positions(Duration::from_secs(10)), 628);
        assert_eq!(encoder_positions(Duration::from_secs(60)), 1500);
    }
}
