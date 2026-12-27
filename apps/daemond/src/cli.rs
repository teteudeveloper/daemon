use std::{ffi::OsString, path::PathBuf};

use anyhow::{Result, anyhow, bail};

use daemon_ipc::ControlCommand;

#[cfg(not(feature = "dev-text"))]
macro_rules! dev_usage {
    () => {
        ""
    };
}

#[cfg(feature = "dev-text")]
macro_rules! dev_usage {
    () => {
        "
Desenvolvimento:
  say TEXTO      fala o texto; aceita --voice VOZ, --language IDIOMA (como en)
                 e --out ARQUIVO.wav
  voice-test     fala as 20 frases de avaliação; aceita --voice VOZ e --out PASTA
  hear ARQUIVO   transcreve um arquivo WAV
  voices ARQUIVO compara as vozes de arquivos WAV
  try PEDIDO     atende um pedido escrito, ou vários em sequência; o que pede
                 confirmação não é executado
  evaluate ARQUIVO  mede as respostas da IA com pedidos fixos e ações simuladas;
                    usa a configuração padrão ou a de --config
  wake-test      ouve o microfone e mostra se o nome foi reconhecido
"
    };
}

pub const USAGE: &str = concat!(
    "\
Daemon, assistente pessoal por voz

Uso: daemond <comando> [--config ARQUIVO]

Comandos:
  open             inicia o serviço, se for preciso, e avisa que está ouvindo
  run              executa o serviço neste terminal
  mute             faz o serviço parar de ouvir e libera o microfone
  unmute           faz o serviço voltar a ouvir
  toggle           alterna entre os dois; bom para um atalho de teclado
  connect          mostra na tela como conectar um celular ou outro computador
  settings         abre as configurações no navegador
  devices          lista os aparelhos conectados
  disconnect       desconecta todos os aparelhos
  set OPÇÃO VALOR  muda uma opção, como em: set assistant.name Jarvis
  check-config     valida a configuração e sai
  help             mostra esta ajuda
  version          mostra a versão
",
    dev_usage!(),
    "
Variáveis:
  DAEMON_LOG     nível dos logs, como info ou debug (padrão: info)"
);

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    Open,
    Run {
        config: Option<PathBuf>,
    },
    CheckConfig {
        config: Option<PathBuf>,
    },
    Control(ControlCommand),
    Connect,
    Settings,
    Devices,
    Disconnect,
    Set {
        key: String,
        value: String,
    },
    #[cfg(feature = "dev-text")]
    Hear {
        files: Vec<PathBuf>,
    },
    #[cfg(feature = "dev-text")]
    Voices {
        files: Vec<PathBuf>,
    },
    #[cfg(feature = "dev-text")]
    Try {
        requests: Vec<String>,
    },
    #[cfg(feature = "dev-text")]
    Evaluate {
        file: PathBuf,
        config: Option<PathBuf>,
    },
    #[cfg(feature = "dev-text")]
    WakeTest {
        config: Option<PathBuf>,
    },
    #[cfg(feature = "dev-text")]
    Say {
        text: String,
        options: Options,
    },
    #[cfg(feature = "dev-text")]
    VoiceTest {
        options: Options,
    },
    Help,
    Version,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Options {
    pub config: Option<PathBuf>,
    #[cfg(feature = "dev-text")]
    pub voice: Option<String>,
    #[cfg(feature = "dev-text")]
    pub language: Option<String>,
    #[cfg(feature = "dev-text")]
    pub out: Option<PathBuf>,
}

pub fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command> {
    let mut args = args.into_iter();
    let Some(command) = args.next() else {
        bail!("informe um comando\n\n{USAGE}");
    };
    let command = command.to_string_lossy().into_owned();
    Ok(match command.as_str() {
        "help" | "--help" | "-h" => Command::Help,
        "version" | "--version" | "-V" => Command::Version,
        "open" => Command::Open,
        "run" => Command::Run {
            config: options(args, false)?.config,
        },
        "set" => match (args.next(), args.next(), args.next()) {
            (Some(key), Some(value), None) => Command::Set {
                key: key.to_string_lossy().into_owned(),
                value: value.to_string_lossy().into_owned(),
            },
            _ => bail!("informe a opção e o valor"),
        },
        "check-config" => Command::CheckConfig {
            config: options(args, false)?.config,
        },
        "mute" => Command::Control(ControlCommand::Mute),
        "unmute" => Command::Control(ControlCommand::Unmute),
        "toggle" => Command::Control(ControlCommand::Toggle),
        "connect" => Command::Connect,
        "settings" => Command::Settings,
        "devices" => Command::Devices,
        "disconnect" => Command::Disconnect,
        #[cfg(feature = "dev-text")]
        "hear" => Command::Hear {
            files: args.map(PathBuf::from).collect(),
        },
        #[cfg(feature = "dev-text")]
        "voices" => Command::Voices {
            files: args.map(PathBuf::from).collect(),
        },
        #[cfg(feature = "dev-text")]
        "try" => {
            let requests: Vec<String> = args
                .map(|text| text.to_string_lossy().into_owned())
                .collect();
            if requests.is_empty() {
                bail!("informe o pedido");
            }
            Command::Try { requests }
        }
        #[cfg(feature = "dev-text")]
        "evaluate" => match args.next() {
            Some(file) => Command::Evaluate {
                file: file.into(),
                config: options(args, false)?.config,
            },
            None => bail!("informe o arquivo, como evals/requests.toml"),
        },
        #[cfg(feature = "dev-text")]
        "wake-test" => Command::WakeTest {
            config: options(args, false)?.config,
        },
        #[cfg(feature = "dev-text")]
        "say" => match args.next() {
            Some(text) => Command::Say {
                text: text.to_string_lossy().into_owned(),
                options: options(args, true)?,
            },
            None => bail!("informe o texto a falar"),
        },
        #[cfg(feature = "dev-text")]
        "voice-test" => Command::VoiceTest {
            options: options(args, true)?,
        },
        other => bail!("comando desconhecido: {other}\n\n{USAGE}"),
    })
}

fn options(
    mut args: impl Iterator<Item = OsString>,
    #[cfg_attr(not(feature = "dev-text"), expect(unused_variables))] speaks: bool,
) -> Result<Options> {
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        let name = arg.to_string_lossy();
        let mut value = || {
            args.next()
                .ok_or_else(|| anyhow!("{name} precisa de um valor"))
        };
        match name.as_ref() {
            "--config" => options.config = Some(value()?.into()),
            #[cfg(feature = "dev-text")]
            "--voice" if speaks => {
                options.voice = Some(value()?.to_string_lossy().into_owned());
            }
            #[cfg(feature = "dev-text")]
            "--language" if speaks => {
                options.language = Some(value()?.to_string_lossy().into_owned());
            }
            #[cfg(feature = "dev-text")]
            "--out" if speaks => options.out = Some(value()?.into()),
            _ => bail!("opção desconhecida: {name}\n\n{USAGE}"),
        }
    }
    Ok(options)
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
