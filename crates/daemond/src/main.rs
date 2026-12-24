mod cli;
#[cfg(feature = "dev-text")]
mod dev;
#[cfg(any(test, feature = "dev-text"))]
mod voice;

use std::{env, io, path::PathBuf, process::ExitCode};

use anyhow::{Context, Result};
use daemon_config::{Config, XdgPaths};
use tokio::signal::unix::{SignalKind, signal};
use tracing::info;
use tracing_subscriber::EnvFilter;

use crate::cli::Command;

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
            let (config, origin) = load_config(config)?;
            info!(%origin, "configuration loaded");
            serve(&config)?;
        }
        #[cfg(feature = "dev-text")]
        Command::Say { text, options } => {
            init_logging()?;
            let (config, _) = load_config(options.config)?;
            speak(dev::say(
                &config,
                options.voice.as_deref(),
                options.out.as_deref(),
                &text,
            ))?;
        }
        #[cfg(feature = "dev-text")]
        Command::VoiceTest { options } => {
            init_logging()?;
            let (config, _) = load_config(options.config)?;
            speak(dev::test_voice(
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
async fn speak(speech: impl Future<Output = Result<()>>) -> Result<()> {
    speech.await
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
        // ONNX Runtime reports every memory allocation at the info level.
        Err(env::VarError::NotPresent) => EnvFilter::new("info,ort=warn"),
        Err(error) => return Err(error).context("DAEMON_LOG inválido"),
    };
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(io::stderr)
        .init();
    Ok(())
}

#[tokio::main]
async fn serve(config: &Config) -> Result<()> {
    let mut terminate =
        signal(SignalKind::terminate()).context("não foi possível observar o SIGTERM")?;
    let mut interrupt =
        signal(SignalKind::interrupt()).context("não foi possível observar o SIGINT")?;
    info!(
        name = %config.assistant.name,
        "service started; speech, listening and actions are not part of this version yet"
    );
    tokio::select! {
        _ = terminate.recv() => {}
        _ = interrupt.recv() => {}
    }
    info!("service stopped");
    Ok(())
}
