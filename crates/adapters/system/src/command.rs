use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{Runner, blocked, invalid, parse, runner::Captured, texts};

const RUNTIME: Duration = Duration::from_secs(60);
const MAX_OUTPUT: usize = 3_000;
const MAX_SPOKEN: usize = 160;
const READ_ONLY: &[&str] = &[
    "cat",
    "date",
    "df",
    "dig",
    "du",
    "file",
    "find",
    "free",
    "grep",
    "head",
    "host",
    "id",
    "ip",
    "ls",
    "lsblk",
    "lscpu",
    "lspci",
    "lsusb",
    "nslookup",
    "ping",
    "ps",
    "sha256sum",
    "ss",
    "stat",
    "tail",
    "tracepath",
    "traceroute",
    "tree",
    "uname",
    "uptime",
    "wc",
    "who",
];

#[derive(Debug, Clone)]
pub struct Sandbox {
    pub runner: Arc<dyn Runner>,
    pub home: PathBuf,
    pub protected: Vec<PathBuf>,
}

impl Sandbox {
    pub(crate) async fn run(&self, program: &str, args: &[String]) -> Result<Value, ToolError> {
        let unit = Unit::new(Arc::clone(&self.runner));
        let name = format!("--unit={}", unit.name);
        let directory = format!("--working-directory={}", self.home.display());
        let runtime = format!("--property=RuntimeMaxSec={}", RUNTIME.as_secs());
        let hidden: Vec<String> = self
            .protected
            .iter()
            .map(|path| format!("--property=InaccessiblePaths=-\"{}\"", path.display()))
            .collect();
        let mut full = vec![
            "--user",
            "--quiet",
            "--collect",
            "--wait",
            "--pipe",
            &name,
            &directory,
            &runtime,
            "--property=TimeoutStopSec=2",
            "--property=NoNewPrivileges=yes",
            "--property=MemoryMax=1G",
            "--property=TasksMax=128",
            "--property=CPUQuota=200%",
        ];
        full.extend(hidden.iter().map(String::as_str));
        full.extend(["--", program]);
        full.extend(args.iter().map(String::as_str));
        let result = self
            .runner
            .capture("systemd-run", &full, MAX_OUTPUT, RUNTIME * 2)
            .await;
        if !matches!(result, Err(ToolError::TimedOut)) {
            unit.ended();
        }
        let Captured {
            code,
            output,
            truncated,
        } = result?;
        let output = output.trim();
        if code != Some(0) {
            let detail = output.lines().last().unwrap_or("sem detalhes");
            return Err(ToolError::Refused(format!(
                "o comando terminou com erro: {detail}"
            )));
        }
        Ok(json!({
            "summary": "O comando terminou sem erros.",
            "output": output,
            "truncated": truncated,
        }))
    }
}

struct Unit {
    name: String,
    runner: Arc<dyn Runner>,
    running: bool,
}

impl Unit {
    fn new(runner: Arc<dyn Runner>) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        Self {
            name: format!("daemon-command-{}-{number}.service", std::process::id()),
            runner,
            running: true,
        }
    }

    fn ended(mut self) {
        self.running = false;
    }
}

impl Drop for Unit {
    fn drop(&mut self) {
        if self.running
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let (runner, name) = (Arc::clone(&self.runner), std::mem::take(&mut self.name));
            runtime.spawn(async move {
                let _ = runner
                    .run("systemctl", &["--user", "--no-block", "stop", &name])
                    .await;
            });
        }
    }
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Program {
    program: String,
    #[serde(default)]
    args: Vec<String>,
}

impl Program {
    fn separated(self) -> Result<Self, ToolError> {
        let mut words = self.program.split_whitespace().map(str::to_owned);
        let program = words.next().unwrap_or_default();
        let args: Vec<String> = words.chain(self.args).collect();
        let operator = |arg: &String| {
            matches!(
                arg.as_str(),
                "|" | "||" | "&&" | "&" | ";" | ">" | ">>" | "<" | "2>"
            )
        };
        if args.iter().any(operator) {
            return Err(ToolError::Refused(
                "um comando com | ou > precisa da ferramenta run_shell".to_owned(),
            ));
        }
        Ok(Self { program, args })
    }

    fn line(&self) -> String {
        let args = self.args.iter().map(|arg| {
            if arg.contains(char::is_whitespace) {
                format!("\"{arg}\"")
            } else {
                arg.clone()
            }
        });
        std::iter::once(self.program.clone())
            .chain(args)
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn exists(program: &str) -> Result<(), ToolError> {
    if program.contains('/') {
        return if Path::new(program).exists() {
            Ok(())
        } else {
            Err(ToolError::Refused(format!(
                "não existe o programa {program}"
            )))
        };
    }
    let path = std::env::var_os("PATH").unwrap_or_default();
    let folders: Vec<PathBuf> = std::env::split_paths(&path).collect();
    if folders.iter().any(|folder| folder.join(program).is_file()) {
        return Ok(());
    }
    let similar = folders
        .iter()
        .filter_map(|folder| folder.read_dir().ok())
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().into_string().ok())
        .find(|name| !program.is_empty() && name.starts_with(&format!("{program}-")));
    Err(ToolError::Refused(match similar {
        Some(similar) => format!("não existe o programa {program}, mas existe {similar}"),
        None => format!("não existe o programa {program}"),
    }))
}

fn confirm(line: &str, refusal: Option<&str>) -> Risk {
    let refusal = refusal.or_else(|| {
        (line.chars().count() > MAX_SPOKEN)
            .then_some("o comando é longo demais para ser conferido por voz")
    });
    match refusal {
        Some(reason) => Risk::Forbidden {
            reason: reason.to_owned(),
        },
        None => Risk::Confirm {
            reason: "um comando pode mudar qualquer coisa".to_owned(),
        },
    }
}

#[derive(Debug, Clone)]
pub struct RunCommand {
    pub sandbox: Sandbox,
}

impl RunCommand {
    pub const NAME: &'static str = daemon_domain::tool_names::RUN_COMMAND;
}

#[async_trait]
impl Tool for RunCommand {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Runs a Linux command. Only when the user asks for a command, or when no \
                          other tool does what they asked. Never to open or close applications: use \
                          open_application and close_application, even if they mention the terminal"
                .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "program": { "type": "string", "description": "Only the program, as in \"ls\"" },
                    "args": {
                        "type": "array",
                        "items": { "type": "string" },
                        "description": "Each argument apart, as in [\"-l\", \"Documentos\"]",
                    },
                },
                "required": ["program"],
                "additionalProperties": false,
            }),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        let asked = parse::<Program>(&args)?.separated()?;
        if blocked::reason(&self.sandbox.home, &asked.program, &asked.args).is_none() {
            exists(&asked.program)?;
        }
        Ok(json!(asked))
    }

    fn assess(&self, args: &Value) -> Risk {
        parse::<Program>(args).map_or_else(
            |_| invalid(),
            |asked| {
                let refusal = blocked::reason(&self.sandbox.home, &asked.program, &asked.args);
                confirm(&asked.line(), refusal)
            },
        )
    }

    fn describe(&self, args: &Value) -> String {
        let line = parse::<Program>(args).map_or_else(|_| String::new(), |asked| asked.line());
        format!("Vou executar o comando: {line}.")
    }

    fn time_limit(&self) -> Duration {
        RUNTIME * 2
    }

    fn can_interrupt(&self, args: &Value) -> bool {
        args["program"]
            .as_str()
            .is_some_and(|program| READ_ONLY.contains(&program))
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let asked: Program = parse(&action.into_args_for(Self::NAME)?)?;
        let data = self.sandbox.run(&asked.program, &asked.args).await?;
        Ok(ToolOutcome::Verified { data })
    }
}

#[derive(Debug, Clone)]
pub struct RunShell {
    pub sandbox: Sandbox,
}

impl RunShell {
    pub const NAME: &'static str = daemon_domain::tool_names::RUN_SHELL;
}

#[async_trait]
impl Tool for RunShell {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Runs a shell line. Only when pipes or redirections are essential; \
                          otherwise use run_command"
                .to_owned(),
            parameters: texts(&[("line", "The line, as in \"ps aux | wc -l\"")]),
        }
    }

    fn assess(&self, args: &Value) -> Risk {
        args["line"].as_str().map_or_else(invalid, |line| {
            confirm(line, blocked::script(&self.sandbox.home, line))
        })
    }

    fn describe(&self, args: &Value) -> String {
        let line = args["line"].as_str().unwrap_or_default();
        format!(
            "Vou usar o interpretador de comandos para executar: {}.",
            aloud(line)
        )
    }

    fn time_limit(&self) -> Duration {
        RUNTIME * 2
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let args = action.into_args_for(Self::NAME)?;
        let line = args["line"].as_str().unwrap_or_default().to_owned();
        let data = self
            .sandbox
            .run("/bin/sh", &["-c".to_owned(), line])
            .await?;
        Ok(ToolOutcome::Verified { data })
    }
}

fn aloud(line: &str) -> String {
    [
        ("&&", ", e depois, "),
        ("||", ", e, se falhar, "),
        (">>", ", acrescentando ao arquivo "),
        ("2>", ", com os erros em "),
        (">", ", gravando em "),
        ("|", ", passando o resultado para "),
        (";", ", e depois, "),
    ]
    .iter()
    .fold(line.to_owned(), |line, (symbol, words)| {
        line.replace(symbol, words)
    })
    .split_whitespace()
    .collect::<Vec<_>>()
    .join(" ")
    .replace(" ,", ",")
}

pub(crate) fn interpreter(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()? {
        "sh" => Some("sh"),
        "bash" => Some("bash"),
        "zsh" => Some("zsh"),
        "fish" => Some("fish"),
        "py" => Some("python3"),
        "rb" => Some("ruby"),
        "pl" => Some("perl"),
        "js" => Some("node"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use daemon_domain::approval::{Decision, propose as propose_raw};

    use super::*;
    use crate::{SystemRunner, runner::fake::FakeRunner};

    fn sandbox(runner: Arc<dyn Runner>) -> Sandbox {
        Sandbox {
            runner,
            home: std::env::temp_dir(),
            protected: vec![PathBuf::from("/home/ana/.ssh")],
        }
    }

    #[tokio::test]
    async fn dangerous_commands_are_forbidden_and_the_others_confirmed() {
        let tool = RunCommand {
            sandbox: sandbox(Arc::new(SystemRunner)),
        };
        let propose = async |args| propose_raw(&tool, args).await.unwrap();
        for args in [
            json!({ "program": "rm", "args": ["-rf", "/"] }),
            json!({ "program": "sudo", "args": ["ls"] }),
            json!({ "program": "sudo pacman -Syu" }),
            json!({ "program": " rm  -rf", "args": ["/"] }),
            json!({ "program": "echo", "args": ["x".repeat(300)] }),
        ] {
            assert!(matches!(propose(args).await, Decision::Forbidden { .. }));
        }
        let asked = json!({ "program": "ls", "args": ["|", "wc"] });
        assert!(propose_raw(&tool, asked).await.is_err());
        let asked = json!({ "program": "ls", "args": ["Minha Pasta"] });
        let Decision::NeedsConfirmation(pending) = propose(asked).await else {
            panic!("it must be confirmed");
        };
        assert_eq!(
            pending.description(),
            "Vou executar o comando: ls \"Minha Pasta\"."
        );
    }

    #[tokio::test]
    async fn the_shell_is_announced() {
        let tool = RunShell {
            sandbox: sandbox(Arc::new(SystemRunner)),
        };
        let args = json!({ "line": "ls | wc -l" });
        assert!(matches!(tool.assess(&args), Risk::Confirm { .. }));
        assert_eq!(
            tool.describe(&args),
            "Vou usar o interpretador de comandos para executar: \
             ls, passando o resultado para wc -l."
        );
        let args = json!({ "line": "ls; rm -r x" });
        assert!(matches!(tool.assess(&args), Risk::Forbidden { .. }));
    }

    #[tokio::test]
    async fn commands_run_with_limits() {
        let runner = Arc::new(FakeRunner::new(|_| Ok("oi\n".to_owned())));
        let data = sandbox(runner.clone())
            .run("echo", &["oi".to_owned()])
            .await
            .unwrap();
        assert_eq!(data["output"], "oi");
        let calls = runner.calls.lock().unwrap();
        for part in [
            "NoNewPrivileges=yes",
            "RuntimeMaxSec=60",
            "MemoryMax=1G",
            "InaccessiblePaths=-\"/home/ana/.ssh\"",
            "-- echo oi",
        ] {
            assert!(calls[0].contains(part), "{part}: {}", calls[0]);
        }
        assert_eq!(calls.len(), 1);
    }

    #[tokio::test]
    #[ignore = "needs a systemd user session"]
    async fn the_limits_hold() {
        let home = std::env::temp_dir().join(format!("daemon-sandbox-{}", std::process::id()));
        std::fs::create_dir_all(home.join("cofre secreto")).unwrap();
        std::fs::write(home.join("cofre secreto/chave"), "batata").unwrap();
        let sandbox = Sandbox {
            runner: Arc::new(SystemRunner),
            home: home.clone(),
            protected: vec![home.join("cofre secreto"), home.join("inexistente")],
        };
        let shell = async |line: &str| {
            let args = ["-c".to_owned(), line.to_owned()];
            sandbox.run("/bin/sh", &args).await
        };
        let here = shell("pwd").await.unwrap();
        assert_eq!(here["output"], home.display().to_string());
        assert!(shell("cat 'cofre secreto/chave'").await.is_err());
        let root = shell("sudo -n id 2>&1 || true").await.unwrap();
        assert!(
            root["output"]
                .as_str()
                .unwrap()
                .contains("no new privileges")
        );
        let long = shell("yes | head -c 100000").await.unwrap();
        assert_eq!(long["truncated"], true);
        std::fs::remove_dir_all(home).unwrap();
    }
}
