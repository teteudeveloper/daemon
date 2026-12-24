use std::sync::Mutex;

use async_trait::async_trait;
use futures_core::stream::BoxStream;
use futures_util::stream;

use super::*;

/// Gives scripted answers and keeps what it was asked.
#[derive(Default)]
struct Script {
    answers: Mutex<VecDeque<Vec<ModelEvent>>>,
    requests: Mutex<Vec<ModelRequest>>,
}

#[async_trait]
impl LanguageModel for Script {
    async fn stream(
        &self,
        request: ModelRequest,
    ) -> Result<BoxStream<'static, ModelEvent>, ModelError> {
        self.requests.lock().unwrap().push(request);
        let events = self.answers.lock().unwrap().pop_front().unwrap();
        Ok(stream::iter(events).boxed())
    }
}

fn text(text: &str) -> Vec<ModelEvent> {
    vec![ModelEvent::TextDelta(text.to_owned()), ModelEvent::Finished]
}

fn call(tool: &str, args: Value) -> ToolCall {
    ToolCall {
        tool: tool.to_owned(),
        args,
    }
}

fn agent(answers: Vec<Vec<ModelEvent>>) -> (Agent, Arc<Script>) {
    let script = Arc::new(Script {
        answers: Mutex::new(answers.into()),
        ..Script::default()
    });
    let tools = ["find_file", "open_file"].map(|name| ToolSpec {
        name: name.to_owned(),
        description: String::new(),
        parameters: json!({
            "type": "object",
            "properties": { "query": { "type": "string" } },
            "required": ["query"],
        }),
    });
    (Agent::new(script.clone(), tools.into(), 3), script)
}

async fn think(agent: &Agent, turn: &mut Turn) -> (Progress, Vec<String>) {
    let (speak, mut spoken) = mpsc::channel(16);
    let progress = agent
        .think(String::new(), Vec::new(), turn, speak)
        .await
        .unwrap();
    let mut said = Vec::new();
    while let Some(sentence) = spoken.recv().await {
        said.push(sentence);
    }
    (progress, said)
}

#[tokio::test]
async fn an_empty_promise_is_not_spoken_and_gets_corrected() {
    let (agent, script) = agent(vec![
        text("Achei o contrato. Vou abrir para o senhor."),
        vec![
            ModelEvent::ToolCall(call("open_file", json!({ "query": "contrato" }))),
            ModelEvent::Finished,
        ],
        text("Abri o contrato."),
    ]);
    let mut turn = Turn::new("acha o contrato e abre");
    turn.succeeded("find_file", json!({}));

    let (progress, said) = think(&agent, &mut turn).await;
    assert_eq!(progress, Progress::Continue);
    assert_eq!(said, ["Achei o contrato."]);
    assert_eq!(agent.next(&mut turn), Step::Think);

    let (progress, _) = think(&agent, &mut turn).await;
    assert_eq!(progress, Progress::Continue);
    assert!(matches!(agent.next(&mut turn), Step::Call(_)));
    turn.succeeded("open_file", json!({}));

    let (progress, said) = think(&agent, &mut turn).await;
    assert_eq!(
        (progress, said),
        (Progress::Answered, vec!["Abri o contrato.".to_owned()])
    );
    // The notice reaches the model once, and does not stay in the conversation.
    let requests = script.requests.lock().unwrap();
    let notified = |index: usize| {
        requests[index]
            .messages
            .contains(&ChatMessage::User(NOTICE.to_owned()))
    };
    assert!(!notified(0) && notified(1) && !notified(2));
}

#[tokio::test]
async fn a_repeated_empty_promise_is_given_up() {
    let (agent, _) = agent(vec![text("Abri o contrato."), text("Já abri o contrato.")]);
    let mut turn = Turn::new("abre o contrato");
    assert_eq!(
        think(&agent, &mut turn).await,
        (Progress::Continue, Vec::new())
    );
    assert_eq!(
        think(&agent, &mut turn).await,
        (Progress::Unfounded, Vec::new())
    );
}

#[tokio::test]
async fn invalid_calls_can_be_corrected_once() {
    let (agent, _) = agent(Vec::new());
    let mut turn = Turn::new("abre");
    turn.calls.push_back(call("open_file", json!({})));
    assert_eq!(agent.next(&mut turn), Step::Think);
    turn.calls.push_back(call("format_disk", json!({})));
    assert_eq!(agent.next(&mut turn), Step::Confused);
}

#[tokio::test]
async fn calls_are_limited() {
    let (agent, _) = agent(Vec::new());
    let mut turn = Turn::new("acha");
    for _ in 0..4 {
        turn.calls
            .push_back(call("find_file", json!({ "query": "a" })));
    }
    for _ in 0..3 {
        assert!(matches!(agent.next(&mut turn), Step::Call(_)));
    }
    assert_eq!(agent.next(&mut turn), Step::TooManyCalls);
}

#[tokio::test]
async fn a_broken_answer_is_an_error() {
    let (agent, _) = agent(vec![vec![ModelEvent::Failed("caiu".to_owned())]]);
    let (speak, _spoken) = mpsc::channel(1);
    let mut turn = Turn::new("oi");
    let result = agent
        .think(String::new(), Vec::new(), &mut turn, speak)
        .await;
    assert!(result.is_err());
}

#[tokio::test]
async fn a_failure_cannot_be_hidden() {
    let (agent, _) = agent(vec![
        text("O contrato está pronto. Bom trabalho!"),
        text("Achei o contrato. Mas não consegui abrir."),
    ]);
    let mut turn = Turn::new("abre o contrato");
    turn.failed("open_file", "a ação falhou");
    assert_eq!(
        think(&agent, &mut turn).await,
        (Progress::Continue, Vec::new())
    );
    let (progress, said) = think(&agent, &mut turn).await;
    assert_eq!(progress, Progress::Answered);
    assert_eq!(said, ["Achei o contrato.", "Mas não consegui abrir."]);
}
