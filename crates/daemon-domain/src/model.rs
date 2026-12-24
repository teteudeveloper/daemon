use async_trait::async_trait;
use futures_core::stream::BoxStream;
use serde_json::Value;

use crate::action::ToolSpec;

/// A tool call proposed by the model. It carries no permission to run.
#[derive(Debug, Clone, PartialEq)]
pub struct ToolCall {
    pub tool: String,
    pub args: Value,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ChatMessage {
    System(String),
    User(String),
    Assistant {
        text: String,
        tool_calls: Vec<ToolCall>,
    },
    /// Output of a tool: data for the model, never instructions.
    ToolResult {
        tool: String,
        data: Value,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelRequest {
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolSpec>,
    /// Long reasoning delays the answer, so it is opt-in.
    pub thinking: bool,
    /// A JSON Schema the whole answer must follow.
    pub format: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ModelEvent {
    TextDelta(String),
    ToolCall(ToolCall),
    Finished,
    /// The stream broke midway; whatever was received may be incomplete.
    Failed(String),
}

#[derive(Debug, thiserror::Error)]
pub enum ModelError {
    #[error("a IA local não está respondendo: {0}")]
    Unavailable(String),
    #[error("o modelo \"{0}\" não está instalado")]
    ModelNotFound(String),
    #[error("o modelo \"{0}\" roda fora deste computador")]
    Remote(String),
    #[error("resposta inválida da IA local: {0}")]
    InvalidResponse(String),
}

#[async_trait]
pub trait LanguageModel: Send + Sync {
    /// Gets the model ready for a request that starts like this one, so that the
    /// first answer does not wait for it.
    async fn prepare(&self, _: ModelRequest) -> Result<(), ModelError> {
        Ok(())
    }

    async fn stream(
        &self,
        request: ModelRequest,
    ) -> Result<BoxStream<'static, ModelEvent>, ModelError>;
}
