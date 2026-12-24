use std::{ffi::OsString, path::PathBuf};

use anyhow::{Result, bail};

pub const USAGE: &str = "\
Daemon, assistente pessoal por voz

Uso: daemond <comando> [--config ARQUIVO]

Comandos:
  run            inicia o serviço
  check-config   valida a configuração e sai
  help           mostra esta ajuda
  version        mostra a versão

Variáveis:
  DAEMON_LOG     nível dos logs, como info ou debug (padrão: info)";

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Run { config: Option<PathBuf> },
    CheckConfig { config: Option<PathBuf> },
    Help,
    Version,
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command> {
    let mut args = args.into_iter();
    let Some(command) = args.next() else {
        bail!("informe um comando\n\n{USAGE}");
    };
    let command = command.to_string_lossy().into_owned();
    match command.as_str() {
        "help" | "--help" | "-h" => return Ok(Command::Help),
        "version" | "--version" | "-V" => return Ok(Command::Version),
        "run" | "check-config" => {}
        other => bail!("comando desconhecido: {other}\n\n{USAGE}"),
    }
    let mut config = None;
    while let Some(arg) = args.next() {
        if arg != "--config" {
            bail!("opção desconhecida: {}\n\n{USAGE}", arg.to_string_lossy());
        }
        match args.next() {
            Some(path) => config = Some(PathBuf::from(path)),
            None => bail!("--config precisa do caminho de um arquivo"),
        }
    }
    Ok(if command == "run" {
        Command::Run { config }
    } else {
        Command::CheckConfig { config }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_words(words: &[&str]) -> Result<Command> {
        parse(words.iter().map(OsString::from))
    }

    #[test]
    fn reads_commands_and_options() {
        assert_eq!(
            parse_words(&["run"]).unwrap(),
            Command::Run { config: None }
        );
        assert_eq!(
            parse_words(&["check-config", "--config", "a.toml"]).unwrap(),
            Command::CheckConfig {
                config: Some("a.toml".into())
            }
        );
    }

    #[test]
    fn refuses_what_it_does_not_know() {
        for words in [&[][..], &["voar"], &["run", "--x"], &["run", "--config"]] {
            assert!(parse_words(words).is_err(), "{words:?}");
        }
    }
}
