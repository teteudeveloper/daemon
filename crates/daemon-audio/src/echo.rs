//! A microphone that does not hear the speakers, provided by PipeWire.

use std::{
    fs,
    io::Read,
    path::Path,
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use daemon_domain::audio::AudioError;
use rtrb::{Consumer, Producer, RingBuffer};

use crate::segmenter::SAMPLE_RATE;

const CONFIG: &str = include_str!("echo-cancel.conf");
const SOURCE: &str = "daemon_echo_source";
/// It must be this source or nothing: any other would bring the echo back.
const STRICT: &str = "{ node.dont-fallback = true, node.dont-reconnect = true }";
const STARTING: Duration = Duration::from_secs(3);
const POLL: Duration = Duration::from_millis(30);
const BUFFER_SECONDS: usize = 2;

/// Both programs end along with this.
#[derive(Debug)]
pub(crate) struct EchoCanceller {
    canceller: Process,
    recorder: Process,
}

/// Ended when dropped.
#[derive(Debug)]
struct Process(Child);

impl Drop for Process {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl EchoCanceller {
    /// Returns once there is audio, delivered at [`SAMPLE_RATE`].
    pub fn start(
        directory: &Path,
        broken: &Arc<AtomicBool>,
    ) -> Result<(Self, Consumer<f32>), AudioError> {
        let config = directory.join("echo-cancel.conf");
        fs::create_dir_all(directory).map_err(failed)?;
        fs::write(&config, CONFIG).map_err(failed)?;
        let mut command = command("pipewire");
        command.arg("-c").arg(&config).stdout(Stdio::null());
        let mut canceller = Process(command.spawn().map_err(failed)?);

        let deadline = Instant::now() + STARTING;
        while Instant::now() < deadline {
            if let Some(status) = canceller.0.try_wait().map_err(failed)? {
                return Err(failed(format!("pipewire: {status}")));
            }
            // Fails at once while the source does not exist yet.
            let (mut recorder, queue) = record(broken)?;
            while Instant::now() < deadline {
                if !queue.is_empty() {
                    broken.store(false, Ordering::Release);
                    let echo = Self {
                        canceller,
                        recorder,
                    };
                    return Ok((echo, queue));
                }
                if recorder.0.try_wait().map_err(failed)?.is_some() {
                    break;
                }
                thread::sleep(POLL);
            }
            thread::sleep(POLL);
        }
        Err(failed("sem áudio a tempo"))
    }

    pub fn is_lost(&mut self) -> bool {
        [&mut self.canceller, &mut self.recorder]
            .into_iter()
            .any(|process| !matches!(process.0.try_wait(), Ok(None)))
    }
}

fn record(broken: &Arc<AtomicBool>) -> Result<(Process, Consumer<f32>), AudioError> {
    let rate = SAMPLE_RATE.to_string();
    let mut process = Process(
        command("pw-record")
            .args(["--target", SOURCE, "--rate", &rate, "--channels", "1"])
            .args(["--format", "f32", "--latency", "20ms", "--raw"])
            .args(["--properties", STRICT, "-"])
            .stdout(Stdio::piped())
            .spawn()
            .map_err(failed)?,
    );
    let output = process.0.stdout.take().ok_or_else(|| failed("sem saída"))?;
    let (samples, queue) = RingBuffer::new(SAMPLE_RATE as usize * BUFFER_SECONDS);
    let broken = Arc::clone(broken);
    thread::Builder::new()
        .name("echo-reader".to_owned())
        .spawn(move || {
            forward(output, samples);
            broken.store(true, Ordering::Release);
        })
        .map_err(failed)?;
    Ok((process, queue))
}

/// Until the program ends.
fn forward(mut output: impl Read, mut samples: Producer<f32>) {
    let mut buffer = [0; 4096];
    let mut filled = 0;
    while let Ok(count @ 1..) = output.read(&mut buffer[filled..]) {
        filled += count;
        let whole = filled - filled % 4;
        for bytes in buffer[..whole].as_chunks::<4>().0 {
            // A full buffer means nobody is reading, and the audio is dropped.
            let _ = samples.push(f32::from_le_bytes(*bytes));
        }
        buffer.copy_within(whole..filled, 0);
        filled -= whole;
    }
}

/// The program ends if this one does, even if it crashes.
fn command(program: &str) -> Command {
    let mut command = Command::new("setpriv");
    command
        .args(["--pdeathsig", "TERM", "--", program])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    command
}

fn failed(error: impl std::fmt::Display) -> AudioError {
    AudioError::Capture(format!("cancelamento de eco: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Delivers a few bytes at a time, cutting samples in the middle.
    struct Trickle(Vec<u8>);

    impl Read for Trickle {
        fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
            let count = self.0.len().min(3).min(buffer.len());
            for (to, from) in buffer.iter_mut().zip(self.0.drain(..count)) {
                *to = from;
            }
            Ok(count)
        }
    }

    #[test]
    fn samples_survive_being_cut() {
        let bytes = [0.5_f32, -1.0, 0.25]
            .iter()
            .flat_map(|sample| sample.to_le_bytes())
            .collect();
        let (samples, mut queue) = RingBuffer::new(8);
        forward(Trickle(bytes), samples);
        let received: Vec<f32> = std::iter::from_fn(|| queue.pop().ok()).collect();
        assert_eq!(received, [0.5, -1.0, 0.25]);
    }
}
