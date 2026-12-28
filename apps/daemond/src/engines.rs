use std::{
    collections::HashMap,
    fs, io,
    sync::{Arc, Mutex},
};

use anyhow::{Context, Result};
use daemon_application::{agent::prompt::Background, voice::Voice};
use daemon_audio::Speaker;
use daemon_config::{Config, XdgPaths, load_pronunciations};
use daemon_domain::{
    action::Tool,
    language::Language,
    normalize::Normalizer,
    speaker::SpeakerRecognizer,
    speech::{TextToSpeech, VoiceId},
};
use daemon_ipc::Corner;
use daemon_llm::Ollama;
use daemon_speech::{
    CamPlus, Kokoro, KokoroSettings, Pocket, PocketSettings, Polyglot, Supertonic,
    SupertonicSettings, Whisper, WhisperSettings,
};
use daemon_system::{
    Boundaries, CloseApplication, FindFile, ForceClose, InstallPackage, Media, MoveFile,
    OpenApplication, OpenFile, OpenWebsite, Power, RemovePackage, RenameFile, RunCommand, RunFile,
    RunShell, Sandbox, SystemInfo, SystemRunner, TrashFile, Volume, Weather, WebSearch,
    describe_computer, installed_applications,
};
use ort::environment::Environment;
use tokio::sync::watch;
use tracing::warn;

const THREADS: usize = 6;
const POCKET_THREADS: usize = 4;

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
    if config.tts.is_supertonic() || config.tts.is_pocket() {
        for (language, voice) in &mut voices {
            if voice.0 != Pocket::VOICE {
                voice.0 = format!("{language}/{}", voice.0);
            }
        }
    }
    let settings = SupertonicSettings {
        directory: paths.models_dir().join("supertonic"),
        speed: config.tts.speed,
        pitch: config.tts.pitch,
        steps: config.tts.steps,
        threads: THREADS,
    };
    let tts: Arc<dyn TextToSpeech> = if config.tts.is_pocket() {
        let portuguese = PocketSettings {
            directory: paths.models_dir().join("pocket"),
            pitch: config.tts.pitch,
            threads: POCKET_THREADS,
        };
        Arc::new(Polyglot::load(environment.clone(), portuguese, settings).await?)
    } else if config.tts.is_supertonic() {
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

pub fn speaker(paths: &XdgPaths, environment: &Environment) -> Option<Arc<dyn SpeakerRecognizer>> {
    match CamPlus::load(environment, &paths.speaker_model()) {
        Ok(recognizer) => Some(Arc::new(recognizer)),
        Err(error) => {
            warn!(%error, "voices cannot be told apart");
            None
        }
    }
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

pub fn corner(config: &Config) -> Result<Corner> {
    serde_json::from_value(serde_json::json!(config.indicator.corner)).context("indicator.corner")
}

pub fn sandbox(config: &Config, paths: &XdgPaths) -> Sandbox {
    Sandbox {
        runner: Arc::new(SystemRunner),
        home: paths.home().to_owned(),
        protected: config.security.excluded_directories(paths),
    }
}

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
        Arc::new(OpenWebsite { runner: runner() }),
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

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::Arc};

    use daemon_application::{request, understanding::commands::recognize};
    use daemon_domain::action::{Risk, Tool};

    use super::*;

    #[test]
    fn tools_understand_the_commands() {
        let tools = tools(
            &daemon_config::Config::parse("").unwrap(),
            &Boundaries::new(&[], &[], &PathBuf::from("/nonexistent")),
            &Sandbox {
                runner: Arc::new(SystemRunner),
                home: PathBuf::from("/nonexistent"),
                protected: Vec::new(),
            },
        );
        for (spoken, needs_confirmation) in [
            ("que horas são", false),
            ("que dia é hoje", false),
            ("como está a bateria", false),
            ("quanta memória livre", false),
            ("quanto espaço livre", false),
            ("qual o uso do processador", false),
            ("há quanto tempo o computador está ligado", false),
            ("qual é o volume", false),
            ("volume 30", false),
            ("aumenta o volume", false),
            ("diminui o volume em 5", false),
            ("muta", false),
            ("tira do mudo", false),
            ("continua a música", false),
            ("pausa", false),
            ("próxima música", false),
            ("música anterior", false),
            ("que música é essa", false),
            ("bloqueia a tela", false),
            ("suspende o computador", true),
            ("reinicia o computador", true),
            ("desliga o computador", true),
            ("procura o contrato", false),
            ("instala o vlc", true),
            ("desinstala o vlc", true),
        ] {
            let (name, args) = request(recognize(spoken).unwrap());
            let tool: &dyn Tool = tools
                .iter()
                .find(|tool| tool.spec().name == name)
                .unwrap()
                .as_ref();
            match tool.assess(&args) {
                Risk::Safe => assert!(!needs_confirmation, "{spoken}"),
                Risk::Confirm { .. } => assert!(needs_confirmation, "{spoken}"),
                Risk::Forbidden { reason } => panic!("{spoken}: {reason}"),
            }
        }
    }
}
