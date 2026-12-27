use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use cpal::{
    Device, ErrorKind, FromSample, SampleFormat, SizedSample, Stream, SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use daemon_domain::audio::AudioError;
use rtrb::{Consumer, Producer, RingBuffer};
use tracing::{debug, warn};

/// Audio kept ahead of the device. Long enough to absorb scheduling delays, and
/// irrelevant to interruptions, which discard it.
const BUFFER_MILLIS: usize = 400;
/// The volume while someone talks over the assistant.
const DUCKED: f32 = 0.25;
/// How much the volume changes at each sample, slowly enough not to click.
const FADE: f32 = 0.0005;

/// An open stream on the default output, fed through a lock-free buffer.
pub(crate) struct Output {
    /// Keeps the device playing for as long as it exists.
    _stream: Stream,
    pub samples: Producer<f32>,
    pub sample_rate: u32,
    signals: Arc<Signals>,
}

#[derive(Default)]
struct Signals {
    discard: AtomicBool,
    broken: AtomicBool,
}

impl Output {
    /// `ducked` says when to play quietly.
    pub fn open(preferred_rate: u32, ducked: &Arc<AtomicBool>) -> Result<Self, AudioError> {
        let device = cpal::default_host()
            .default_output_device()
            .ok_or_else(|| AudioError::NoOutput("nenhum dispositivo padrão".to_owned()))?;
        let config = choose_config(&device, preferred_rate)?;
        let sample_rate = config.sample_rate();
        debug!(sample_rate, format = %config.sample_format(), "audio output opened");

        let (samples, queue) = RingBuffer::new(sample_rate as usize * BUFFER_MILLIS / 1000);
        let signals = Arc::new(Signals::default());
        let stream = match config.sample_format() {
            SampleFormat::F32 => build::<f32>(&device, &config, queue, &signals, ducked),
            SampleFormat::I16 => build::<i16>(&device, &config, queue, &signals, ducked),
            SampleFormat::I32 => build::<i32>(&device, &config, queue, &signals, ducked),
            other => {
                return Err(AudioError::NoOutput(format!(
                    "formato {other} não suportado"
                )));
            }
        }?;
        stream.play().map_err(no_output)?;
        Ok(Self {
            _stream: stream,
            samples,
            sample_rate,
            signals,
        })
    }

    pub fn is_broken(&self) -> bool {
        self.signals.broken.load(Ordering::Acquire)
    }

    pub fn is_drained(&self) -> bool {
        self.samples.slots() == self.samples.buffer().capacity()
    }

    /// Makes the device drop everything still buffered.
    pub fn discard(&self) {
        self.signals.discard.store(true, Ordering::Release);
    }

    /// The device acknowledges by clearing the request.
    pub fn is_discarding(&self) -> bool {
        self.signals.discard.load(Ordering::Acquire)
    }
}

/// Prefers a format the voice can be sent in without conversion.
fn choose_config(device: &Device, rate: u32) -> Result<SupportedStreamConfig, AudioError> {
    let exact = device
        .supported_output_configs()
        .map_err(no_output)?
        .filter(|range| {
            range.channels() <= 2
                && matches!(range.sample_format(), SampleFormat::F32 | SampleFormat::I16)
        })
        .filter_map(|range| range.try_with_sample_rate(rate))
        .max_by_key(|config| {
            (
                config.sample_format() == SampleFormat::F32,
                config.channels(),
            )
        });
    match exact {
        Some(config) => Ok(config),
        None => device.default_output_config().map_err(no_output),
    }
}

fn build<T: SizedSample + FromSample<f32>>(
    device: &Device,
    config: &SupportedStreamConfig,
    mut queue: Consumer<f32>,
    signals: &Arc<Signals>,
    ducked: &Arc<AtomicBool>,
) -> Result<Stream, AudioError> {
    let channels = usize::from(config.channels());
    let in_callback = Arc::clone(signals);
    let on_error = Arc::clone(signals);
    let ducked = Arc::clone(ducked);
    let mut gain = 1.0_f32;
    device
        .build_output_stream(
            config.config(),
            // Real-time thread: no allocation, locking, logging or I/O in here.
            move |data: &mut [T], _: &_| {
                if in_callback.discard.load(Ordering::Acquire) {
                    while queue.pop().is_ok() {}
                    in_callback.discard.store(false, Ordering::Release);
                }
                let target = if ducked.load(Ordering::Acquire) {
                    DUCKED
                } else {
                    1.0
                };
                for frame in data.chunks_mut(channels) {
                    gain += (target - gain).clamp(-FADE, FADE);
                    frame.fill(T::from_sample(queue.pop().unwrap_or(0.0) * gain));
                }
            },
            move |error: cpal::Error| {
                if is_notice(&error) {
                    debug!(%error, "audio output notice");
                } else {
                    warn!(%error, "audio output lost");
                    on_error.broken.store(true, Ordering::Release);
                }
            },
            None,
        )
        .map_err(no_output)
}

/// Some reports need no action: the stream keeps working.
pub(crate) fn is_notice(error: &cpal::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::Xrun | ErrorKind::DeviceChanged | ErrorKind::RealtimeDenied
    )
}

fn no_output(error: impl std::fmt::Display) -> AudioError {
    AudioError::NoOutput(error.to_string())
}
