mod cli;
mod control;
#[cfg(feature = "dev-text")]
mod dev;
mod engines;
#[cfg(feature = "dev-text")]
mod evaluation;
mod preferences;
mod session;

use std::{
    env, io,
    path::PathBuf,
    process::ExitCode,
    sync::Arc,
    time::{Duration, SystemTime},
};

use anyhow::{Context, Result};
use daemon_application::{
    assistant::{Assistant, Parts, meter},
    channels::{ControlRequest, RemoteRequest},
};
use daemon_audio::Microphone;
use daemon_config::{Config, XdgPaths, save_setting};
use daemon_domain::listening::InputMode;
use daemon_ipc::{ControlCommand, Face, Status};
use daemon_memory::SqliteMemory;
use daemon_system::{AuditLog, DesktopNotifier, Plugin};
use daemon_web::{Access, Preferences, Remote};
use preferences::Settings;
use tokio::{
    signal::unix::{SignalKind, signal},
    sync::{mpsc, watch},
};
use tracing::{error, info};
use tracing_subscriber::EnvFilter;

use crate::{
    cli::Command,
    control::{ControlServer, Invite},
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
        Command::Set { key, value } => {
            save_setting(&XdgPaths::from_env()?.config_file(), &key, &value)?;
            println!("Pronto. Reinicie o Daemon para aplicar.");
        }
        Command::Open => session::open()?,
        Command::Control(command) => send_control(command)?,
        Command::Connect => session::connect(&XdgPaths::from_env()?)?,
        Command::Settings => session::settings(&XdgPaths::from_env()?)?,
        Command::Devices => {
            let devices = Access::new(XdgPaths::from_env()?.remote_dir()).devices();
            if devices.is_empty() {
                println!("Nenhum aparelho conectado.");
            }
            for device in devices {
                println!("{}, desde {}", device.name, device.since);
            }
        }
        Command::Disconnect => {
            Access::new(XdgPaths::from_env()?.remote_dir()).forget_all()?;
            println!("Todos os aparelhos foram desconectados.");
        }
        #[cfg(feature = "dev-text")]
        Command::Hear { files } => {
            init_logging()?;
            block_on(dev::hear(&load_config(None)?.0, &files))?;
        }
        #[cfg(feature = "dev-text")]
        Command::Voices { files } => block_on(dev::compare_voices(&files))?,
        #[cfg(feature = "dev-text")]
        Command::Try { requests } => {
            init_logging()?;
            block_on(dev::try_requests(load_config(None)?.0, &requests))?;
        }
        #[cfg(feature = "dev-text")]
        Command::Evaluate { file, config } => {
            let config = match config {
                Some(file) => Config::load(&file)?,
                None => Config::parse("")?,
            };
            block_on(evaluation::evaluate(&config, &file))?;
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

fn open_to_devices(
    config: &Config,
    access: Access,
    requests: mpsc::Sender<RemoteRequest>,
    controls: mpsc::Sender<ControlRequest>,
    status: &watch::Sender<Status>,
    invite: &Invite,
    preferences: Arc<dyn Preferences>,
) {
    let remote = Remote {
        access: access.clone(),
        name: config.assistant.name.clone(),
        requests,
        controls,
        status: status.subscribe(),
        preferences,
    };
    let port = u16::try_from(config.remote.port).unwrap_or_default();
    match daemon_web::bind(remote, port) {
        Ok(server) => {
            let _ = invite.set((access, port));
            tokio::spawn(async move {
                if let Err(error) = server.run().await {
                    error!(%error, "other devices can no longer connect");
                }
            });
        }
        Err(error) => error!(%error, port, "other devices cannot connect"),
    }
}

#[tokio::main]
async fn serve(config: Config, config_file: PathBuf, paths: &XdgPaths) -> Result<()> {
    let mut terminate =
        signal(SignalKind::terminate()).context("não foi possível observar o SIGTERM")?;
    let mut interrupt =
        signal(SignalKind::interrupt()).context("não foi possível observar o SIGINT")?;
    let (visible, hidden) = (watch::Sender::default(), watch::Sender::default());
    visible.send_replace(Status {
        face: Face::Thinking,
        corner: engines::corner(&config)?,
        ..Status::default()
    });
    let shown = if config.indicator.enabled {
        visible.subscribe()
    } else {
        hidden.subscribe()
    };
    let invite = Invite::default();
    let (_server, controls, control_sender) =
        ControlServer::start(paths.control_socket(), shown, Arc::clone(&invite)).await?;
    let status = Arc::new(visible);

    let environment = engines::onnx_environment()?;
    let speaker = engines::speaker(paths, &environment);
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
    tokio::spawn(meter(Arc::clone(&status), microphone.clone()));
    info!(name = %config.assistant.name, "listening");
    let (requests, remote) = mpsc::channel(1);
    if config.remote.enabled {
        let access = Access::new(paths.remote_dir());
        let preferences = Arc::new(Settings {
            file: config_file.clone(),
        });
        open_to_devices(
            &config,
            access,
            requests,
            control_sender,
            &status,
            &invite,
            preferences,
        );
    }
    let memory = Arc::new(SqliteMemory::new(paths.memory_file()));
    let mut assistant = Assistant::new(Parts {
        voice,
        stt: Arc::new(transcriber),
        input: microphone,
        events,
        model: Arc::new(engines::model(&config)?),
        memory: memory.clone(),
        reminders: memory,
        notifier: Arc::new(DesktopNotifier),
        clock: Arc::new(SystemTime::now),
        tools: {
            let sandbox = engines::sandbox(&config, paths);
            let mut tools = engines::tools(&config, &engines::boundaries(&config, paths), &sandbox);
            for plugin in Plugin::load_all(&paths.plugins_dir(), &sandbox) {
                tools.push(Arc::new(plugin));
            }
            tools
        },
        audit: Arc::new(AuditLog::new(paths.audit_file())),
        config,
        config_file,
        dictionary: paths.pronunciation_file(),
        status,
        controls,
        remote,
        background: engines::background(paths),
        today: || daemon_system::Calendar::now().overview(),
        speaker,
        voice_file: paths.voice_file(),
        muted_file: paths.muted_file(),
    })?;
    session::ready();
    tokio::select! {
        result = assistant.run() => result?,
        _ = terminate.recv() => {}
        _ = interrupt.recv() => {}
    }
    assistant.finish().await;
    info!("service stopped");
    Ok(())
}
