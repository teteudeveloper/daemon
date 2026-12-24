//! Builds the concrete adapters from the configuration.

use std::sync::Arc;

use anyhow::{Context, Result};
use daemon_audio::Speaker;
use daemon_config::{Config, XdgPaths, load_pronunciations};
use daemon_domain::{normalize::Normalizer, speech::VoiceId};
use daemon_speech::{Kokoro, KokoroSettings, Whisper, WhisperSettings};
use ort::environment::Environment;

use crate::voice::Voice;

/// Leaves room for the rest of the system on a busy machine.
const THREADS: usize = 6;

/// ONNX Runtime allows a single environment per process, so it is shared.
pub fn onnx_environment() -> Result<Environment> {
    ort::environment::init()
        .with_name("daemon")
        .with_telemetry(false)
        .build()
        .context("não foi possível iniciar o ONNX Runtime")
}

pub async fn voice(
    config: &Config,
    paths: &XdgPaths,
    environment: &Environment,
    id: Option<&str>,
) -> Result<Voice> {
    let id = match id {
        Some(id) => id,
        None => config
            .tts
            .voices
            .get("pt-BR")
            .context("nenhuma voz em português está configurada")?,
    };
    let tts = Kokoro::load(
        environment.clone(),
        KokoroSettings {
            directory: paths.models_dir().join("kokoro"),
            speed: config.tts.speed,
            threads: THREADS,
        },
    )
    .await?;
    Ok(Voice {
        normalizer: Normalizer::new(load_pronunciations(&paths.pronunciation_file())?),
        tts: Arc::new(tts),
        output: Arc::new(Speaker::new()?),
        id: VoiceId(id.to_owned()),
    })
}

pub async fn transcriber(config: &Config, paths: &XdgPaths) -> Result<Whisper> {
    Ok(Whisper::load(WhisperSettings {
        directory: paths.models_dir().join("whisper"),
        wake_model: config.stt.wake_model.clone(),
        main_model: config.stt.main_model.clone(),
        threads: THREADS,
    })
    .await?)
}
