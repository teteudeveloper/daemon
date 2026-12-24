use std::time::SystemTime;

use async_trait::async_trait;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ConversationId(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct MemoryId(pub i64);

/// Where a memory belongs. Conversations never see each other's memories.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MemoryScope {
    Conversation(ConversationId),
    Permanent,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryQuery {
    pub text: String,
    /// Permanent memories are always searched; only this conversation joins them.
    pub conversation: Option<ConversationId>,
    pub max_tokens: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewMemory {
    pub scope: MemoryScope,
    pub content: String,
    /// The older memory this one contradicts and takes the place of.
    pub replaces: Option<MemoryId>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MemoryItem {
    pub id: MemoryId,
    pub scope: MemoryScope,
    pub content: String,
    pub updated_at: SystemTime,
}

#[derive(Debug, thiserror::Error)]
pub enum MemoryError {
    #[error("o conteúdo parece ter um segredo e não foi salvo")]
    ContainsSecret,
    #[error("a memória não existe")]
    NotFound,
    #[error("o banco de memória está ocupado")]
    Busy,
    #[error("falha no banco de memória: {0}")]
    Storage(String),
}

#[async_trait]
pub trait MemoryStore: Send + Sync {
    async fn recall(&self, query: MemoryQuery) -> Result<Vec<MemoryItem>, MemoryError>;
    async fn save(&self, item: NewMemory) -> Result<MemoryId, MemoryError>;
    async fn forget(&self, id: MemoryId) -> Result<(), MemoryError>;
}
