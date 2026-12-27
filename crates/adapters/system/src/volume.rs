use std::sync::Arc;

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Runner, invalid, parse, unverified, verified};

const SINK: &str = "@DEFAULT_AUDIO_SINK@";
const STEP: u32 = 10;

/// Changes the volume of the default output, through PipeWire.
#[derive(Debug, Clone)]
pub struct Volume {
    pub runner: Arc<dyn Runner>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    action: Action,
    percent: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Get,
    Set,
    Up,
    Down,
    Mute,
    Unmute,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Level {
    percent: u32,
    muted: bool,
}

impl Volume {
    pub const NAME: &'static str = daemon_domain::tool_names::VOLUME;

    async fn level(&self) -> Result<Level, ToolError> {
        let printed = self.runner.run("wpctl", &["get-volume", SINK]).await?;
        read_level(&printed)
            .ok_or_else(|| ToolError::Failed(format!("volume ilegível: {}", printed.trim())))
    }
}

/// Reads "Volume: 0.40 [MUTED]".
fn read_level(printed: &str) -> Option<Level> {
    let value = printed.trim().strip_prefix("Volume:")?.trim();
    let number: f64 = value.split_whitespace().next()?.parse().ok()?;
    Some(Level {
        percent: (number * 100.0).round() as u32,
        muted: value.contains("[MUTED]"),
    })
}

#[async_trait]
impl Tool for Volume {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Reads or changes the volume of the computer".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["get", "set", "up", "down", "mute", "unmute"],
                    },
                    "percent": { "type": "integer", "minimum": 0, "maximum": 100 },
                },
                "required": ["action"],
                "additionalProperties": false,
            }),
        }
    }

    fn assess(&self, args: &Value) -> Risk {
        match parse::<Args>(args) {
            Ok(Args {
                percent: Some(101..),
                ..
            }) => Risk::Forbidden {
                reason: "o volume vai de zero a cem".to_owned(),
            },
            Ok(Args {
                action: Action::Set,
                percent: None,
            })
            | Err(_) => invalid(),
            Ok(_) => Risk::Safe,
        }
    }

    fn describe(&self, _: &Value) -> String {
        "Vou mudar o volume.".to_owned()
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let args: Args = parse(&action.into_args_for(Self::NAME)?)?;
        let before = self.level().await?;
        let amount = args.percent.unwrap_or(STEP);
        let wanted = match args.action {
            Action::Get => before,
            Action::Set => Level {
                percent: amount,
                ..before
            },
            Action::Up => Level {
                percent: before.percent.saturating_add(amount).min(100),
                ..before
            },
            Action::Down => Level {
                percent: before.percent.saturating_sub(amount),
                ..before
            },
            Action::Mute => Level {
                muted: true,
                ..before
            },
            Action::Unmute => Level {
                muted: false,
                ..before
            },
        };
        if wanted.percent != before.percent {
            let percent = format!("{}%", wanted.percent);
            self.runner
                .run("wpctl", &["set-volume", SINK, &percent])
                .await?;
        }
        if wanted.muted != before.muted {
            let muted = if wanted.muted { "1" } else { "0" };
            self.runner.run("wpctl", &["set-mute", SINK, muted]).await?;
        }

        let after = self.level().await?;
        let state = match after {
            Level { muted: true, .. } => "O som está mudo".to_owned(),
            Level { percent, .. } => format!("O volume está em {percent}%"),
        };
        Ok(if after == wanted {
            verified(format!("{state}."))
        } else {
            unverified(
                format!("Tentei mudar o volume, mas ele não obedeceu. {state}."),
                "the level read back is not the one requested",
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;
    use crate::{
        runner::fake::FakeRunner,
        testing::{run, summary},
    };

    /// Behaves like wpctl, or ignores the requests if `stuck`.
    fn mixer(level: f64, stuck: bool) -> Volume {
        let state = Mutex::new((level, false));
        Volume {
            runner: Arc::new(FakeRunner::new(move |line| {
                let mut state = state.lock().unwrap();
                let last = line.rsplit(' ').next().unwrap();
                if !stuck && line.contains("set-volume") {
                    state.0 = last.trim_end_matches('%').parse::<f64>().unwrap() / 100.0;
                } else if !stuck && line.contains("set-mute") {
                    state.1 = last == "1";
                }
                let muted = if state.1 { " [MUTED]" } else { "" };
                Ok(format!("Volume: {:.2}{muted}\n", state.0))
            })),
        }
    }

    #[tokio::test]
    async fn each_change_is_checked() {
        let tool = mixer(0.4, false);
        for (args, said) in [
            (json!({"action": "up"}), "O volume está em 50%."),
            (
                json!({"action": "down", "percent": 80}),
                "O volume está em 0%.",
            ),
            (
                json!({"action": "set", "percent": 95}),
                "O volume está em 95%.",
            ),
            (json!({"action": "up"}), "O volume está em 100%."),
            (json!({"action": "mute"}), "O som está mudo."),
            (json!({"action": "unmute"}), "O volume está em 100%."),
        ] {
            let outcome = run(&tool, args.clone()).await.unwrap();
            assert!(matches!(outcome, ToolOutcome::Verified { .. }), "{args}");
            assert_eq!(summary(&outcome), said, "{args}");
        }
    }

    #[tokio::test]
    async fn success_is_never_faked() {
        let args = json!({"action": "set", "percent": 10});
        let outcome = run(&mixer(0.4, true), args).await.unwrap();
        assert!(matches!(outcome, ToolOutcome::Unverified { .. }));
    }

    #[test]
    fn bad_arguments_are_refused() {
        let tool = mixer(0.4, false);
        for args in [
            json!({}),
            json!({"action": "set"}),
            json!({"action": "set", "percent": 150}),
            json!({"action": "explode"}),
            json!({"action": "up", "extra": 1}),
        ] {
            assert!(
                matches!(tool.assess(&args), Risk::Forbidden { .. }),
                "{args}"
            );
        }
    }
}
