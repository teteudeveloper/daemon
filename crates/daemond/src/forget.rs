use std::sync::Arc;

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
    memory::MemoryStore,
};
use serde_json::{Value, json};

/// Erases every memory and conversation.
pub struct ForgetEverythingTool {
    pub memory: Arc<dyn MemoryStore>,
}

impl ForgetEverythingTool {
    pub const NAME: &str = "forget_everything";
}

#[async_trait]
impl Tool for ForgetEverythingTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Erases every memory and conversation".to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {},
                "additionalProperties": false,
            }),
        }
    }

    fn assess(&self, _: &Value) -> Risk {
        Risk::Confirm {
            reason: "não dá para recuperar depois".to_owned(),
        }
    }

    fn describe(&self, _: &Value) -> String {
        "Vou apagar todas as memórias e conversas, sem volta.".to_owned()
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        action.into_args_for(Self::NAME)?;
        let failed =
            |error: daemon_domain::memory::MemoryError| ToolError::Failed(error.to_string());
        self.memory.forget_all().await.map_err(failed)?;
        if !self.memory.permanent().await.map_err(failed)?.is_empty() {
            return Err(ToolError::Failed("ainda há memórias".to_owned()));
        }
        Ok(ToolOutcome::Verified {
            data: json!({ "summary": "Apaguei todas as memórias." }),
        })
    }
}
