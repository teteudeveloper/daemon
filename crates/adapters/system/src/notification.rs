use std::process::Stdio;

use daemon_domain::reminder::Notifier;
use tokio::process::Command;
use tracing::warn;

#[derive(Debug, Clone, Copy, Default)]
pub struct DesktopNotifier;

impl Notifier for DesktopNotifier {
    fn notify(&self, text: &str) {
        let shown = Command::new("notify-send")
            .args(["--app-name=Daemon", "--icon=daemon", "--", "Daemon", text])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match shown {
            Ok(mut child) => {
                tokio::spawn(async move { child.wait().await });
            }
            Err(error) => warn!(%error, "could not show a notification"),
        }
    }
}
