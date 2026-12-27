//! Installing and removing programs with the distribution's own manager. The
//! password goes to the system's window, never through here.

use std::{sync::Arc, time::Duration};

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
    text::fold,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Runner, invalid, parse, runner::Captured, texts, unverified, verified};

const PATIENCE: Duration = Duration::from_secs(15 * 60);
const MAX_OUTPUT: usize = 20_000;
/// The system does not start, or cannot be repaired, without them.
const ESSENTIAL: &[&str] = &[
    "apt",
    "base",
    "bash",
    "coreutils",
    "cosmic",
    "dbus",
    "dnf",
    "dpkg",
    "filesystem",
    "glibc",
    "gnome-shell",
    "grub",
    "kernel",
    "libc6",
    "limine",
    "linux",
    "mesa",
    "mkinitcpio",
    "networkmanager",
    "nvidia",
    "pacman",
    "pipewire",
    "plasma",
    "polkit",
    "rpm",
    "sudo",
    "systemd",
    "util-linux",
    "wireplumber",
    "zypper",
];

/// What changes from one distribution to another.
#[derive(Debug)]
struct Manager {
    program: &'static str,
    /// Succeeds when the package exists in the repositories.
    exists: &'static [&'static str],
    /// Succeeds when the package is installed.
    installed: &'static [&'static str],
    install: &'static [&'static str],
    remove: &'static [&'static str],
}

const MANAGERS: &[Manager] = &[
    Manager {
        program: "pacman",
        exists: &["pacman", "-Si", "--"],
        installed: &["pacman", "-Q", "--"],
        install: &["pacman", "-S", "--needed", "--noconfirm", "--"],
        remove: &["pacman", "-R", "--noconfirm", "--"],
    },
    Manager {
        program: "apt-get",
        exists: &["apt-cache", "show", "--"],
        installed: &["dpkg", "-s", "--"],
        install: &["apt-get", "install", "-y", "--"],
        remove: &["apt-get", "remove", "-y", "--"],
    },
    Manager {
        program: "dnf",
        exists: &["dnf", "-q", "info", "--"],
        installed: &["rpm", "-q", "--"],
        install: &["dnf", "install", "-y", "--"],
        remove: &["dnf", "remove", "-y", "--"],
    },
    Manager {
        program: "zypper",
        exists: &["rpm", "-q", "--whatprovides", "--"],
        installed: &["rpm", "-q", "--"],
        install: &["zypper", "--non-interactive", "install", "--"],
        remove: &["zypper", "--non-interactive", "remove", "--"],
    },
];

async fn manager(runner: &dyn Runner) -> Result<&'static Manager, ToolError> {
    for manager in MANAGERS {
        if runner.run(manager.program, &["--version"]).await.is_ok() {
            return Ok(manager);
        }
    }
    Err(ToolError::Refused(
        "não conheço o gerenciador de pacotes deste sistema".to_owned(),
    ))
}

async fn succeeds(runner: &dyn Runner, command: &[&str], package: &str) -> bool {
    let Some((program, args)) = command.split_first() else {
        return false;
    };
    let args: Vec<&str> = args.iter().copied().chain([package]).collect();
    runner.run(program, &args).await.is_ok()
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Package {
    package: String,
}

fn parameters() -> Value {
    texts(&[("package", "Name of the program or package")])
}

/// The ways a spoken name is usually written as a package.
fn candidates(spoken: &str) -> Vec<String> {
    let exact = spoken.trim().to_lowercase();
    let folded = fold(spoken);
    let words: Vec<&str> = folded.split(' ').filter(|word| !word.is_empty()).collect();
    let mut names = vec![exact, words.join("-"), words.concat()];
    names.retain(|name| is_name(name));
    names.dedup();
    names
}

/// Nothing that could pass for an option or for something else.
fn is_name(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "@._+-".contains(c))
}

async fn resolve(
    runner: &dyn Runner,
    args: &Value,
    known: fn(&Manager) -> &'static [&'static str],
    missing: &str,
) -> Result<Value, ToolError> {
    let asked: Package = parse(args)?;
    let command = known(manager(runner).await?);
    for name in candidates(&asked.package) {
        if succeeds(runner, command, &name).await {
            return Ok(json!({ "package": name }));
        }
    }
    let name = asked.package.trim().to_owned();
    Err(ToolError::Refused(format!("{missing} {name}")))
}

/// Runs the manager as root, which the system only allows after asking for the
/// password in its own window.
async fn change(
    runner: &dyn Runner,
    command: &'static [&'static str],
    package: &str,
) -> Result<(), ToolError> {
    let args: Vec<&str> = command.iter().copied().chain([package]).collect();
    let Captured { code, output, .. } = runner
        .capture("pkexec", &args, MAX_OUTPUT, PATIENCE)
        .await?;
    if code == Some(0) {
        return Ok(());
    }
    let output = output.to_lowercase();
    let reason = match code {
        Some(126 | 127) => "a autorização não foi dada na janela do sistema",
        _ if output.contains("404") || output.contains("failed to retrieve") => {
            "a lista de pacotes está desatualizada; atualize o sistema e tente de novo"
        }
        _ if output.contains("required by") || output.contains("breaks dependency") => {
            "outros programas precisam desse pacote"
        }
        _ if output.contains("unable to lock") || output.contains("could not get lock") => {
            "outra instalação está em andamento"
        }
        _ => return Err(ToolError::Failed(format!("exit code {code:?}"))),
    };
    Err(ToolError::Refused(reason.to_owned()))
}

/// Installs a program from the distribution's repositories.
#[derive(Debug, Clone)]
pub struct InstallPackage {
    pub runner: Arc<dyn Runner>,
}

impl InstallPackage {
    pub const NAME: &'static str = daemon_domain::tool_names::INSTALL_PACKAGE;
}

#[async_trait]
impl Tool for InstallPackage {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Installs a program".to_owned(),
            parameters: parameters(),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        let found = resolve(
            self.runner.as_ref(),
            &args,
            |manager| manager.exists,
            "não encontrei nos repositórios do sistema o pacote",
        )
        .await?;
        let package = found["package"].as_str().unwrap_or_default();
        let installed = manager(self.runner.as_ref()).await?.installed;
        if succeeds(self.runner.as_ref(), installed, package).await {
            return Err(ToolError::Refused(format!("{package} já está instalado")));
        }
        Ok(found)
    }

    fn assess(&self, args: &Value) -> Risk {
        parse::<Package>(args).map_or_else(
            |_| invalid(),
            |_| Risk::Confirm {
                reason: "um programa novo muda o sistema".to_owned(),
            },
        )
    }

    fn describe(&self, args: &Value) -> String {
        let package = args["package"].as_str().unwrap_or_default();
        format!("Vou instalar o pacote {package}. O sistema pedirá a senha em uma janela.")
    }

    fn time_limit(&self) -> Duration {
        PATIENCE
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let Package { package } = parse(&action.into_args_for(Self::NAME)?)?;
        let runner = self.runner.as_ref();
        let manager = manager(runner).await?;
        change(runner, manager.install, &package).await?;
        Ok(if succeeds(runner, manager.installed, &package).await {
            verified(format!("Instalei {package}."))
        } else {
            unverified(
                format!("A instalação de {package} terminou, mas não o encontrei."),
                "the package is not listed as installed",
            )
        })
    }
}

/// Removes an installed program.
#[derive(Debug, Clone)]
pub struct RemovePackage {
    pub runner: Arc<dyn Runner>,
}

impl RemovePackage {
    pub const NAME: &'static str = daemon_domain::tool_names::REMOVE_PACKAGE;
}

fn is_essential(package: &str) -> bool {
    ESSENTIAL.iter().any(|name| {
        package
            .strip_prefix(name)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('-'))
    })
}

#[async_trait]
impl Tool for RemovePackage {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Uninstalls a program".to_owned(),
            parameters: parameters(),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        resolve(
            self.runner.as_ref(),
            &args,
            |manager| manager.installed,
            "não encontrei instalado o pacote",
        )
        .await
    }

    fn assess(&self, args: &Value) -> Risk {
        match parse::<Package>(args) {
            Ok(Package { package }) if is_essential(&package) => Risk::Forbidden {
                reason: format!("o sistema precisa de {package} para funcionar"),
            },
            Ok(_) => Risk::Confirm {
                reason: "o programa deixa de existir no sistema".to_owned(),
            },
            Err(_) => invalid(),
        }
    }

    fn describe(&self, args: &Value) -> String {
        let package = args["package"].as_str().unwrap_or_default();
        format!("Vou desinstalar o pacote {package}. O sistema pedirá a senha em uma janela.")
    }

    fn time_limit(&self) -> Duration {
        PATIENCE
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let Package { package } = parse(&action.into_args_for(Self::NAME)?)?;
        let runner = self.runner.as_ref();
        let manager = manager(runner).await?;
        change(runner, manager.remove, &package).await?;
        Ok(if succeeds(runner, manager.installed, &package).await {
            unverified(
                format!("Pedi para remover {package}, mas ele continua instalado."),
                "the package is still listed as installed",
            )
        } else {
            verified(format!("Desinstalei {package}."))
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use daemon_domain::approval::{Decision, propose};

    use super::*;
    use crate::runner::fake::FakeRunner;

    /// A system with pacman, where only some packages exist.
    fn system(exists: &'static [&'static str]) -> Arc<FakeRunner> {
        let installed = AtomicBool::new(false);
        Arc::new(FakeRunner::new(move |line| {
            let ok = Ok(String::new());
            let no = Err(ToolError::Failed("exit 1".to_owned()));
            let package = line.rsplit(' ').next().unwrap_or_default();
            if line == "pacman --version" {
                ok
            } else if line.starts_with("pacman -Si") {
                if exists.contains(&package) { ok } else { no }
            } else if line.starts_with("pacman -Q") {
                if installed.load(Ordering::Relaxed) || package == "linux" {
                    ok
                } else {
                    no
                }
            } else if line.starts_with("pkexec pacman -S") {
                installed.store(true, Ordering::Relaxed);
                ok
            } else {
                no
            }
        }))
    }

    #[tokio::test]
    async fn spoken_names_become_exact_packages() {
        let runner = system(&["obs-studio"]);
        let tool = InstallPackage {
            runner: runner.clone(),
        };
        let asked = json!({ "package": "OBS Studio" });
        let Ok(Decision::NeedsConfirmation(pending)) = propose(&tool, asked).await else {
            panic!("it must be confirmed");
        };
        assert!(pending.description().contains("obs-studio"));
        let asked = json!({ "package": "inexistente" });
        assert!(matches!(
            propose(&tool, asked).await,
            Err(ToolError::Refused(_))
        ));
        let calls = runner.calls.lock().unwrap();
        assert!(!calls.iter().any(|call| call.starts_with("pkexec")));
    }

    #[tokio::test]
    async fn options_cannot_pass_for_names() {
        for name in ["-Rdd linux", "--overwrite", "a;b", "$(x)", ""] {
            assert!(candidates(name).iter().all(|name| is_name(name)), "{name}");
        }
        assert!(!is_name("--root") && !is_name("a/b"));
    }

    #[tokio::test]
    async fn the_system_cannot_be_broken() {
        let tool = RemovePackage {
            runner: system(&[]),
        };
        let asked = json!({ "package": "linux" });
        assert!(matches!(
            propose(&tool, asked).await,
            Ok(Decision::Forbidden { .. })
        ));
        assert!(is_essential("linux-cachyos") && is_essential("systemd-libs"));
        assert!(!is_essential("basecamp") && !is_essential("vlc"));
    }

    #[tokio::test]
    async fn success_is_only_what_was_observed() {
        let runner = system(&["vlc"]);
        change(&*runner, MANAGERS[0].install, "vlc").await.unwrap();
        assert!(succeeds(&*runner, MANAGERS[0].installed, "vlc").await);
        assert_eq!(
            runner.calls.lock().unwrap()[0],
            "pkexec pacman -S --needed --noconfirm -- vlc"
        );
    }
}
