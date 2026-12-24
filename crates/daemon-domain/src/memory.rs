use std::{fmt, time::SystemTime};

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

#[derive(Clone, PartialEq, Eq)]
pub struct MemoryQuery {
    pub text: String,
    /// Permanent memories are always searched; only this conversation joins them.
    pub conversation: Option<ConversationId>,
    pub max_letters: usize,
}

#[derive(Clone, PartialEq, Eq)]
pub struct NewMemory {
    pub scope: MemoryScope,
    pub content: String,
    /// The older memory this one contradicts and takes the place of.
    pub replaces: Option<MemoryId>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct MemoryItem {
    pub id: MemoryId,
    pub scope: MemoryScope,
    pub content: String,
    pub updated_at: SystemTime,
}

/// What is left of a conversation after it ends.
#[derive(Clone, PartialEq, Eq)]
pub struct Conversation {
    pub id: ConversationId,
    pub topic: String,
    pub summary: String,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ConversationRecord {
    /// Set when an older conversation was continued.
    pub id: Option<ConversationId>,
    pub topic: String,
    pub summary: String,
    /// Decisions and pending matters.
    pub notes: Vec<String>,
}

/// What people say is private, so it never shows up in logs.
macro_rules! private {
    ($($name:ident),*) => {$(
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.debug_struct(stringify!($name)).finish_non_exhaustive()
            }
        }
    )*};
}
private!(
    MemoryQuery,
    NewMemory,
    MemoryItem,
    Conversation,
    ConversationRecord
);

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

/// Implementations must refuse secrets, whoever asks to save them.
#[async_trait]
pub trait MemoryStore: Send + Sync {
    /// The memories that matter for a request, from the most to the least useful.
    async fn recall(&self, query: MemoryQuery) -> Result<Vec<MemoryItem>, MemoryError>;

    /// Every permanent memory, starting with the most recent.
    async fn permanent(&self) -> Result<Vec<MemoryItem>, MemoryError>;

    async fn save(&self, item: NewMemory) -> Result<MemoryId, MemoryError>;

    async fn forget(&self, id: MemoryId) -> Result<(), MemoryError>;

    /// Erases memories and conversations. Nothing can be recovered.
    async fn forget_all(&self) -> Result<(), MemoryError>;

    async fn keep_conversation(
        &self,
        record: ConversationRecord,
    ) -> Result<ConversationId, MemoryError>;

    async fn find_conversation(&self, about: &str) -> Result<Option<Conversation>, MemoryError>;
}
