//! Builds the concrete adapters from the configuration.

use std::{
    collections::HashMap,
    fs, io,
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result};
use daemon_actions::{
    Boundaries, CloseApplication, FindFile, ForceClose, InstallPackage, Media, MoveFile,
    OpenApplication, OpenFile, Power, RemovePackage, RenameFile, RunCommand, RunFile, RunShell,
    Sandbox, SystemInfo, SystemRunner, TrashFile, Volume, Weather, WebSearch, describe_computer,
    installed_applications,
};
use daemon_audio::Speaker;
use daemon_brain::{Ollama, prompt::Background};
use daemon_config::{Config, XdgPaths, load_pronunciations};
use daemon_domain::{
    action::Tool,
    language::Language,
    normalize::Normalizer,
    speech::{TextToSpeech, VoiceId},
};
use daemon_ipc::Corner;
use daemon_speech::{
    Kokoro, KokoroSettings, Supertonic, SupertonicSettings, Whisper, WhisperSettings,
};
use ort::environment::Environment;
use tokio::sync::watch;
use tracing::warn;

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
    chosen: Option<&str>,
) -> Result<Voice> {
    let mut voices: HashMap<Language, VoiceId> = config
        .tts
        .matching_voices()
        .into_iter()
        .map(|(tag, id)| (Language::from_tag(&tag), VoiceId(id)))
        .collect();
    if let Some(id) = chosen {
        voices.insert(Language::Portuguese, VoiceId(id.to_owned()));
    }
    anyhow::ensure!(
        voices.contains_key(&Language::Portuguese),
        "nenhuma voz em português está configurada"
    );
    let tts: Arc<dyn TextToSpeech> = if config.tts.is_supertonic() {
        for (language, voice) in &mut voices {
            voice.0 = format!("{language}/{}", voice.0);
        }
        let settings = SupertonicSettings {
            directory: paths.models_dir().join("supertonic"),
            speed: config.tts.speed,
            pitch: config.tts.pitch,
            steps: config.tts.steps,
            threads: THREADS,
        };
        Arc::new(Supertonic::load(environment.clone(), settings).await?)
    } else {
        let settings = KokoroSettings {
            directory: paths.models_dir().join("kokoro"),
            speed: config.tts.speed,
            pitch: config.tts.pitch,
            threads: THREADS,
        };
        Arc::new(Kokoro::load(environment.clone(), settings).await?)
    };
    Ok(Voice {
        normalizer: Normalizer::new(load_pronunciations(&paths.pronunciation_file())?),
        tts,
        output: Arc::new(Speaker::new()?),
        voices,
        said: Mutex::default(),
        yielding: watch::Sender::default(),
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

pub fn model(config: &Config) -> Result<Ollama> {
    Ok(Ollama::new(&config.llm.endpoint, &config.llm.model)?)
}

pub fn boundaries(config: &Config, paths: &XdgPaths) -> Boundaries {
    Boundaries::new(
        &config.security.allowed_directories(paths),
        &config.security.excluded_directories(paths),
        paths.home(),
    )
}

/// Where the indicator goes.
pub fn corner(config: &Config) -> Result<Corner> {
    serde_json::from_value(serde_json::json!(config.indicator.corner)).context("indicator.corner")
}

/// The limits of the commands that no specific tool covers.
pub fn sandbox(config: &Config, paths: &XdgPaths) -> Sandbox {
    Sandbox {
        runner: Arc::new(SystemRunner),
        home: paths.home().to_owned(),
        protected: config.security.excluded_directories(paths),
    }
}

/// What the assistant knows about the user and the computer from the start.
pub fn background(paths: &XdgPaths) -> Background {
    let file = paths.profile_file();
    let profile = fs::read_to_string(&file).unwrap_or_else(|error| {
        if error.kind() != io::ErrorKind::NotFound {
            warn!(%error, file = %file.display(), "could not read the profile");
        }
        String::new()
    });
    Background {
        profile,
        computer: describe_computer(),
        programs: installed_applications(),
    }
}

/// Every tool that acts on the system. The ones about the assistant itself
/// belong to the orchestrator.
pub fn tools(config: &Config, boundaries: &Boundaries, sandbox: &Sandbox) -> Vec<Arc<dyn Tool>> {
    let runner = || Arc::clone(&sandbox.runner);
    let boundaries = || boundaries.clone();
    let sandbox = || sandbox.clone();
    let mut tools: Vec<Arc<dyn Tool>> = vec![
        Arc::new(SystemInfo),
        Arc::new(Volume { runner: runner() }),
        Arc::new(Media),
        Arc::new(Power::default()),
        Arc::new(OpenApplication { runner: runner() }),
        Arc::new(CloseApplication { runner: runner() }),
        Arc::new(ForceClose { runner: runner() }),
        Arc::new(FindFile {
            boundaries: boundaries(),
        }),
        Arc::new(OpenFile {
            boundaries: boundaries(),
            runner: runner(),
        }),
        Arc::new(TrashFile {
            boundaries: boundaries(),
            runner: runner(),
        }),
        Arc::new(MoveFile {
            boundaries: boundaries(),
        }),
        Arc::new(RenameFile {
            boundaries: boundaries(),
        }),
        Arc::new(RunFile {
            boundaries: boundaries(),
            sandbox: sandbox(),
        }),
        Arc::new(RunCommand { sandbox: sandbox() }),
        Arc::new(RunShell { sandbox: sandbox() }),
        Arc::new(InstallPackage { runner: runner() }),
        Arc::new(RemovePackage { runner: runner() }),
    ];
    if config.web.enabled {
        match (WebSearch::new(), Weather::new()) {
            (Ok(search), Ok(weather)) => {
                tools.push(Arc::new(search));
                tools.push(Arc::new(weather));
            }
            (Err(error), _) | (_, Err(error)) => warn!(%error, "the web search is not available"),
        }
    }
    tools
}
