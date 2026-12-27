//! Opening and closing installed applications.

mod catalog;
mod entry;

use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
    text::fold,
};
use rustix::process::Signal;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;

pub(crate) use self::catalog::Catalog;
use self::entry::Entry;
use crate::{
    Runner, invalid, parse,
    running::{self, Identity},
    texts, unverified, verified,
};

const POLL: Duration = Duration::from_millis(250);
const OPENING: Duration = Duration::from_secs(8);
/// Seen this many times in a row, the program did not just start and crash.
const STEADY: u32 = 3;
const CLOSING: Duration = Duration::from_secs(8);
const KILLING: Duration = Duration::from_secs(3);

/// What the user asks for, before the application is known.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    application: String,
}

/// The application found, which is what gets confirmed and executed.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Found {
    application: String,
    id: String,
}

fn parameters() -> Value {
    texts(&[(
        "application",
        "Name or kind of the application, as the user said it",
    )])
}

async fn resolve(runner: &dyn Runner, args: &Value) -> Result<Value, ToolError> {
    let Asked { application } = parse(args)?;
    let catalog = Catalog::load();
    let default = match default_for(&application) {
        Some((program, args)) => runner.run(program, args).await.ok(),
        None => None,
    };
    let entry = default
        .and_then(|id| catalog.by_id(id.trim()))
        .or_else(|| catalog.find(&application))
        .ok_or_else(|| {
            ToolError::Refused(format!("não encontrei o aplicativo {}", application.trim()))
        })?;
    Ok(json!({ "application": entry.name(), "id": entry.id }))
}

/// Some applications are better known by what they do, and the system knows
/// which one the user prefers.
fn default_for(asked: &str) -> Option<(&'static str, &'static [&'static str])> {
    match fold(asked).as_str() {
        "navegador" | "navegador de internet" | "navegador da internet" | "internet" => {
            Some(("xdg-settings", &["get", "default-web-browser"]))
        }
        "arquivos"
        | "gerenciador de arquivos"
        | "gestor de arquivos"
        | "explorador de arquivos" => Some(("xdg-mime", &["query", "default", "inode/directory"])),
        _ => None,
    }
}

/// Reads the arguments again at the time of execution.
fn approved(action: ApprovedAction, tool: &str) -> Result<(Entry, Identity), ToolError> {
    let found: Found = parse(&action.into_args_for(tool)?)?;
    let catalog = Catalog::load();
    let entry = catalog.by_id(&found.id).ok_or_else(|| {
        ToolError::Refused(format!("{} não está mais instalado", found.application))
    })?;
    let identity = Identity {
        id: entry.id.trim_end_matches(".desktop").to_owned(),
        program: catalog.exclusive_program(entry),
    };
    Ok((entry.clone(), identity))
}

fn name_in(args: &Value) -> &str {
    args["application"].as_str().unwrap_or_default()
}

fn assess(args: &Value, risk: Risk) -> Risk {
    parse::<Found>(args).map_or_else(|_| invalid(), |_| risk)
}

/// Starts an application in a unit of its own, so it outlives this service.
#[derive(Debug, Clone)]
pub struct OpenApplication {
    pub runner: Arc<dyn Runner>,
}

impl OpenApplication {
    pub const NAME: &'static str = daemon_domain::tool_names::OPEN_APPLICATION;
}

/// Starts a command as an independent unit of the user's session.
pub(crate) async fn start_detached(
    runner: &dyn Runner,
    id: &str,
    directory: Option<&PathBuf>,
    command: &[String],
) -> Result<(), ToolError> {
    let moment = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_micros());
    let unit = format!(
        "--unit=app-daemon-{}@{moment}.service",
        running::escape_unit(id)
    );
    let directory = directory.map(|path| format!("--working-directory={}", path.display()));
    let mut args = vec![
        "--user",
        "--quiet",
        "--collect",
        "--slice=app.slice",
        // Many programs start another process and leave.
        "--property=ExitType=cgroup",
        &unit,
    ];
    args.extend(directory.as_deref());
    args.push("--");
    args.extend(command.iter().map(String::as_str));
    runner.run("systemd-run", &args).await?;
    Ok(())
}

#[async_trait]
impl Tool for OpenApplication {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Opens an installed application".to_owned(),
            parameters: parameters(),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        resolve(self.runner.as_ref(), &args).await
    }

    fn assess(&self, args: &Value) -> Risk {
        assess(args, Risk::Safe)
    }

    fn describe(&self, args: &Value) -> String {
        format!("Vou abrir {}.", name_in(args))
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let (entry, identity) = approved(action, Self::NAME)?;
        let command = entry
            .command()
            .ok_or_else(|| ToolError::Refused(format!("não sei como iniciar {}", entry.name())))?;
        start_detached(
            self.runner.as_ref(),
            &identity.id,
            entry.directory.as_ref(),
            &command,
        )
        .await?;

        let deadline = Instant::now() + OPENING;
        let mut seen = 0;
        while Instant::now() < deadline {
            tokio::time::sleep(POLL).await;
            seen = if running::find(&identity).is_empty() {
                0
            } else {
                seen + 1
            };
            if seen == STEADY {
                return Ok(verified(format!("Abri {}.", entry.name())));
            }
        }
        Ok(unverified(
            format!("Pedi para abrir {}, mas não o vi iniciar.", entry.name()),
            "no process of the application was seen",
        ))
    }
}

/// Asks an application to quit, as closing its window would.
#[derive(Debug, Clone)]
pub struct CloseApplication {
    pub runner: Arc<dyn Runner>,
}

impl CloseApplication {
    pub const NAME: &'static str = daemon_domain::tool_names::CLOSE_APPLICATION;
}

#[async_trait]
impl Tool for CloseApplication {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Closes an application normally".to_owned(),
            parameters: parameters(),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        resolve(self.runner.as_ref(), &args).await
    }

    fn assess(&self, args: &Value) -> Risk {
        assess(args, Risk::Safe)
    }

    fn describe(&self, args: &Value) -> String {
        format!("Vou fechar {}.", name_in(args))
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let (entry, identity) = approved(action, Self::NAME)?;
        // The others are children, and leave with the main process.
        let main = running::main_processes(running::find(&identity));
        end(&entry, main, Signal::TERM, CLOSING, "Fechei").await
    }
}

/// Ends an application that no longer answers.
#[derive(Debug, Clone)]
pub struct ForceClose {
    pub runner: Arc<dyn Runner>,
}

impl ForceClose {
    pub const NAME: &'static str = daemon_domain::tool_names::FORCE_CLOSE;
}

#[async_trait]
impl Tool for ForceClose {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Ends a frozen application at once, losing unsaved work".to_owned(),
            parameters: parameters(),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        resolve(self.runner.as_ref(), &args).await
    }

    fn assess(&self, args: &Value) -> Risk {
        assess(
            args,
            Risk::Confirm {
                reason: "o que não foi salvo será perdido".to_owned(),
            },
        )
    }

    fn describe(&self, args: &Value) -> String {
        format!(
            "Vou forçar o encerramento de {}, e o que não foi salvo será perdido.",
            name_in(args)
        )
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let (entry, identity) = approved(action, Self::NAME)?;
        let all = running::find(&identity);
        end(&entry, all, Signal::KILL, KILLING, "Encerrei").await
    }
}

async fn end(
    entry: &Entry,
    processes: Vec<running::Process>,
    signal: Signal,
    patience: Duration,
    done: &str,
) -> Result<ToolOutcome, ToolError> {
    let name = entry.name();
    if processes.is_empty() {
        return Err(ToolError::Refused(format!("não encontrei {name} aberto")));
    }
    for process in &processes {
        process.signal(signal)?;
    }
    let deadline = Instant::now() + patience;
    while processes.iter().any(running::Process::is_alive) {
        if Instant::now() >= deadline {
            return Ok(unverified(
                format!("Pedi para {name} fechar, mas ele continua aberto."),
                "the process is still running",
            ));
        }
        tokio::time::sleep(POLL).await;
    }
    Ok(verified(format!("{done} {name}.")))
}
