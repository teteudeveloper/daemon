//! Tools that act on the system, and the record of what they did.
//!
//! Every tool reports what it could observe, never what it merely requested.

mod applications;
mod audit;
mod blocked;
mod command;
mod files;
mod machine;
mod media;
mod packages;
mod power;
mod runner;
mod running;
mod system;
mod volume;
mod web;

pub use applications::{CloseApplication, ForceClose, OpenApplication};
pub use audit::{AuditEntry, AuditError, AuditLog, Stage};
pub use command::{RunCommand, RunShell, Sandbox};
pub use files::{Boundaries, FindFile, MoveFile, OpenFile, RenameFile, RunFile, TrashFile};
pub use machine::{describe_computer, installed_applications};
pub use media::Media;
pub use packages::{InstallPackage, RemovePackage};
pub use power::Power;
pub use runner::{Captured, Runner, SystemRunner};
pub use system::{SystemInfo, today};
pub use volume::Volume;
pub use web::{Weather, WebSearch};

use daemon_domain::action::{Risk, ToolError, ToolOutcome};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};

/// Reads the arguments into the type each tool declares.
fn parse<T: DeserializeOwned>(args: &Value) -> Result<T, ToolError> {
    T::deserialize(args).map_err(|error| ToolError::InvalidArguments(error.to_string()))
}

/// Arguments that cannot be understood are never executed.
fn invalid() -> Risk {
    Risk::Forbidden {
        reason: "não entendi os detalhes do pedido".to_owned(),
    }
}

fn verified(summary: impl Into<String>) -> ToolOutcome {
    ToolOutcome::Verified {
        data: json!({ "summary": summary.into() }),
    }
}

fn unverified(summary: impl Into<String>, reason: &str) -> ToolOutcome {
    ToolOutcome::Unverified {
        data: json!({ "summary": summary.into() }),
        reason: reason.to_owned(),
    }
}

/// The schema of a tool that takes one word out of a fixed list.
fn choice(field: &str, options: &[&str]) -> Value {
    json!({
        "type": "object",
        "properties": { field: { "type": "string", "enum": options } },
        "required": [field],
        "additionalProperties": false,
    })
}

/// The schema of a tool that takes only texts, all of them required.
fn texts(fields: &[(&str, &str)]) -> Value {
    let properties: serde_json::Map<String, Value> = fields
        .iter()
        .map(|(name, description)| {
            let property = json!({ "type": "string", "description": description });
            ((*name).to_owned(), property)
        })
        .collect();
    let required: Vec<&str> = fields.iter().map(|(name, _)| *name).collect();
    json!({
        "type": "object",
        "properties": properties,
        "required": required,
        "additionalProperties": false,
    })
}

#[cfg(test)]
mod testing {
    use std::{path::PathBuf, time::Duration};

    use daemon_domain::{
        action::{Tool, ToolContext, ToolError, ToolOutcome},
        approval::{ConfirmationRules, Decision, Resolution, propose},
    };
    use serde_json::Value;

    pub fn context() -> ToolContext {
        ToolContext {
            timeout: Duration::from_secs(5),
            working_directory: PathBuf::from("/"),
        }
    }

    /// Runs a tool the way the service does, answering "confirmo" if asked.
    pub async fn run(tool: &dyn Tool, args: Value) -> Result<ToolOutcome, ToolError> {
        let action = match propose(tool, args).await? {
            Decision::Approved(action) => action,
            Decision::NeedsConfirmation(pending) => {
                let now = std::time::Instant::now();
                let rules = ConfirmationRules::new(&["confirmo"]).unwrap();
                match pending
                    .question_finished(now, Duration::from_secs(8))
                    .resolve(rules.read("confirmo"), now)
                {
                    Resolution::Approved(action) => action,
                    other => panic!("expected an approval, got {other:?}"),
                }
            }
            Decision::Forbidden { reason } => return Err(ToolError::Refused(reason)),
        };
        tool.execute(action, context()).await
    }

    pub fn summary(outcome: &ToolOutcome) -> &str {
        let (ToolOutcome::Verified { data } | ToolOutcome::Unverified { data, .. }) = outcome;
        data["summary"].as_str().unwrap()
    }
}
