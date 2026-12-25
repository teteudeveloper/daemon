mod cli;
mod commands;
mod control;
#[cfg(feature = "dev-text")]
mod dev;
mod engines;
mod forget;
mod orchestrator;
mod pronounce;
mod rename;
mod session;
mod voice;

use std::{env, io, path::PathBuf, process::ExitCode, sync::Arc, time::Duration};

use anyhow::{Context, Result};
use daemon_actions::AuditLog;
use daemon_audio::Microphone;
use daemon_config::{Config, XdgPaths};
use daemon_domain::listening::InputMode;
use daemon_ipc::{ControlCommand, Face, Status};
use daemon_memory::SqliteMemory;
use tokio::{
    signal::unix::{SignalKind, signal},
    sync::watch,
};
use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::{
    cli::Command,
    control::ControlServer,
    orchestrator::{Orchestrator, Parts},
};

fn main() -> ExitCode {
    match dispatch() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("erro: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn dispatch() -> Result<()> {
    match cli::parse(env::args_os().skip(1))? {
        Command::Help => println!("{}", cli::USAGE),
        Command::Version => println!("daemond {}", env!("CARGO_PKG_VERSION")),
        Command::CheckConfig { config } => {
            let (_, origin) = load_config(config)?;
            println!("Configuração válida ({origin}).");
        }
        Command::Run { config } => {
            init_logging()?;
            let paths = XdgPaths::from_env()?;
            let file = config.clone().unwrap_or_else(|| paths.config_file());
            let (config, origin) = load_config(config)?;
            info!(%origin, "configuration loaded");
            serve(config, file, &paths)?;
        }
        Command::Open => session::open()?,
        Command::Control(command) => send_control(command)?,
        #[cfg(feature = "dev-text")]
        Command::Hear { files } => {
            init_logging()?;
            block_on(dev::hear(&load_config(None)?.0, &files))?;
        }
        #[cfg(feature = "dev-text")]
        Command::Try { requests } => {
            init_logging()?;
            block_on(dev::try_requests(load_config(None)?.0, &requests))?;
        }
        #[cfg(feature = "dev-text")]
        Command::WakeTest { config } => {
            init_logging()?;
            block_on(dev::test_wake(&load_config(config)?.0))?;
        }
        #[cfg(feature = "dev-text")]
        Command::Say { text, options } => {
            init_logging()?;
            let (config, _) = load_config(options.config)?;
            block_on(dev::say(
                &config,
                options.voice.as_deref(),
                options.out.as_deref(),
                &text,
                options.language.as_deref(),
            ))?;
        }
        #[cfg(feature = "dev-text")]
        Command::VoiceTest { options } => {
            init_logging()?;
            let (config, _) = load_config(options.config)?;
            block_on(dev::test_voice(
                &config,
                options.voice.as_deref(),
                options.out.as_deref(),
            ))?;
        }
    }
    Ok(())
}

#[cfg(feature = "dev-text")]
#[tokio::main]
async fn block_on(task: impl Future<Output = Result<()>>) -> Result<()> {
    task.await
}

/// A missing file is fine at the default location, but not when asked for by name.
fn load_config(explicit: Option<PathBuf>) -> Result<(Config, String)> {
    let path = match explicit {
        Some(path) => path,
        None => {
            let path = XdgPaths::from_env()?.config_file();
            let exists = path
                .try_exists()
                .with_context(|| format!("não foi possível acessar {}", path.display()))?;
            if !exists {
                return Ok((Config::parse("")?, "valores padrão".to_owned()));
            }
            path
        }
    };
    let origin = path.display().to_string();
    let config = Config::load(&path).with_context(|| format!("configuração em {origin}"))?;
    Ok((config, origin))
}

fn init_logging() -> Result<()> {
    let filter = match env::var("DAEMON_LOG") {
        Ok(value) => {
            EnvFilter::try_new(&value).with_context(|| format!("DAEMON_LOG inválido: {value}"))?
        }
        // The model libraries report every internal detail at the info level.
        Err(env::VarError::NotPresent) => EnvFilter::new("info,ort=warn,whisper_rs=warn"),
        Err(error) => return Err(error).context("DAEMON_LOG inválido"),
    };
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .init();
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn send_control(command: ControlCommand) -> Result<()> {
    control::send(&XdgPaths::from_env()?.control_socket(), command).await
}

#[tokio::main]
async fn serve(config: Config, config_file: PathBuf, paths: &XdgPaths) -> Result<()> {
    let mut terminate =
        signal(SignalKind::terminate()).context("não foi possível observar o SIGTERM")?;
    let mut interrupt =
        signal(SignalKind::interrupt()).context("não foi possível observar o SIGINT")?;
    // First, so a second instance ends before loading any model.
    let (visible, hidden) = (watch::Sender::default(), watch::Sender::default());
    visible.send_replace(Status {
        // The models are still being loaded.
        face: Face::Thinking,
        corner: engines::corner(&config)?,
        ..Status::default()
    });
    let shown = if config.indicator.enabled {
        visible.subscribe()
    } else {
        // Always the same, so that there is never anything to show.
        hidden.subscribe()
    };
    let (_server, controls) = ControlServer::start(paths.control_socket(), shown).await?;
    let status = Arc::new(visible);

    let environment = engines::onnx_environment()?;
    let (voice, transcriber) = tokio::try_join!(
        engines::voice(&config, paths, &environment, None),
        engines::transcriber(&config, paths),
    )?;
    let mode = if paths.muted_file().exists() {
        InputMode::Released
    } else {
        InputMode::Listening
    };
    let patience = Duration::from_secs_f64(config.assistant.answer_after_seconds);
    let vad_model = paths.models_dir().join("silero/silero_vad.onnx");
    let (microphone, events) =
        Microphone::start(environment, vad_model, paths.runtime_dir(), mode, patience)?;

    let microphone = Arc::new(microphone);
    tokio::spawn(session::meter(Arc::clone(&status), microphone.clone()));
    info!(name = %config.assistant.name, "listening");
    let mut orchestrator = Orchestrator::new(Parts {
        voice,
        stt: Arc::new(transcriber),
        input: microphone,
        events,
        model: Arc::new(engines::model(&config)?),
        memory: Arc::new(SqliteMemory::new(paths.memory_file())),
        tools: engines::tools(
            &config,
            &engines::boundaries(&config, paths),
            &engines::sandbox(&config, paths),
        ),
        audit: AuditLog::new(paths.audit_file()),
        config,
        config_file,
        dictionary: paths.pronunciation_file(),
        status,
        controls,
        background: engines::background(paths),
        muted_file: paths.muted_file(),
    })?;
    session::ready();
    tokio::select! {
        result = orchestrator.run() => result?,
        _ = terminate.recv() => {}
        _ = interrupt.recv() => {}
    }
    orchestrator.finish().await;
    info!("service stopped");
    Ok(())
}
