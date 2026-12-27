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
    let _ = systemctl(&["reset-failed", UNIT]);
    if !systemctl(&["start", UNIT])? {
        bail!("o serviço não iniciou; veja `journalctl --user -u {UNIT}`");
    }
    daemon_ipc::send(&socket, ControlCommand::Greet).context("o serviço não respondeu")
}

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
    let _ = fs::remove_file(&page);
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&page)?
        .write_all(invitation.page().as_bytes())?;
    let _ = Command::new("xdg-open")
        .arg(&page)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    Ok(())
}

pub fn settings(paths: &XdgPaths) -> Result<()> {
    let result = try_settings(paths);
    if let Err(error) = &result {
        tell(&format!(
            "Não foi possível abrir as configurações: {error:#}"
        ));
    }
    result
}

#[tokio::main(flavor = "current_thread")]
async fn try_settings(paths: &XdgPaths) -> Result<()> {
    let invitation = control::invitation(&paths.control_socket()).await?;
    let page = invitation.local_settings();
    println!("Abrindo {page}");
    let opened = Command::new("xdg-open")
        .arg(&page)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .context("xdg-open")?;
    if !opened.success() {
        bail!("abra {page} no navegador");
    }
    Ok(())
}

pub fn restart() {
    let restarted = Command::new("systemctl")
        .args(["--user", "--no-block", "restart", UNIT])
        .spawn();
    if let Err(error) = restarted {
        warn!(%error, "could not restart to apply the settings");
    }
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
