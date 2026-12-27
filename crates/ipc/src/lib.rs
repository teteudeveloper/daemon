use std::{
    env, io,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};

pub const WATCH: &str = "watch";
pub const MAX_LINE: u64 = 32;
const PATIENCE: Duration = Duration::from_secs(10);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlCommand {
    Mute,
    Unmute,
    Toggle,
    Greet,
    Stop,
    Quit,
}

impl ControlCommand {
    pub fn name(self) -> &'static str {
        match self {
            Self::Mute => "mute",
            Self::Unmute => "unmute",
            Self::Toggle => "toggle",
            Self::Greet => "greet",
            Self::Stop => "stop",
            Self::Quit => "quit",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::Mute,
            Self::Unmute,
            Self::Toggle,
            Self::Greet,
            Self::Stop,
            Self::Quit,
        ]
        .into_iter()
        .find(|command| command.name() == text.trim())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Face {
    #[default]
    Hidden,
    Idle,
    Listening,
    Thinking,
    Speaking,
    Confirming,
    Muted,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    #[default]
    BottomRight,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Status {
    pub face: Face,
    pub level: f32,
    pub errors: u32,
    pub corner: Corner,
    pub muted: bool,
}

pub fn socket() -> Option<PathBuf> {
    let runtime = PathBuf::from(env::var_os("XDG_RUNTIME_DIR")?);
    runtime
        .is_absolute()
        .then(|| runtime.join("daemon/control.sock"))
}

pub fn send(socket: &Path, command: ControlCommand) -> io::Result<()> {
    let mut stream = connect(socket, command.name())?;
    stream.set_read_timeout(Some(PATIENCE))?;
    let mut reply = String::new();
    io::Read::read_to_string(&mut stream, &mut reply)?;
    if reply.trim() == "ok" {
        Ok(())
    } else {
        Err(io::Error::other("the service refused the command"))
    }
}

pub fn watch(socket: &Path) -> io::Result<impl Iterator<Item = Status> + use<>> {
    let stream = connect(socket, WATCH)?;
    Ok(BufReader::new(stream)
        .lines()
        .map_while(Result::ok)
        .filter_map(|line| serde_json::from_str(&line).ok()))
}

fn connect(socket: &Path, line: &str) -> io::Result<UnixStream> {
    let mut stream = UnixStream::connect(socket)?;
    stream.write_all(format!("{line}\n").as_bytes())?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn statuses_survive_the_trip() {
        let status = Status {
            face: Face::Confirming,
            level: 0.5,
            errors: 2,
            corner: Corner::TopLeft,
            muted: true,
        };
        let line = serde_json::to_string(&status).unwrap();
        assert_eq!(
            line,
            r#"{"face":"confirming","level":0.5,"errors":2,"corner":"top-left","muted":true}"#
        );
        assert_eq!(serde_json::from_str::<Status>(&line).unwrap(), status);
    }

    #[test]
    fn only_known_commands_are_accepted() {
        assert_eq!(ControlCommand::parse("mute\n"), Some(ControlCommand::Mute));
        assert_eq!(ControlCommand::parse("explode"), None);
    }
}
