use async_trait::async_trait;
use futures_core::stream::BoxStream;
use serde_json::Value;

use crate::action::ToolSpec;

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
    ToolResult {
        tool: String,
        data: Value,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct ModelRequest {
    pub messages: Vec<ChatMessage>,
    pub tools: Vec<ToolSpec>,
    pub thinking: bool,
    pub format: Option<Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ModelEvent {
    TextDelta(String),
    ToolCall(ToolCall),
    Finished,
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
    async fn prepare(&self, _: ModelRequest) -> Result<(), ModelError> {
        Ok(())
    }

    async fn stream(
        &self,
        request: ModelRequest,
    ) -> Result<BoxStream<'static, ModelEvent>, ModelError>;
}
