use std::{fmt::Debug, process::Stdio, time::Duration};

use async_trait::async_trait;
use daemon_domain::action::ToolError;
use tokio::process::Command;

const TIMEOUT: Duration = Duration::from_secs(5);

/// Runs the system's own programs. Tests replace it to touch nothing.
#[async_trait]
pub trait Runner: Debug + Send + Sync {
    /// Returns what the program printed, or fails if it reported an error.
    async fn run(&self, program: &str, args: &[&str]) -> Result<String, ToolError>;
}

#[derive(Debug, Clone, Copy, Default)]
pub struct SystemRunner;

#[async_trait]
impl Runner for SystemRunner {
    async fn run(&self, program: &str, args: &[&str]) -> Result<String, ToolError> {
        // Arguments go straight to the program, so no shell can reinterpret them.
        let output = Command::new(program)
            .args(args)
            .env("LC_ALL", "C")
            .stdin(Stdio::null())
            .kill_on_drop(true)
            .output();
        let output = tokio::time::timeout(TIMEOUT, output)
            .await
            .map_err(|_| ToolError::TimedOut)?
            .map_err(|error| ToolError::Failed(format!("{program}: {error}")))?;
        if output.status.success() {
            Ok(String::from_utf8_lossy(&output.stdout).into_owned())
        } else {
            let message = String::from_utf8_lossy(&output.stderr);
            let message = message.lines().next().unwrap_or("sem detalhes").to_owned();
            Err(ToolError::Failed(format!("{program}: {message}")))
        }
    }
}

#[cfg(test)]
pub(crate) mod fake {
    use std::{fmt, sync::Mutex};

    use super::*;

    type Answer = Box<dyn Fn(&str) -> Result<String, ToolError> + Send + Sync>;

    /// Records each command line and answers from a function.
    pub struct FakeRunner {
        pub calls: Mutex<Vec<String>>,
        answer: Answer,
    }

    impl fmt::Debug for FakeRunner {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("FakeRunner")
        }
    }

    impl FakeRunner {
        pub fn new(
            answer: impl Fn(&str) -> Result<String, ToolError> + Send + Sync + 'static,
        ) -> Self {
            Self {
                calls: Mutex::default(),
                answer: Box::new(answer),
            }
        }
    }

    #[async_trait]
    impl Runner for FakeRunner {
        async fn run(&self, program: &str, args: &[&str]) -> Result<String, ToolError> {
            let line = format!("{program} {}", args.join(" "));
            self.calls.lock().unwrap().push(line.clone());
            (self.answer)(&line)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn arguments_are_not_interpreted_and_errors_are_reported() {
        let printed = SystemRunner.run("echo", &["$HOME; ls"]).await.unwrap();
        assert_eq!(printed.trim(), "$HOME; ls");
        assert!(SystemRunner.run("false", &[]).await.is_err());
        assert!(SystemRunner.run("programa-inexistente", &[]).await.is_err());
    }
}
