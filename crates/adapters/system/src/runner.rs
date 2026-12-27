use std::{fmt::Debug, process::Stdio, time::Duration};

use async_trait::async_trait;
use daemon_domain::action::ToolError;
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

const TIMEOUT: Duration = Duration::from_secs(5);

/// Runs the system's own programs. Tests replace it to touch nothing.
#[async_trait]
pub trait Runner: Debug + Send + Sync {
    /// Returns what the program printed, or fails if it reported an error.
    async fn run(&self, program: &str, args: &[&str]) -> Result<String, ToolError>;

    /// For what may take long or print a lot. Errors reported by the program
    /// are part of the result.
    async fn capture(
        &self,
        program: &str,
        args: &[&str],
        max_output: usize,
        patience: Duration,
    ) -> Result<Captured, ToolError>;
}

/// What a program printed, on both outputs, and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Captured {
    /// Missing when a signal ended it.
    pub code: Option<i32>,
    pub output: String,
    pub truncated: bool,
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

    async fn capture(
        &self,
        program: &str,
        args: &[&str],
        max_output: usize,
        patience: Duration,
    ) -> Result<Captured, ToolError> {
        let failed = |error| ToolError::Failed(format!("{program}: {error}"));
        let mut child = Command::new(program)
            .args(args)
            .env("LC_ALL", "C.UTF-8")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(failed)?;
        let (stdout, stderr) = (child.stdout.take(), child.stderr.take());
        let work = async {
            tokio::join!(
                read(stdout, max_output),
                read(stderr, max_output),
                child.wait()
            )
        };
        let ((mut output, mut truncated), (errors, more), status) =
            tokio::time::timeout(patience, work)
                .await
                .map_err(|_| ToolError::TimedOut)?;
        truncated |= more || output.len() + errors.len() > max_output;
        output.extend(errors);
        output.truncate(max_output);
        Ok(Captured {
            code: status.map_err(failed)?.code(),
            output: String::from_utf8_lossy(&output).into_owned(),
            truncated,
        })
    }
}

/// Keeps the beginning and throws the rest away, so that the program is not
/// left waiting for someone to read it.
async fn read(source: Option<impl AsyncRead + Unpin>, limit: usize) -> (Vec<u8>, bool) {
    let (mut kept, mut truncated) = (Vec::new(), false);
    let Some(mut source) = source else {
        return (kept, truncated);
    };
    let mut buffer = [0; 4096];
    while let Ok(count @ 1..) = source.read(&mut buffer).await {
        let room = limit - kept.len();
        truncated |= count > room;
        kept.extend_from_slice(&buffer[..count.min(room)]);
    }
    (kept, truncated)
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

        async fn capture(
            &self,
            program: &str,
            args: &[&str],
            _: usize,
            _: Duration,
        ) -> Result<Captured, ToolError> {
            Ok(match self.run(program, args).await {
                Ok(output) => Captured {
                    code: Some(0),
                    output,
                    truncated: false,
                },
                Err(error) => Captured {
                    code: Some(1),
                    output: error.to_string(),
                    truncated: false,
                },
            })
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

    #[tokio::test]
    async fn long_outputs_are_cut_and_slow_programs_ended() {
        let runner = SystemRunner;
        let limit = Duration::from_secs(10);
        let script = "echo problema >&2; yes | head -c 200000; exit 3";
        let captured = runner
            .capture("sh", &["-c", script], 1_000, limit)
            .await
            .unwrap();
        assert_eq!((captured.code, captured.output.len()), (Some(3), 1_000));
        assert!(captured.truncated);

        let limit = Duration::from_millis(100);
        let slow = runner.capture("sleep", &["5"], 1_000, limit).await;
        assert!(matches!(slow, Err(ToolError::TimedOut)));
    }
}
