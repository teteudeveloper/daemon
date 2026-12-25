//! What every voice engine has in common: a thread of its own, away from the
//! async runtime, which keeps the model loaded.

use std::{fmt::Display, path::Path};

use daemon_domain::{
    audio::AudioClip,
    normalize::SpeakableText,
    speech::{TtsError, VoiceId},
};
use ort::{environment::Environment, session::Session};
use tokio::sync::{mpsc, oneshot};

use crate::worker::Worker;

/// Sentences waiting for synthesis; more than this only wastes work if cancelled.
const QUEUE: usize = 4;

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
    /// Returns when the engine is loaded.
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
                // Nobody is waiting if the caller gave up loading.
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
        // Speech that was interrupted no longer needs to be synthesized.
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
        // Idle threads would otherwise spin and burn CPU between sentences.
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
