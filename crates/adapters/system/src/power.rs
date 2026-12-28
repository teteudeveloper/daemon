use std::{env, fs, path::PathBuf, time::Duration};

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
};
use serde::Deserialize;
use serde_json::Value;
use tokio::time::Instant;
use zbus::{Connection, OwnedObjectPath, Proxy, proxy::CacheProperties};

use crate::{choice, invalid, parse, unverified, verified};

const SERVICE: &str = "org.freedesktop.login1";
const MANAGER_PATH: &str = "/org/freedesktop/login1";
const MANAGER: &str = "org.freedesktop.login1.Manager";
const USER_PATH: &str = "/org/freedesktop/login1/user/self";
const USER: &str = "org.freedesktop.login1.User";
const SESSION: &str = "org.freedesktop.login1.Session";
const LOCKING: Duration = Duration::from_secs(4);
const POLL: Duration = Duration::from_millis(200);

#[derive(Debug, Default)]
pub struct Power {
    connection: Option<Connection>,
    runtime: Option<PathBuf>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    action: Action,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Lock,
    Suspend,
    Reboot,
    PowerOff,
}

fn failed(error: zbus::Error) -> ToolError {
    ToolError::Failed(format!("logind: {error}"))
}

impl Power {
    pub const NAME: &'static str = daemon_domain::tool_names::POWER;

    async fn connect(&self) -> Result<Connection, ToolError> {
        match &self.connection {
            Some(connection) => Ok(connection.clone()),
            None => Connection::system().await.map_err(failed),
        }
    }

    fn has_lock_file(&self) -> bool {
        let runtime = self
            .runtime
            .clone()
            .or_else(|| env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from));
        runtime
            .and_then(|directory| fs::read_dir(directory).ok())
            .into_iter()
            .flatten()
            .flatten()
            .any(|file| {
                let name = file.file_name();
                let name = name.to_string_lossy();
                name.starts_with("cosmic-greeter-") && name.ends_with(".lock")
            })
    }

    async fn lock(&self) -> Result<ToolOutcome, ToolError> {
        let connection = self.connect().await?;
        let user = Proxy::new(&connection, SERVICE, USER_PATH, USER)
            .await
            .map_err(failed)?;
        let (_, path): (String, OwnedObjectPath) =
            user.get_property("Display").await.map_err(failed)?;
        let session: Proxy<'_> = zbus::proxy::Builder::new(&connection)
            .destination(SERVICE)
            .path(path)
            .interface(SESSION)
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(failed)?;
        session.call_method("Lock", &()).await.map_err(failed)?;

        let deadline = Instant::now() + LOCKING;
        while Instant::now() < deadline {
            let locked = session.get_property("LockedHint").await;
            if locked.map_err(failed)? || self.has_lock_file() {
                return Ok(verified("Bloqueei a tela."));
            }
            tokio::time::sleep(POLL).await;
        }
        Ok(unverified(
            "Mandei bloquear a tela.",
            "the session did not report being locked",
        ))
    }

    async fn change(&self, action: Action) -> Result<ToolOutcome, ToolError> {
        let (check, method, summary) = match action {
            Action::Reboot => ("CanReboot", "Reboot", "Reiniciando."),
            Action::PowerOff => ("CanPowerOff", "PowerOff", "Desligando."),
            _ => ("CanSuspend", "Suspend", ""),
        };
        let connection = self.connect().await?;
        let manager = Proxy::new(&connection, SERVICE, MANAGER_PATH, MANAGER)
            .await
            .map_err(failed)?;
        let able: String = manager.call(check, &()).await.map_err(failed)?;
        if able != "yes" && able != "challenge" {
            return Err(ToolError::Refused(
                "o sistema não permite isso agora".to_owned(),
            ));
        }
        let interactive = true;
        manager
            .call_method(method, &interactive)
            .await
            .map_err(failed)?;
        Ok(unverified(summary, "logind accepted the request"))
    }
}

#[async_trait]
impl Tool for Power {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Locks the screen, suspends, restarts or turns off the computer"
                .to_owned(),
            parameters: choice("action", &["lock", "suspend", "reboot", "power_off"]),
        }
    }

    fn assess(&self, args: &Value) -> Risk {
        match parse::<Args>(args).map(|args| args.action) {
            Ok(Action::Lock) => Risk::Safe,
            Ok(_) => Risk::Confirm {
                reason: "interrompe o que está em andamento".to_owned(),
            },
            Err(_) => invalid(),
        }
    }

    fn describe(&self, args: &Value) -> String {
        match parse::<Args>(args).map(|args| args.action) {
            Ok(Action::Suspend) => "Vou suspender o computador.",
            Ok(Action::Reboot) => "Vou reiniciar o computador, e o que não foi salvo será perdido.",
            Ok(Action::PowerOff) => {
                "Vou desligar o computador, e o que não foi salvo será perdido."
            }
            Ok(Action::Lock) | Err(_) => "Vou bloquear a tela.",
        }
        .to_owned()
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let args: Args = parse(&action.into_args_for(Self::NAME)?)?;
        match args.action {
            Action::Lock => self.lock().await,
            other => self.change(other).await,
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use serde_json::json;
    use zbus::{Guid, connection::Builder, interface};

    use super::*;
    use crate::testing::{run, summary};

    type Log = Arc<Mutex<Vec<String>>>;

    struct FakeManager {
        log: Log,
        able: &'static str,
    }

    #[interface(name = "org.freedesktop.login1.Manager")]
    impl FakeManager {
        fn can_reboot(&self) -> String {
            self.able.to_owned()
        }

        fn can_power_off(&self) -> String {
            self.able.to_owned()
        }

        fn can_suspend(&self) -> String {
            self.able.to_owned()
        }

        fn reboot(&self, interactive: bool) {
            self.log
                .lock()
                .unwrap()
                .push(format!("reboot {interactive}"));
        }

        fn power_off(&self, interactive: bool) {
            self.log.lock().unwrap().push(format!("off {interactive}"));
        }

        fn suspend(&self, interactive: bool) {
            self.log
                .lock()
                .unwrap()
                .push(format!("suspend {interactive}"));
        }
    }

    struct FakeUser;

    #[interface(name = "org.freedesktop.login1.User")]
    impl FakeUser {
        #[zbus(property)]
        fn display(&self) -> (String, OwnedObjectPath) {
            ("3".to_owned(), "/session/3".try_into().unwrap())
        }
    }

    struct FakeSession {
        locked: bool,
        obeys: bool,
    }

    #[interface(name = "org.freedesktop.login1.Session")]
    impl FakeSession {
        fn lock(&mut self) {
            self.locked = self.obeys;
        }

        #[zbus(property)]
        fn locked_hint(&self) -> bool {
            self.locked
        }
    }

    async fn fake(able: &'static str, obeys: bool) -> (Power, Log, Connection) {
        let log = Log::default();
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let manager = FakeManager {
            log: log.clone(),
            able,
        };
        let session = FakeSession {
            locked: false,
            obeys,
        };
        let server = Builder::unix_stream(theirs)
            .server(Guid::generate())
            .p2p()
            .serve_at(MANAGER_PATH, manager)
            .serve_at(USER_PATH, FakeUser)
            .serve_at("/session/3", session)
            .build();
        let client = Builder::unix_stream(ours).p2p().build();
        let (server, client) = tokio::try_join!(server, client).unwrap();
        let power = Power {
            connection: Some(client),
            runtime: Some(PathBuf::from("/nonexistent")),
        };
        (power, log, server)
    }

    #[tokio::test]
    async fn requests_reach_logind_after_the_confirmation() {
        let (power, log, _server) = fake("yes", true).await;
        for (action, call) in [
            ("suspend", "suspend true"),
            ("reboot", "reboot true"),
            ("power_off", "off true"),
        ] {
            let args = json!({ "action": action });
            assert!(matches!(power.assess(&args), Risk::Confirm { .. }));
            run(&power, args).await.unwrap();
            assert_eq!(log.lock().unwrap().pop().as_deref(), Some(call));
        }
    }

    #[tokio::test]
    async fn an_unavailable_action_is_not_requested() {
        let (power, log, _server) = fake("na", true).await;
        let result = run(&power, json!({ "action": "suspend" })).await;
        assert!(matches!(result, Err(ToolError::Refused(_))));
        assert!(log.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_lock_is_only_announced_when_it_happens() {
        let args = json!({ "action": "lock" });
        let (power, _, _server) = fake("yes", true).await;
        assert_eq!(power.assess(&args), Risk::Safe);
        let outcome = run(&power, args.clone()).await.unwrap();
        assert!(matches!(outcome, ToolOutcome::Verified { .. }));

        let (power, _, _server) = fake("yes", false).await;
        let outcome = run(&power, args).await.unwrap();
        assert!(matches!(outcome, ToolOutcome::Unverified { .. }));
        assert_eq!(summary(&outcome), "Mandei bloquear a tela.");

        let directory = env::temp_dir().join(format!("daemon-lock-{}", std::process::id()));
        fs::create_dir_all(&directory).unwrap();
        fs::write(directory.join("cosmic-greeter-3.lock"), "").unwrap();
        let (mut power, _, _server) = fake("yes", false).await;
        power.runtime = Some(directory.clone());
        let outcome = run(&power, json!({ "action": "lock" })).await.unwrap();
        assert!(matches!(outcome, ToolOutcome::Verified { .. }));
        fs::remove_dir_all(directory).unwrap();
    }
}
