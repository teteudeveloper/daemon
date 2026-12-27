//! Lets other programs, such as a keyboard shortcut, control the running service.

use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Arc, OnceLock},
    time::Duration,
};

use anyhow::{Context, Result, bail};
use daemon_application::channels::ControlRequest;
use daemon_ipc::{ControlCommand, MAX_LINE, Status, WATCH};
use daemon_web::{Access, Invitation};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::{UnixListener, UnixStream},
    sync::{mpsc, oneshot, watch},
    time::timeout,
};
use tracing::warn;

const PATIENCE: Duration = Duration::from_secs(2);

/// Asks how to connect another device. Only from this computer.
const CONNECT: &str = "connect";

/// Filled when other devices can connect.
pub type Invite = Arc<OnceLock<(Access, u16)>>;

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
    pub async fn start(
        socket: PathBuf,
        status: watch::Receiver<Status>,
        invite: Invite,
    ) -> Result<(
        Self,
        mpsc::Receiver<ControlRequest>,
        mpsc::Sender<ControlRequest>,
    )> {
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
        tokio::spawn(accept(listener, requests.clone(), status, invite));
        Ok((Self(socket), receiver, requests))
    }
}

async fn accept(
    listener: UnixListener,
    requests: mpsc::Sender<ControlRequest>,
    status: watch::Receiver<Status>,
    invite: Invite,
) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(answer(
                    stream,
                    requests.clone(),
                    status.clone(),
                    invite.clone(),
                ));
            }
            Err(error) => {
                warn!(%error, "control connection refused");
                tokio::time::sleep(PATIENCE).await;
            }
        }
    }
}

async fn answer(
    mut stream: UnixStream,
    requests: mpsc::Sender<ControlRequest>,
    status: watch::Receiver<Status>,
    invite: Invite,
) {
    let (reader, mut writer) = stream.split();
    let mut line = String::new();
    let mut reader = BufReader::new(reader.take(MAX_LINE));
    let read = timeout(PATIENCE, reader.read_line(&mut line)).await;
    if line.trim() == WATCH {
        // Ends when the indicator leaves, which is its right.
        let _ = report(&mut writer, status).await;
        return;
    }
    if line.trim() == CONNECT {
        let invitation = invite
            .get()
            .and_then(|(access, port)| Invitation::new(access, *port).ok())
            .and_then(|invitation| serde_json::to_string(&invitation).ok());
        let _ = writer
            .write_all(invitation.unwrap_or_default().as_bytes())
            .await;
        return;
    }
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

/// Sends the status at every change.
async fn report(
    writer: &mut (impl AsyncWriteExt + Unpin),
    mut status: watch::Receiver<Status>,
) -> Result<()> {
    loop {
        let line = serde_json::to_string(&*status.borrow_and_update())?;
        writer.write_all(format!("{line}\n").as_bytes()).await?;
        status.changed().await?;
    }
}

/// Asks the running service for a way to connect another device.
pub async fn invitation(socket: &Path) -> Result<Invitation> {
    let mut stream = UnixStream::connect(socket)
        .await
        .context("o Daemon não está em execução")?;
    stream.write_all(format!("{CONNECT}\n").as_bytes()).await?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).await?;
    if reply.is_empty() {
        bail!(
            "o acesso por outros aparelhos está desligado; coloque `enabled = true` na seção \
             [remote] da configuração e reinicie o Daemon"
        );
    }
    serde_json::from_str(&reply).context("resposta inesperada do serviço")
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
    use daemon_ipc::Face;

    use super::*;

    #[tokio::test]
    async fn commands_reach_the_service() {
        let directory = std::env::temp_dir().join(format!("daemon-control-{}", std::process::id()));
        let socket = directory.join("control.sock");
        let status = watch::Sender::new(Status::default());
        let (server, mut requests, _) =
            ControlServer::start(socket.clone(), status.subscribe(), Invite::default())
                .await
                .unwrap();
        let second = ControlServer::start(socket.clone(), status.subscribe(), Invite::default());
        assert!(second.await.is_err());

        let watched = socket.clone();
        let (first, seen) = oneshot::channel();
        let watching = tokio::task::spawn_blocking(move || {
            let mut faces = daemon_ipc::watch(&watched)
                .unwrap()
                .map(|status| status.face);
            first.send(faces.next()).unwrap();
            faces.next()
        });
        assert_eq!(seen.await.unwrap(), Some(Face::Hidden));
        status.send_modify(|status| status.face = Face::Speaking);
        assert_eq!(watching.await.unwrap(), Some(Face::Speaking));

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
