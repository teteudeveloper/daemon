//! How the service fits in the user's session: the state it shows, the warning
//! that it is ready, and being opened as an application.

use std::{
    env, fs,
    io::{self, Write},
    os::{
        linux::net::SocketAddrExt,
        unix::{
            ffi::OsStrExt,
            fs::OpenOptionsExt,
            net::{SocketAddr, UnixDatagram},
        },
    },
    process::{Command, Stdio},
};

use anyhow::{Context, Result, bail};
use daemon_config::XdgPaths;
use daemon_ipc::ControlCommand;
use tracing::warn;

use crate::control;

const UNIT: &str = "daemond.service";

/// Tells systemd that the service is ready. Outside of it, does nothing.
pub fn ready() {
    let Some(path) = env::var_os("NOTIFY_SOCKET") else {
        return;
    };
    let notify = || -> io::Result<()> {
        let address = match path.as_bytes() {
            [b'@', name @ ..] => SocketAddr::from_abstract_name(name)?,
            _ => SocketAddr::from_pathname(&path)?,
        };
        UnixDatagram::unbound()?.send_to_addr(b"READY=1", &address)?;
        Ok(())
    };
    if let Err(error) = notify() {
        warn!(%error, "could not tell systemd that the service is ready");
    }
}

/// What the icon of the application does: starts the service if necessary, and
/// makes it say that it is listening. There is no window to show problems, so
/// they go to a notification.
pub fn open() -> Result<()> {
    let result = try_open();
    if let Err(error) = &result {
        tell(&format!("Não foi possível abrir: {error:#}"));
    }
    result
}

fn try_open() -> Result<()> {
    let socket = daemon_ipc::socket().context("a sessão não tem XDG_RUNTIME_DIR")?;
    if daemon_ipc::send(&socket, ControlCommand::Greet).is_ok() {
        return Ok(());
    }
    // After repeated failures, systemd refuses to start it without this.
    let _ = systemctl(&["reset-failed", UNIT]);
    // Returns when the service is ready.
    if !systemctl(&["start", UNIT])? {
        bail!("o serviço não iniciou; veja `journalctl --user -u {UNIT}`");
    }
    daemon_ipc::send(&socket, ControlCommand::Greet).context("o serviço não respondeu")
}

/// Shows on the screen how to connect another device.
pub fn connect(paths: &XdgPaths) -> Result<()> {
    let result = try_connect(paths);
    if let Err(error) = &result {
        tell(&format!("Não foi possível conectar: {error:#}"));
    }
    result
}

#[tokio::main(flavor = "current_thread")]
async fn try_connect(paths: &XdgPaths) -> Result<()> {
    let invitation = control::invitation(&paths.control_socket()).await?;
    println!(
        "Abra {} no outro aparelho e digite o código {}.\nEle vale por 5 minutos.",
        invitation.address,
        invitation.spoken_code()
    );
    let page = paths.runtime_dir().join("connect.html");
    // Only the user can read the code.
    let _ = fs::remove_file(&page);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&page)?
        .write_all(invitation.page().as_bytes())?;
    // Without a browser here, the terminal is enough.
    let _ = Command::new("xdg-open")
        .arg(&page)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(())
}

fn systemctl(args: &[&str]) -> Result<bool> {
    let status = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .stderr(Stdio::null())
        .status()
        .context("systemctl")?;
    Ok(status.success())
}

fn tell(text: &str) {
    // Not every desktop has it, and the error also goes to the terminal.
    let _ = Command::new("notify-send")
        .args(["--app-name=Daemon", "--icon=daemon", "Daemon", text])
        .stderr(Stdio::null())
        .status();
}

#[cfg(test)]
mod tests {
    use daemon_config::XdgPaths;

    #[test]
    fn everyone_looks_for_the_service_in_the_same_place() {
        if let Some(socket) = daemon_ipc::socket() {
            assert_eq!(socket, XdgPaths::from_env().unwrap().control_socket());
        }
    }
}
