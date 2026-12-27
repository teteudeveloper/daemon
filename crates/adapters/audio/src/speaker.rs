use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, RecvTimeoutError},
    },
    thread,
    time::{Duration, Instant},
};

use async_trait::async_trait;
use daemon_domain::audio::{AudioClip, AudioError, AudioOutput};
use tokio::sync::oneshot;

use crate::{device::Output, resample::resample};

/// The device is released after this long, so an idle assistant costs nothing
/// and the next speech follows the current default output.
const IDLE: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(5);
/// Time for the last samples to travel from the buffer to the actual speaker.
const TAIL: Duration = Duration::from_millis(150);
/// A device that takes nothing for this long is considered lost.
const STALLED: Duration = Duration::from_secs(2);

/// Plays clips in order, from a thread of its own.
#[derive(Debug)]
pub struct Speaker {
    commands: mpsc::Sender<Command>,
    /// Grows with each stop; commands from an older generation are ignored.
    generation: Arc<AtomicU64>,
    ducked: Arc<AtomicBool>,
}

type Reply = oneshot::Sender<Result<(), AudioError>>;

#[derive(Debug)]
struct Command {
    /// Without a clip, the command waits for the buffer to be heard.
    clip: Option<AudioClip>,
    generation: u64,
    reply: Reply,
}

impl Speaker {
    pub fn new() -> Result<Self, AudioError> {
        let (commands, queue) = mpsc::channel();
        let generation = Arc::new(AtomicU64::new(0));
        let current = Arc::clone(&generation);
        let ducked = Arc::new(AtomicBool::new(false));
        let quiet = Arc::clone(&ducked);
        thread::Builder::new()
            .name("speaker".to_owned())
            .spawn(move || {
                Player {
                    output: None,
                    current,
                    ducked: quiet,
                    handled: 0,
                }
                .serve(&queue);
            })
            .map_err(|error| AudioError::Playback(error.to_string()))?;
        Ok(Self {
            commands,
            generation,
            ducked,
        })
    }

    async fn send(&self, clip: Option<AudioClip>) -> Result<(), AudioError> {
        let (reply, answer) = oneshot::channel();
        let command = Command {
            clip,
            generation: self.generation.load(Ordering::Acquire),
            reply,
        };
        self.commands.send(command).map_err(|_| stopped())?;
        answer.await.map_err(|_| stopped())?
    }
}

#[async_trait]
impl AudioOutput for Speaker {
    async fn play(&self, clip: AudioClip) -> Result<(), AudioError> {
        self.send(Some(clip)).await
    }

    async fn drain(&self) -> Result<(), AudioError> {
        self.send(None).await
    }

    fn stop(&self) {
        self.generation.fetch_add(1, Ordering::AcqRel);
    }

    fn duck(&self, quiet: bool) {
        self.ducked.store(quiet, Ordering::Release);
    }
}

struct Player {
    output: Option<Output>,
    current: Arc<AtomicU64>,
    ducked: Arc<AtomicBool>,
    /// The last generation whose leftovers were discarded.
    handled: u64,
}

impl Player {
    fn serve(mut self, queue: &mpsc::Receiver<Command>) {
        let mut idle_since = Instant::now();
        loop {
            let command = if self.output.is_some() {
                // Wakes up often enough to silence buffered audio on request.
                match queue.recv_timeout(POLL * 4) {
                    Ok(command) => command,
                    Err(RecvTimeoutError::Timeout) => {
                        self.discard_if_stopped();
                        if idle_since.elapsed() > IDLE {
                            self.output = None;
                        }
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                }
            } else {
                match queue.recv() {
                    Ok(command) => command,
                    Err(_) => return,
                }
            };
            self.discard_if_stopped();
            let result = match &command.clip {
                Some(clip) => self.play(clip, command.generation),
                None => self.drain(command.generation),
            };
            let _ = command.reply.send(result);
            idle_since = Instant::now();
        }
    }

    fn is_stopped(&self, generation: u64) -> bool {
        self.current.load(Ordering::Acquire) != generation
    }

    fn discard_if_stopped(&mut self) {
        let current = self.current.load(Ordering::Acquire);
        if current == self.handled {
            return;
        }
        self.handled = current;
        if let Some(output) = &self.output {
            output.discard();
            // New audio must not enter while the old one is being dropped.
            let started = Instant::now();
            while output.is_discarding() && !output.is_broken() {
                if started.elapsed() > STALLED {
                    self.output = None;
                    return;
                }
                thread::sleep(POLL);
            }
        }
    }

    fn play(&mut self, clip: &AudioClip, generation: u64) -> Result<(), AudioError> {
        // Unplugging headphones breaks the stream; a second attempt resumes the
        // clip on whatever became the default output.
        let mut played = 0.0;
        for _ in 0..2 {
            match self.feed(clip, &mut played, generation) {
                Err(Lost) => self.output = None,
                Ok(result) => return result,
            }
        }
        Err(AudioError::Playback(
            "o dispositivo de áudio parou de responder".to_owned(),
        ))
    }

    /// `played` is the fraction of the clip already sent, whatever the sample rate.
    fn feed(
        &mut self,
        clip: &AudioClip,
        played: &mut f64,
        generation: u64,
    ) -> Result<Result<(), AudioError>, Lost> {
        if self.output.as_ref().is_some_and(Output::is_broken) {
            self.output = None;
        }
        let output = match &mut self.output {
            Some(output) => output,
            empty => match Output::open(clip.sample_rate(), &self.ducked) {
                Ok(output) => empty.insert(output),
                Err(error) => return Ok(Err(error)),
            },
        };
        let samples = match resample(clip, output.sample_rate) {
            Ok(samples) => samples,
            Err(error) => return Ok(Err(error)),
        };
        let mut position = (samples.len() as f64 * *played) as usize;
        let mut last_progress = Instant::now();
        while position < samples.len() {
            if self.current.load(Ordering::Acquire) != generation {
                self.discard_if_stopped();
                return Ok(Ok(()));
            }
            let (sent, _) = output.samples.push_partial_slice(&samples[position..]);
            if !sent.is_empty() {
                position += sent.len();
                last_progress = Instant::now();
            } else if output.is_broken() || last_progress.elapsed() > STALLED {
                *played = position as f64 / samples.len() as f64;
                return Err(Lost);
            }
            if position < samples.len() {
                thread::sleep(POLL);
            }
        }
        Ok(Ok(()))
    }

    fn drain(&mut self, generation: u64) -> Result<(), AudioError> {
        let started = Instant::now();
        while let Some(output) = &self.output {
            if self.is_stopped(generation) {
                self.discard_if_stopped();
                return Ok(());
            }
            if output.is_broken() || started.elapsed() > STALLED {
                self.output = None;
                return Err(AudioError::Playback(
                    "o dispositivo de áudio parou antes do fim".to_owned(),
                ));
            }
            if output.is_drained() {
                thread::sleep(TAIL);
                break;
            }
            thread::sleep(POLL);
        }
        Ok(())
    }
}

/// The device disappeared midway.
struct Lost;

fn stopped() -> AudioError {
    AudioError::Playback("a reprodução foi encerrada".to_owned())
}
