use std::{
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use async_trait::async_trait;
use serde_json::Value;

use crate::approval::ApprovedAction;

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
    pub parameters: Value,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolContext {
    pub timeout: Duration,
    pub working_directory: PathBuf,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ToolOutcome {
    Verified { data: Value },
    Unverified { data: Value, reason: String },
}

#[derive(Debug, thiserror::Error)]
pub enum ToolError {
    #[error("a aprovação era para \"{approved}\", não para \"{requested}\"")]
    WrongTool { approved: String, requested: String },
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

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        Ok(args)
    }

    fn assess(&self, args: &Value) -> Risk;

    fn describe(&self, args: &Value) -> String;

    fn time_limit(&self) -> Duration {
        Duration::from_secs(15)
    }

    fn can_interrupt(&self, _args: &Value) -> bool {
        false
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        ctx: ToolContext,
    ) -> Result<ToolOutcome, ToolError>;
}
