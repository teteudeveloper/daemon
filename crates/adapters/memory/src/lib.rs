use std::{
    fs, io,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, PoisonError},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use async_trait::async_trait;
use daemon_domain::{
    memory::{
        Conversation, ConversationId, ConversationRecord, MemoryError, MemoryId, MemoryItem,
        MemoryQuery, MemoryScope, MemoryStore, NewMemory,
    },
    reminder::{NewReminder, Reminder, ReminderId, ReminderStore},
    secrets::reveals_secret,
    text::relevance,
};
use rusqlite::{Connection, ErrorCode, Row, Transaction, params};

const BUSY: Duration = Duration::from_secs(2);
const VERSION: i64 = 2;
const SCHEMA: &str = "
    CREATE TABLE conversations (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        topic TEXT NOT NULL,
        summary TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE memories (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        conversation_id INTEGER REFERENCES conversations (id) ON DELETE CASCADE,
        content TEXT NOT NULL,
        updated_at INTEGER NOT NULL
    ) STRICT;
    CREATE INDEX memories_by_conversation ON memories (conversation_id);
";
const REMINDERS: &str = "
    CREATE TABLE reminders (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        content TEXT NOT NULL,
        due_at INTEGER NOT NULL
    ) STRICT;
";

#[derive(Debug, Clone)]
pub struct SqliteMemory {
    path: PathBuf,
    connection: Arc<Mutex<Option<Connection>>>,
}

impl SqliteMemory {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            connection: Arc::default(),
        }
    }

    async fn run<T: Send + 'static>(
        &self,
        task: impl FnOnce(&Transaction<'_>) -> Result<T, MemoryError> + Send + 'static,
    ) -> Result<T, MemoryError> {
        let (path, shared) = (self.path.clone(), Arc::clone(&self.connection));
        tokio::task::spawn_blocking(move || {
            let mut slot = shared.lock().unwrap_or_else(PoisonError::into_inner);
            let connection = match &mut *slot {
                Some(connection) => connection,
                empty => empty.insert(open(&path)?),
            };
            let transaction = connection.transaction().map_err(failed)?;
            let result = task(&transaction)?;
            transaction.commit().map_err(failed)?;
            Ok(result)
        })
        .await
        .map_err(|error| MemoryError::Storage(error.to_string()))?
    }
}

fn open(path: &Path) -> Result<Connection, MemoryError> {
    protect(path).map_err(|error| MemoryError::Storage(error.to_string()))?;
    let mut connection = Connection::open(path).map_err(failed)?;
    connection.busy_timeout(BUSY).map_err(failed)?;
    connection
        .execute_batch(
            "PRAGMA journal_mode = DELETE;
             PRAGMA secure_delete = ON;
             PRAGMA foreign_keys = ON;",
        )
        .map_err(failed)?;
    let version: i64 = connection
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(failed)?;
    match version {
        VERSION => {}
        0 | 1 => {
            let transaction = connection.transaction().map_err(failed)?;
            if version == 0 {
                transaction.execute_batch(SCHEMA).map_err(failed)?;
            }
            transaction.execute_batch(REMINDERS).map_err(failed)?;
            transaction
                .pragma_update(None, "user_version", VERSION)
                .map_err(failed)?;
            transaction.commit().map_err(failed)?;
        }
        other => {
            return Err(MemoryError::Storage(format!("versão {other} desconhecida")));
        }
    }
    Ok(connection)
}

fn protect(path: &Path) -> io::Result<()> {
    if let Some(directory) = path.parent() {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(directory)?;
    }
    fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(path)?
        .set_permissions(fs::Permissions::from_mode(0o600))
}

fn failed(error: rusqlite::Error) -> MemoryError {
    match error.sqlite_error_code() {
        Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked) => MemoryError::Busy,
        _ => MemoryError::Storage(error.to_string()),
    }
}

fn now() -> i64 {
    millis(SystemTime::now())
}

fn millis(time: SystemTime) -> i64 {
    time.duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|elapsed| i64::try_from(elapsed.as_millis()).ok())
        .unwrap_or_default()
}

fn item(row: &Row<'_>) -> rusqlite::Result<MemoryItem> {
    let conversation: Option<i64> = row.get(1)?;
    let millis: i64 = row.get(3)?;
    Ok(MemoryItem {
        id: MemoryId(row.get(0)?),
        scope: conversation.map_or(MemoryScope::Permanent, |id| {
            MemoryScope::Conversation(ConversationId(id))
        }),
        content: row.get(2)?,
        updated_at: UNIX_EPOCH + Duration::from_millis(millis.unsigned_abs()),
    })
}

fn memories(
    database: &Transaction<'_>,
    conversation: Option<ConversationId>,
) -> Result<Vec<MemoryItem>, MemoryError> {
    let mut statement = database
        .prepare(
            "SELECT id, conversation_id, content, updated_at FROM memories
             WHERE conversation_id IS NULL OR conversation_id = ?1
             ORDER BY updated_at DESC, id DESC",
        )
        .map_err(failed)?;
    let rows = statement
        .query_map([conversation.map(|id| id.0)], item)
        .map_err(failed)?;
    rows.collect::<Result<_, _>>().map_err(failed)
}

fn clean(content: &str) -> Result<String, MemoryError> {
    if reveals_secret(content) {
        return Err(MemoryError::ContainsSecret);
    }
    Ok(content.trim().to_owned())
}

#[async_trait]
impl ReminderStore for SqliteMemory {
    async fn schedule(&self, reminder: NewReminder) -> Result<ReminderId, MemoryError> {
        let content = clean(&reminder.text)?;
        let due = millis(reminder.due);
        self.run(move |database| {
            database
                .execute(
                    "INSERT INTO reminders (content, due_at) VALUES (?1, ?2)",
                    params![content, due],
                )
                .map_err(failed)?;
            Ok(ReminderId(database.last_insert_rowid()))
        })
        .await
    }

    async fn scheduled(&self) -> Result<Vec<Reminder>, MemoryError> {
        self.run(|database| {
            let mut statement = database
                .prepare("SELECT id, content, due_at FROM reminders ORDER BY id")
                .map_err(failed)?;
            let rows = statement
                .query_map([], |row| {
                    let due: i64 = row.get(2)?;
                    Ok(Reminder {
                        id: ReminderId(row.get(0)?),
                        text: row.get(1)?,
                        due: UNIX_EPOCH + Duration::from_millis(due.unsigned_abs()),
                    })
                })
                .map_err(failed)?;
            rows.collect::<Result<_, _>>().map_err(failed)
        })
        .await
    }

    async fn dismiss(&self, id: ReminderId) -> Result<(), MemoryError> {
        self.run(move |database| {
            match database
                .execute("DELETE FROM reminders WHERE id = ?1", [id.0])
                .map_err(failed)?
            {
                0 => Err(MemoryError::NotFound),
                _ => Ok(()),
            }
        })
        .await
    }
}

#[async_trait]
impl MemoryStore for SqliteMemory {
    async fn recall(&self, query: MemoryQuery) -> Result<Vec<MemoryItem>, MemoryError> {
        self.run(move |database| {
            let mut found = memories(database, query.conversation)?;
            found.sort_by(|a, b| {
                relevance(&query.text, &b.content).total_cmp(&relevance(&query.text, &a.content))
            });
            let mut left = query.max_letters;
            found.retain(|item| {
                let fits = item.content.len() <= left;
                left -= if fits { item.content.len() } else { 0 };
                fits
            });
            Ok(found)
        })
        .await
    }

    async fn permanent(&self) -> Result<Vec<MemoryItem>, MemoryError> {
        self.run(|database| memories(database, None)).await
    }

    async fn save(&self, item: NewMemory) -> Result<MemoryId, MemoryError> {
        let content = clean(&item.content)?;
        self.run(move |database| {
            let conversation = match item.scope {
                MemoryScope::Permanent => None,
                MemoryScope::Conversation(id) => Some(id.0),
            };
            if let Some(old) = item.replaces {
                let changed = database
                    .execute(
                        "UPDATE memories SET content = ?1, updated_at = ?2
                         WHERE id = ?3 AND conversation_id IS ?4",
                        params![content, now(), old.0, conversation],
                    )
                    .map_err(failed)?;
                return if changed == 1 {
                    Ok(old)
                } else {
                    Err(MemoryError::NotFound)
                };
            }
            database
                .execute(
                    "INSERT INTO memories (conversation_id, content, updated_at)
                     VALUES (?1, ?2, ?3)",
                    params![conversation, content, now()],
                )
                .map_err(failed)?;
            Ok(MemoryId(database.last_insert_rowid()))
        })
        .await
    }

    async fn forget(&self, id: MemoryId) -> Result<(), MemoryError> {
        self.run(move |database| {
            match database
                .execute("DELETE FROM memories WHERE id = ?1", [id.0])
                .map_err(failed)?
            {
                0 => Err(MemoryError::NotFound),
                _ => Ok(()),
            }
        })
        .await
    }

    async fn forget_all(&self) -> Result<(), MemoryError> {
        self.run(|database| {
            database
                .execute_batch("DELETE FROM memories; DELETE FROM conversations;")
                .map_err(failed)
        })
        .await
    }

    async fn keep_conversation(
        &self,
        record: ConversationRecord,
    ) -> Result<ConversationId, MemoryError> {
        let (topic, summary) = (clean(&record.topic)?, clean(&record.summary)?);
        let notes: Vec<String> = record
            .notes
            .iter()
            .filter_map(|note| clean(note).ok())
            .collect();
        self.run(move |database| {
            let updated = match record.id {
                Some(id) => database
                    .execute(
                        "UPDATE conversations SET topic = ?1, summary = ?2, updated_at = ?3
                         WHERE id = ?4",
                        params![topic, summary, now(), id.0],
                    )
                    .map_err(failed)?,
                None => 0,
            };
            let id = match record.id {
                Some(id) if updated == 1 => id,
                _ => {
                    database
                        .execute(
                            "INSERT INTO conversations (topic, summary, updated_at)
                             VALUES (?1, ?2, ?3)",
                            params![topic, summary, now()],
                        )
                        .map_err(failed)?;
                    ConversationId(database.last_insert_rowid())
                }
            };
            database
                .execute("DELETE FROM memories WHERE conversation_id = ?1", [id.0])
                .map_err(failed)?;
            for note in notes {
                database
                    .execute(
                        "INSERT INTO memories (conversation_id, content, updated_at)
                         VALUES (?1, ?2, ?3)",
                        params![id.0, note, now()],
                    )
                    .map_err(failed)?;
            }
            Ok(id)
        })
        .await
    }

    async fn find_conversation(&self, about: &str) -> Result<Option<Conversation>, MemoryError> {
        const ENOUGH: f64 = 0.5;
        let about = about.to_owned();
        self.run(move |database| {
            let mut statement = database
                .prepare(
                    "SELECT id, topic, summary FROM conversations
                     ORDER BY updated_at DESC, id DESC",
                )
                .map_err(failed)?;
            let rows = statement
                .query_map([], |row| {
                    Ok(Conversation {
                        id: ConversationId(row.get(0)?),
                        topic: row.get(1)?,
                        summary: row.get(2)?,
                    })
                })
                .map_err(failed)?;
            let all: Vec<Conversation> = rows.collect::<Result<_, _>>().map_err(failed)?;
            let mut best: Option<(f64, Conversation)> = None;
            for conversation in all {
                let score = relevance(&about, &conversation.topic)
                    .max(relevance(&about, &conversation.summary) * 0.9);
                if score >= ENOUGH && best.as_ref().is_none_or(|(other, _)| score > *other) {
                    best = Some((score, conversation));
                }
            }
            Ok(best.map(|(_, conversation)| conversation))
        })
        .await
    }
}

#[cfg(test)]
mod tests;
