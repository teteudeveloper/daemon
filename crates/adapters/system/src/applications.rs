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
    running::{self, Identity, Process},
    texts, unverified, verified,
};

const POLL: Duration = Duration::from_millis(250);
const OPENING: Duration = Duration::from_secs(8);
const STEADY: u32 = 3;
const CLOSING: Duration = Duration::from_secs(8);
const KILLING: Duration = Duration::from_secs(3);

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    application: String,
}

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

fn approved(action: ApprovedAction, tool: &str) -> Result<(Entry, Identity), ToolError> {
    let found: Found = parse(&action.into_args_for(tool)?)?;
    let catalog = Catalog::load();
    let entry = catalog.by_id(&found.id).ok_or_else(|| {
        ToolError::Refused(format!("{} não está mais instalado", found.application))
    })?;
    Ok((entry.clone(), catalog.identity(entry)))
}

fn name_in(args: &Value) -> &str {
    args["application"].as_str().unwrap_or_default()
}

fn assess(args: &Value, risk: Risk) -> Risk {
    parse::<Found>(args).map_or_else(|_| invalid(), |_| risk)
}

#[derive(Debug, Clone)]
pub struct OpenApplication {
    pub runner: Arc<dyn Runner>,
}

impl OpenApplication {
    pub const NAME: &'static str = daemon_domain::tool_names::OPEN_APPLICATION;
}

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
            entry.id.trim_end_matches(".desktop"),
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
        let main = || running::main_processes(running::find(&identity));
        end(entry.name(), main, Signal::TERM, CLOSING, "Fechei").await
    }
}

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
        let all = || running::find(&identity);
        end(entry.name(), all, Signal::KILL, KILLING, "Encerrei").await
    }
}

async fn end(
    name: &str,
    remaining: impl Fn() -> Vec<Process>,
    signal: Signal,
    patience: Duration,
    done: &str,
) -> Result<ToolOutcome, ToolError> {
    let mut processes = remaining();
    if processes.is_empty() {
        return Err(ToolError::Refused(format!("não encontrei {name} aberto")));
    }
    let programs: Vec<_> = processes
        .iter()
        .map(|process| process.program.clone())
        .collect();
    let mut signalled = Vec::new();
    let deadline = Instant::now() + patience;
    while !processes.is_empty() {
        if Instant::now() >= deadline {
            return Ok(unverified(
                format!("Pedi para {name} fechar, mas ele continua aberto."),
                "the application is still running",
            ));
        }
        for process in processes {
            if !signalled.contains(&process) {
                process.signal(signal)?;
                signalled.push(process);
            }
        }
        tokio::time::sleep(POLL).await;
        processes = remaining();
        processes.retain(|process| programs.contains(&process.program));
    }
    Ok(verified(format!("{done} {name}.")))
}

#[cfg(test)]
mod tests {
    use std::{fs, process::Command};

    use super::*;

    #[test]
    #[ignore = "looks at the open programs"]
    fn peek() {
        let catalog = Catalog::load();
        for entry in catalog.entries() {
            let found = running::main_processes(running::find(&catalog.identity(entry)));
            if !found.is_empty() {
                println!("{} {:?} {found:?}", entry.name(), catalog.identity(entry));
            }
        }
    }

    #[tokio::test]
    async fn closing_is_only_confirmed_when_nothing_is_left() {
        let program = format!("daemon-stubborn-{}", std::process::id());
        let path = std::env::temp_dir().join(&program);
        let copied = Command::new("cp").arg("/usr/bin/bash").arg(&path).status();
        assert!(copied.unwrap().success());
        let mut child = Command::new(&path)
            .args([
                "-c",
                "trap '' TERM; while :; do read -t 1 < /dev/zero; done",
            ])
            .spawn()
            .unwrap();
        tokio::time::sleep(POLL).await;
        let identity = Identity {
            names: Vec::new(),
            program: Some(program),
        };
        let find = || running::find(&identity);
        let patience = Duration::from_millis(600);

        let kept = end("X", find, Signal::TERM, patience, "Fechei").await;
        assert!(matches!(kept, Ok(ToolOutcome::Unverified { .. })));
        let reaper = std::thread::spawn(move || child.wait().unwrap());
        let ended = end("X", find, Signal::KILL, KILLING, "Encerrei").await;
        assert!(matches!(ended, Ok(ToolOutcome::Verified { .. })));
        reaper.join().unwrap();
        let absent = end("X", find, Signal::TERM, patience, "Fechei").await;
        assert!(matches!(absent, Err(ToolError::Refused(_))));
        fs::remove_file(path).unwrap();
    }
}
