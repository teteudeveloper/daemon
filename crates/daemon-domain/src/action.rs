use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use async_trait::async_trait;
use serde_json::Value;

use crate::approval::ApprovedAction;

/// Unique within one run of the service.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ActionId(u64);

impl ActionId {
    pub(crate) fn next() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }

    pub fn get(self) -> u64 {
        self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Risk {
    Safe,
    Confirm { reason: String },
    Forbidden { reason: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ToolSpec {
    pub name: String,
    pub description: String,
    /// JSON Schema the arguments must satisfy.
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolContext {
    pub timeout: Duration,
    pub working_directory: PathBuf,
}

/// Keeps "it ran" apart from "it worked", so success is only announced when checked.
#[derive(Debug, Clone, PartialEq)]
pub enum ToolOutcome {
    /// The effect was observed after the execution.
    Verified { data: Value },
    /// The request was sent, but its effect could not be observed.
    Unverified { data: Value, reason: String },
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("a aprovação era para \"{approved}\", não para \"{requested}\"")]
    WrongTool { approved: String, requested: String },
    /// The reason is said to the user as it is.
    #[error("{0}")]
    Refused(String),
    #[error("argumentos inválidos: {0}")]
    InvalidArguments(String),
    #[error("a ação passou do tempo limite")]
    TimedOut,
    #[error("a ação falhou: {0}")]
    Failed(String),
}

#[async_trait]
pub trait Tool: Send + Sync {
    fn spec(&self) -> ToolSpec;

    /// Turns what was asked, such as the spoken name of an application, into the
    /// exact target. The risk, the confirmation and the execution all use the
    /// result, so the target cannot change along the way.
    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        Ok(args)
    }

    /// When in doubt, implementations must return [`Risk::Confirm`].
    fn assess(&self, args: &Value) -> Risk;

    /// The concrete effect, as it will be read to the user.
    fn describe(&self, args: &Value) -> String;

    /// Requires proof of approval, which only the `approval` module can issue.
    /// Longer than any wait of the tool to see its own effect.
    fn time_limit(&self) -> Duration {
        Duration::from_secs(15)
    }

    /// Whether giving up halfway leaves nothing half done.
    fn can_interrupt(&self, _args: &Value) -> bool {
        false
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        ctx: ToolContext,
    ) -> Result<ToolOutcome, ToolError>;
}
