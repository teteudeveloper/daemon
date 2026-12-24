//! Lets other programs, such as a keyboard shortcut, control the running service.

use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    sync::{mpsc, oneshot},
    time::timeout,
};
use tracing::warn;

const MAX_COMMAND: u64 = 32;
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ControlCommand {
    Mute,
    Unmute,
}

impl ControlCommand {
    pub fn name(self) -> &'static str {
        match self {
            Self::Mute => "mute",
            Self::Unmute => "unmute",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        [Self::Mute, Self::Unmute]
            .into_iter()
            .find(|command| command.name() == text.trim())
    }
}

/// A command and where to report that it was carried out.
pub type ControlRequest = (ControlCommand, oneshot::Sender<()>);

/// Removes the socket when the service ends.
#[derive(Debug)]
pub struct ControlServer(PathBuf);

impl Drop for ControlServer {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}

impl ControlServer {
    /// Fails when another instance is already running.
    pub async fn start(socket: PathBuf) -> Result<(Self, mpsc::Receiver<ControlRequest>)> {
        if UnixStream::connect(&socket).await.is_ok() {
            bail!("o Daemon já está em execução");
        }
        if let Some(directory) = socket.parent() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(directory)
                .with_context(|| format!("não foi possível criar {}", directory.display()))?;
        }
        // Left behind by a crash: nobody answered above.
        match fs::remove_file(&socket) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        let listener = UnixListener::bind(&socket)
            .with_context(|| format!("não foi possível abrir {}", socket.display()))?;
        fs::set_permissions(&socket, fs::Permissions::from_mode(0o600))?;
        let (requests, receiver) = mpsc::channel(4);
        tokio::spawn(accept(listener, requests));
        Ok((Self(socket), receiver))
    }
}

async fn accept(listener: UnixListener, requests: mpsc::Sender<ControlRequest>) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(answer(stream, requests.clone()));
            }
            Err(error) => {
                warn!(%error, "control connection refused");
                tokio::time::sleep(PATIENCE).await;
            }
        }
    }
}

async fn answer(mut stream: UnixStream, requests: mpsc::Sender<ControlRequest>) {
    let (reader, mut writer) = stream.split();
    let mut line = String::new();
    let mut reader = BufReader::new(reader.take(MAX_COMMAND));
    let read = timeout(PATIENCE, reader.read_line(&mut line)).await;
    let reply = match (read, ControlCommand::parse(&line)) {
        (Ok(Ok(_)), Some(command)) => {
            let (done, finished) = oneshot::channel();
            if requests.send((command, done)).await.is_ok() && finished.await.is_ok() {
                "ok\n"
            } else {
                "error\n"
            }
        }
        _ => "unknown\n",
    };
    // The other side may have given up waiting.
    let _ = writer.write_all(reply.as_bytes()).await;
}

/// Asks the running service to carry out a command.
pub async fn send(socket: &Path, command: ControlCommand) -> Result<()> {
    let mut stream = UnixStream::connect(socket)
        .await
        .context("o Daemon não está em execução")?;
    stream
        .write_all(format!("{}\n", command.name()).as_bytes())
        .await?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await?;
    if reply.trim() != "ok" {
        bail!("o Daemon recusou o comando");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn commands_reach_the_service() {
        let directory = std::env::temp_dir().join(format!("daemon-control-{}", std::process::id()));
        let socket = directory.join("control.sock");
        let (server, mut requests) = ControlServer::start(socket.clone()).await.unwrap();
        assert!(ControlServer::start(socket.clone()).await.is_err());

        let service = async {
            let (command, done) = requests.recv().await.unwrap();
            done.send(()).unwrap();
            command
        };
        let (sent, received) = tokio::join!(send(&socket, ControlCommand::Mute), service);
        sent.unwrap();
        assert_eq!(received, ControlCommand::Mute);

        drop(server);
        assert!(send(&socket, ControlCommand::Mute).await.is_err());
        fs::remove_dir_all(directory).unwrap();
    }
}
