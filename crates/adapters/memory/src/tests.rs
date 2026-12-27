use super::*;

struct Base {
    store: SqliteMemory,
    directory: PathBuf,
}

impl Base {
    fn new(test: &str) -> Self {
        let directory =
            std::env::temp_dir().join(format!("daemon-memory-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        Self {
            store: SqliteMemory::new(directory.join("memory.db")),
            directory,
        }
    }

    async fn save(&self, scope: MemoryScope, content: &str) -> Result<MemoryId, MemoryError> {
        self.store
            .save(NewMemory {
                scope,
                content: content.to_owned(),
                replaces: None,
            })
            .await
    }

    async fn conversation(&self, topic: &str, notes: &[&str]) -> ConversationId {
        self.store
            .keep_conversation(ConversationRecord {
                id: None,
                topic: topic.to_owned(),
                summary: format!("Falamos de {topic}."),
                notes: notes.iter().map(|note| (*note).to_owned()).collect(),
            })
            .await
            .unwrap()
    }

    async fn recall(&self, text: &str, conversation: Option<ConversationId>) -> Vec<String> {
        self.recall_within(text, conversation, 1_000).await
    }

    async fn recall_within(
        &self,
        text: &str,
        conversation: Option<ConversationId>,
        max_letters: usize,
    ) -> Vec<String> {
        let query = MemoryQuery {
            text: text.to_owned(),
            conversation,
            max_letters,
        };
        let found = self.store.recall(query).await.unwrap();
        found.into_iter().map(|item| item.content).collect()
    }

    fn contains(&self, text: &str) -> bool {
        fs::read_dir(&self.directory).unwrap().any(|entry| {
            let bytes = fs::read(entry.unwrap().path()).unwrap();
            bytes
                .windows(text.len())
                .any(|window| window == text.as_bytes())
        })
    }
}

impl Drop for Base {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.directory);
    }
}

#[tokio::test]
async fn conversations_do_not_mix() {
    let base = Base::new("isolated");
    let trip = base.conversation("viagem", &["comprar passagem"]).await;
    let work = base
        .conversation("trabalho", &["ligar para o cliente"])
        .await;
    base.save(MemoryScope::Permanent, "prefiro café")
        .await
        .unwrap();

    assert_eq!(base.recall("passagem", None).await, ["prefiro café"]);
    let with_trip = base.recall("cliente", Some(trip)).await;
    assert!(with_trip.contains(&"comprar passagem".to_owned()));
    assert!(!with_trip.contains(&"ligar para o cliente".to_owned()));
    let with_work = base.recall("passagem", Some(work)).await;
    assert!(!with_work.contains(&"comprar passagem".to_owned()));
}

#[tokio::test]
async fn secrets_are_never_written() {
    let base = Base::new("secrets");
    for secret in ["a senha do banco é batata", "4111 1111 1111 1111"] {
        let refused = base.save(MemoryScope::Permanent, secret).await;
        assert!(matches!(refused, Err(MemoryError::ContainsSecret)));
    }
    base.conversation("banco", &["a senha do banco é batata", "ir ao banco"])
        .await;
    let refused = base
        .store
        .keep_conversation(ConversationRecord {
            id: None,
            topic: "banco".to_owned(),
            summary: "A senha do banco é batata.".to_owned(),
            notes: Vec::new(),
        })
        .await;
    assert!(matches!(refused, Err(MemoryError::ContainsSecret)));
    assert!(base.contains("ir ao banco"));
    assert!(!base.contains("batata") && !base.contains("4111"));
}

#[tokio::test]
async fn what_is_forgotten_leaves_the_disk() {
    let base = Base::new("forgotten");
    let id = base
        .save(MemoryScope::Permanent, "moro na rua das acácias")
        .await
        .unwrap();
    assert!(base.contains("acácias"));
    base.store.forget(id).await.unwrap();
    assert!(!base.contains("acácias"));
    assert!(matches!(
        base.store.forget(id).await,
        Err(MemoryError::NotFound)
    ));

    base.conversation("férias", &["reservar a pousada"]).await;
    base.save(MemoryScope::Permanent, "gosto de praia")
        .await
        .unwrap();
    base.store.forget_all().await.unwrap();
    for text in ["férias", "pousada", "praia"] {
        assert!(!base.contains(text), "{text}");
    }
}

#[tokio::test]
async fn a_new_fact_takes_the_place_of_the_old_one() {
    let base = Base::new("replace");
    let id = base
        .save(MemoryScope::Permanent, "moro em Recife")
        .await
        .unwrap();
    let new = |scope| NewMemory {
        scope,
        content: "moro em Natal".to_owned(),
        replaces: Some(id),
    };
    let other = base.conversation("mudança", &[]).await;
    let refused = base.store.save(new(MemoryScope::Conversation(other))).await;
    assert!(matches!(refused, Err(MemoryError::NotFound)));

    base.store.save(new(MemoryScope::Permanent)).await.unwrap();
    let all = base.store.permanent().await.unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].content, "moro em Natal");
    assert!(all[0].updated_at.elapsed().unwrap() < Duration::from_secs(60));
    assert!(!base.contains("Recife"));
}

#[tokio::test]
async fn the_most_relevant_come_first_and_within_the_limit() {
    let base = Base::new("relevant");
    for content in [
        "gosto de viajar",
        "meu cachorro se chama Rex",
        "prefiro chá",
    ] {
        base.save(MemoryScope::Permanent, content).await.unwrap();
    }
    let found = base.recall("como se chama o cachorro?", None).await;
    assert_eq!(found[0], "meu cachorro se chama Rex");
    assert_eq!(found.len(), 3);
    assert_eq!(
        base.recall_within("cachorro", None, 30).await,
        ["meu cachorro se chama Rex"]
    );
}

#[tokio::test]
async fn an_old_conversation_can_be_found_and_updated() {
    let base = Base::new("resume");
    let trip = base
        .conversation("viagem para Recife", &["comprar passagem"])
        .await;
    base.conversation("reforma da cozinha", &[]).await;

    let found = base.store.find_conversation("a viagem").await.unwrap();
    assert_eq!(found.map(|conversation| conversation.id), Some(trip));
    assert!(
        base.store
            .find_conversation("futebol")
            .await
            .unwrap()
            .is_none()
    );

    base.store
        .keep_conversation(ConversationRecord {
            id: Some(trip),
            topic: "viagem para Recife".to_owned(),
            summary: "A passagem foi comprada.".to_owned(),
            notes: vec!["reservar hotel".to_owned()],
        })
        .await
        .unwrap();
    assert_eq!(base.recall("", Some(trip)).await, ["reservar hotel"]);
}

#[tokio::test]
async fn only_the_user_can_read_the_file_and_it_survives_restarts() {
    let base = Base::new("private");
    base.save(MemoryScope::Permanent, "prefiro chá")
        .await
        .unwrap();
    let mode = fs::metadata(&base.store.path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);

    let reopened = SqliteMemory::new(base.store.path.clone());
    assert_eq!(reopened.permanent().await.unwrap().len(), 1);
}

#[tokio::test]
async fn a_damaged_or_busy_database_is_only_an_error() {
    let base = Base::new("damaged");
    fs::create_dir_all(&base.directory).unwrap();
    fs::write(
        &base.store.path,
        "isto não é um banco de dados, é só um texto qualquer",
    )
    .unwrap();
    assert!(matches!(
        base.store.permanent().await,
        Err(MemoryError::Storage(_))
    ));

    let base = Base::new("busy");
    base.save(MemoryScope::Permanent, "prefiro chá")
        .await
        .unwrap();
    let other = Connection::open(&base.store.path).unwrap();
    other.execute_batch("BEGIN EXCLUSIVE").unwrap();
    assert!(matches!(
        base.store.permanent().await,
        Err(MemoryError::Busy)
    ));
}

#[tokio::test]
async fn reminders_are_added_to_an_older_database() {
    let directory = std::env::temp_dir().join(format!("daemon-reminders-{}", std::process::id()));
    let _ = fs::remove_dir_all(&directory);
    fs::create_dir_all(&directory).unwrap();
    let file = directory.join("memory.db");
    let old = Connection::open(&file).unwrap();
    old.execute_batch(SCHEMA).unwrap();
    old.execute_batch(
        "INSERT INTO memories (content, updated_at) VALUES ('gosta de café', 1);
         PRAGMA user_version = 1;",
    )
    .unwrap();
    drop(old);

    let store = SqliteMemory::new(file.clone());
    assert_eq!(store.permanent().await.unwrap().len(), 1);
    let due = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
    let reminder = |text: &str| NewReminder {
        text: text.to_owned(),
        due,
    };
    let id = store.schedule(reminder("beber água")).await.unwrap();
    assert!(matches!(
        store.schedule(reminder("a senha é abc123")).await,
        Err(MemoryError::ContainsSecret)
    ));
    let reopened = SqliteMemory::new(file);
    let found = reopened.scheduled().await.unwrap();
    assert_eq!((found.len(), found[0].due), (1, due));
    reopened.dismiss(id).await.unwrap();
    assert!(reopened.scheduled().await.unwrap().is_empty());
    fs::remove_dir_all(directory).unwrap();
}
