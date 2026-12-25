use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use cpal::{
    Device, FromSample, SampleFormat, SizedSample, Stream, SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use daemon_domain::{
    audio::AudioError,
    listening::{AudioInput, InputMode, SpeechEvent, UtteranceId},
};
use ort::environment::Environment;
use rtrb::{Consumer, Producer, RingBuffer};
use tokio::sync::mpsc;
use tracing::{debug, info, warn};

use crate::{
    device::is_notice,
    echo::EchoCanceller,
    resample::StreamResampler,
    segmenter::{FRAME, SAMPLE_RATE, Segmenter},
    vad::VoiceDetector,
};

const BUFFER_SECONDS: usize = 2;
const POLL: Duration = Duration::from_millis(20);
const RETRY: Duration = Duration::from_secs(2);
/// A microphone that delivers nothing for this long is considered lost.
const STALLED: Duration = Duration::from_secs(3);
/// After speaking, for how long the echo is still cancelled. It takes some
/// processing, so it is not kept when the conversation is over.
const CONVERSATION: Duration = Duration::from_secs(12);
/// Between attempts to cancel the echo, after a failure.
const ECHO_RETRY: Duration = Duration::from_secs(60);
/// Events waiting for the orchestrator.
const QUEUE: usize = 32;

/// Listens from a thread of its own and reports speech.
#[derive(Debug)]
pub struct Microphone {
    controls: Arc<Controls>,
}

#[derive(Debug)]
struct Controls {
    mode: AtomicU8,
    discarded: Mutex<Vec<UtteranceId>>,
    concluded: Mutex<Vec<(UtteranceId, Duration)>>,
    /// The bits of a number from 0 to 1.
    level: AtomicU32,
    /// Milliseconds of silence that end an utterance.
    patience: AtomicU32,
    closed: AtomicBool,
}

impl Microphone {
    /// Loads the voice detector and starts listening. The microphone itself may
    /// be missing: it is used as soon as it appears. `runtime` is where
    /// temporary files go.
    pub fn start(
        environment: Environment,
        vad_model: PathBuf,
        runtime: PathBuf,
        mode: InputMode,
        patience: Duration,
    ) -> Result<(Self, mpsc::Receiver<SpeechEvent>), AudioError> {
        let detector = VoiceDetector::load(&environment, &vad_model)?;
        let (events, receiver) = mpsc::channel(QUEUE);
        let controls = Arc::new(Controls {
            mode: AtomicU8::new(encode(mode)),
            discarded: Mutex::default(),
            concluded: Mutex::default(),
            level: AtomicU32::new(0),
            patience: AtomicU32::new(millis(patience)),
            closed: AtomicBool::new(false),
        });
        let listener = Listener {
            controls: Arc::clone(&controls),
            detector,
            segmenter: Segmenter::new(patience),
            events,
            runtime,
            overheard: None,
            echo_failed: None,
        };
        thread::Builder::new()
            .name("microphone".to_owned())
            .spawn(move || listener.run())
            .map_err(|error| AudioError::Capture(error.to_string()))?;
        Ok((Self { controls }, receiver))
    }
}

impl AudioInput for Microphone {
    fn set_mode(&self, mode: InputMode) {
        self.controls.mode.store(encode(mode), Ordering::Release);
    }

    fn set_patience(&self, patience: Duration) {
        self.controls
            .patience
            .store(millis(patience), Ordering::Relaxed);
    }

    fn conclude(&self, id: UtteranceId, after: Duration) {
        self.controls
            .concluded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((id, after));
    }

    fn level(&self) -> f32 {
        f32::from_bits(self.controls.level.load(Ordering::Relaxed))
    }

    fn discard(&self, id: UtteranceId) {
        self.controls
            .discarded
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(id);
    }
}

impl Drop for Microphone {
    fn drop(&mut self) {
        self.controls.closed.store(true, Ordering::Release);
    }
}

fn millis(duration: Duration) -> u32 {
    u32::try_from(duration.as_millis()).unwrap_or(u32::MAX)
}

fn encode(mode: InputMode) -> u8 {
    match mode {
        InputMode::Listening => 0,
        InputMode::Paused => 1,
        InputMode::Released => 2,
        InputMode::Overhearing => 3,
    }
}

struct Listener {
    controls: Arc<Controls>,
    detector: VoiceDetector,
    segmenter: Segmenter,
    events: mpsc::Sender<SpeechEvent>,
    runtime: PathBuf,
    /// When the assistant was last speaking or busy.
    overheard: Option<Instant>,
    /// When cancelling the echo last failed.
    echo_failed: Option<Instant>,
}

/// The orchestrator is gone, so there is nobody left to listen for.
struct Closed;

impl Listener {
    fn run(mut self) {
        let mut input: Option<Input> = None;
        let mut failing = false;
        while !self.controls.closed.load(Ordering::Acquire) {
            if self.is_mode(InputMode::Released) {
                input = None;
                // The person turned it off after talking, not to be ignored.
                for event in self.segmenter.finish() {
                    if self.send(event).is_err() {
                        return;
                    }
                }
                self.detector.reset();
                thread::sleep(POLL);
                continue;
            }
            let Some(open) = &mut input else {
                match Input::open() {
                    Ok(opened) => {
                        info!(sample_rate = opened.sample_rate, "microphone opened");
                        failing = false;
                        input = Some(opened);
                    }
                    Err(error) => {
                        // Once per outage, or the log would fill up.
                        if !failing {
                            warn!(%error, "microphone unavailable, will keep trying");
                            failing = true;
                        }
                        thread::sleep(RETRY);
                    }
                }
                continue;
            };
            if self.is_mode(InputMode::Overhearing) {
                self.overheard = Some(Instant::now());
            }
            if let Some(better) = self.better_than(open) {
                *open = better;
                self.detector.reset();
            }
            let frames = open.read();
            if open.is_lost() {
                warn!("microphone lost");
                input = None;
                if self.reset().is_err() {
                    return;
                }
                continue;
            }
            let cancelled = open.echo.is_some();
            if self.process(&frames, cancelled).is_err() {
                return;
            }
            thread::sleep(POLL);
        }
    }

    fn is_mode(&self, mode: InputMode) -> bool {
        self.controls.mode.load(Ordering::Acquire) == encode(mode)
    }

    /// Another way of listening, when the current one is not the best for what
    /// the assistant is doing.
    fn better_than(&mut self, current: &Input) -> Option<Input> {
        if self.is_mode(InputMode::Overhearing) {
            let failed = self
                .echo_failed
                .is_some_and(|moment| moment.elapsed() < ECHO_RETRY);
            if current.echo.is_some() || failed {
                return None;
            }
            return match Input::without_echo(&self.runtime) {
                Ok(input) => {
                    debug!("cancelling the echo");
                    Some(input)
                }
                Err(error) => {
                    warn!(%error, "the assistant cannot be interrupted while speaking");
                    self.echo_failed = Some(Instant::now());
                    None
                }
            };
        }
        let over = self
            .overheard
            .is_none_or(|moment| moment.elapsed() > CONVERSATION);
        if current.echo.is_some() && over && self.segmenter.is_idle() {
            // When it fails, the current one still works.
            return Input::open().ok();
        }
        None
    }

    fn process(&mut self, frames: &[Vec<f32>], cancelled: bool) -> Result<(), Closed> {
        let discarded = std::mem::take(
            &mut *self
                .controls
                .discarded
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for id in discarded {
            self.segmenter.discard(id);
        }
        let concluded = std::mem::take(
            &mut *self
                .controls
                .concluded
                .lock()
                .unwrap_or_else(PoisonError::into_inner),
        );
        for (id, after) in concluded {
            self.segmenter.conclude(id, after);
        }
        let hearing = self.is_mode(InputMode::Listening)
            || (cancelled && self.is_mode(InputMode::Overhearing));
        if !hearing {
            return self.reset();
        }
        if let Some(frame) = frames.last() {
            let level = loudness(frame).to_bits();
            self.controls.level.store(level, Ordering::Relaxed);
        }
        let patience = self.controls.patience.load(Ordering::Relaxed);
        self.segmenter
            .set_patience(Duration::from_millis(patience.into()));
        for frame in frames {
            let probability = match self.detector.probability(frame) {
                Ok(probability) => probability,
                Err(error) => {
                    warn!(%error, "frame skipped");
                    continue;
                }
            };
            for event in self.segmenter.push(frame, probability, Instant::now()) {
                self.send(event)?;
            }
        }
        Ok(())
    }

    fn reset(&mut self) -> Result<(), Closed> {
        self.detector.reset();
        match self.segmenter.reset() {
            Some(event) => self.send(event),
            None => Ok(()),
        }
    }

    fn send(&self, event: SpeechEvent) -> Result<(), Closed> {
        self.events.blocking_send(event).map_err(|_| Closed)
    }
}

/// An open microphone, delivering 16 kHz frames.
struct Input {
    /// Keeps the device recording for as long as it exists.
    _stream: Option<Stream>,
    /// Used instead of the device, while the assistant speaks.
    echo: Option<EchoCanceller>,
    queue: Consumer<f32>,
    resampler: StreamResampler,
    pending: Vec<f32>,
    sample_rate: u32,
    broken: Arc<AtomicBool>,
    last_audio: Instant,
}

impl Input {
    fn open() -> Result<Self, AudioError> {
        let device = cpal::default_host()
            .default_input_device()
            .ok_or_else(|| AudioError::Capture("nenhum microfone padrão".to_owned()))?;
        let config = choose_config(&device)?;
        let sample_rate = config.sample_rate();
        let (samples, queue) = RingBuffer::new(sample_rate as usize * BUFFER_SECONDS);
        let broken = Arc::new(AtomicBool::new(false));
        let stream = match config.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, &config, samples, &broken),
            SampleFormat::I16 => build::<i16>(&device, &config, samples, &broken),
            SampleFormat::I32 => build::<i32>(&device, &config, samples, &broken),
            other => Err(AudioError::Capture(format!(
                "formato {other} não suportado"
            ))),
        }?;
        stream.play().map_err(unavailable)?;
        Ok(Self {
            _stream: Some(stream),
            echo: None,
            queue,
            resampler: StreamResampler::new(sample_rate, SAMPLE_RATE)?,
            pending: Vec::new(),
            sample_rate,
            broken,
            last_audio: Instant::now(),
        })
    }

    fn without_echo(runtime: &Path) -> Result<Self, AudioError> {
        let broken = Arc::new(AtomicBool::new(false));
        let (echo, queue) = EchoCanceller::start(runtime, &broken)?;
        Ok(Self {
            _stream: None,
            echo: Some(echo),
            queue,
            resampler: StreamResampler::new(SAMPLE_RATE, SAMPLE_RATE)?,
            pending: Vec::new(),
            sample_rate: SAMPLE_RATE,
            broken,
            last_audio: Instant::now(),
        })
    }

    fn read(&mut self) -> Vec<Vec<f32>> {
        let mut captured = vec![0.0; self.queue.slots()];
        let filled = self.queue.pop_partial_slice(&mut captured).0.len();
        captured.truncate(filled);
        if !captured.is_empty() {
            self.last_audio = Instant::now();
        }
        self.resampler.push(&captured, &mut self.pending);
        let complete = self.pending.len() - self.pending.len() % FRAME;
        let frames = self.pending[..complete]
            .chunks(FRAME)
            .map(<[f32]>::to_vec)
            .collect();
        self.pending.drain(..complete);
        frames
    }

    fn is_lost(&mut self) -> bool {
        self.echo.as_mut().is_some_and(EchoCanceller::is_lost)
            || self.broken.load(Ordering::Acquire)
            || self.last_audio.elapsed() > STALLED
    }
}

/// From 0, a quiet room, to 1, someone talking close to the microphone.
fn loudness(frame: &[f32]) -> f32 {
    const QUIET: f32 = -50.0;
    const LOUD: f32 = -18.0;
    let energy: f32 = frame.iter().map(|sample| sample * sample).sum();
    let decibels = 10.0 * (energy / frame.len().max(1) as f32).max(1e-10).log10();
    ((decibels - QUIET) / (LOUD - QUIET)).clamp(0.0, 1.0)
}

fn choose_config(device: &Device) -> Result<SupportedStreamConfig, AudioError> {
    let exact = device
        .supported_input_configs()
        .map_err(unavailable)?
        .filter(|range| {
            range.channels() <= 2
                && matches!(range.sample_format(), SampleFormat::F32 | SampleFormat::I16)
        })
        .filter_map(|range| range.try_with_sample_rate(SAMPLE_RATE))
        // Mono first: the system knows how to mix the channels of its devices.
        .min_by_key(|config| {
            (
                config.channels(),
                config.sample_format() != SampleFormat::F32,
            )
        });
    match exact {
        Some(config) => Ok(config),
        None => device.default_input_config().map_err(unavailable),
    }
}

fn build<T>(
    device: &Device,
    config: &SupportedStreamConfig,
    mut samples: Producer<f32>,
    broken: &Arc<AtomicBool>,
) -> Result<Stream, AudioError>
where
    T: SizedSample,
    f32: FromSample<T>,
{
    let channels = usize::from(config.channels());
    let scale = 1.0 / f32::from(config.channels());
    let on_error = Arc::clone(broken);
    device
        .build_input_stream(
            config.config(),
            // Real-time thread: no allocation, locking, logging or I/O in here.
            move |data: &[T], _: &_| {
                for frame in data.chunks_exact(channels) {
                    let sum: f32 = frame.iter().map(|s| f32::from_sample_(*s)).sum();
                    // A full buffer means nobody is reading; dropping is all we can do.
                    let _ = samples.push(sum * scale);
                }
            },
            move |error: cpal::Error| {
                if is_notice(&error) {
                    debug!(%error, "microphone notice");
                } else {
                    on_error.store(true, Ordering::Release);
                }
            },
            None,
        )
        .map_err(unavailable)
}

fn unavailable(error: impl std::fmt::Display) -> AudioError {
    AudioError::Capture(error.to_string())
}
