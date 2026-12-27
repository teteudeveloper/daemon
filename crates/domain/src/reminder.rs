use std::{fmt, time::SystemTime};

use async_trait::async_trait;

use crate::memory::MemoryError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ReminderId(pub i64);

#[derive(Clone, PartialEq, Eq)]
pub struct NewReminder {
    pub text: String,
    pub due: SystemTime,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Reminder {
    pub id: ReminderId,
    pub text: String,
    pub due: SystemTime,
}

impl fmt::Debug for NewReminder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("NewReminder").finish_non_exhaustive()
    }
}

impl fmt::Debug for Reminder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Reminder")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

#[async_trait]
pub trait ReminderStore: Send + Sync {
    async fn schedule(&self, reminder: NewReminder) -> Result<ReminderId, MemoryError>;

    async fn scheduled(&self) -> Result<Vec<Reminder>, MemoryError>;

    async fn dismiss(&self, id: ReminderId) -> Result<(), MemoryError>;
}

pub trait Notifier: Send + Sync {
    fn notify(&self, text: &str);
}
