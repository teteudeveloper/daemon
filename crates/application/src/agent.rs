//! Leads the model from a request to an answer. It decides which tool calls are
//! acceptable, but whoever uses it is the one to run them.

mod claims;
pub mod history;
pub mod prompt;
pub mod remember;
mod schema;
mod sentences;

use std::{collections::VecDeque, sync::Arc};

use daemon_domain::{
    action::ToolSpec,
    memory::{MemoryId, MemoryItem},
    model::{ChatMessage, LanguageModel, ModelError, ModelEvent, ModelRequest, ToolCall},
};
use futures_util::StreamExt;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use self::{remember::Keepsake, sentences::Sentences};

/// The model may correct invalid arguments this many times.
const CORRECTIONS: u32 = 1;
/// Told to the model when it hides that something went wrong.
const FAILURE_NOTICE: &str = "(Aviso do sistema: uma das ferramentas falhou, e isso ainda não foi \
                              dito. Diga em uma frase o que não deu certo.)";
/// Told to the model when it speaks of an action it did not take.
const NOTICE: &str = "(Aviso do sistema: nada foi feito ainda, porque nenhuma ferramenta foi \
                      chamada para isso. Chame agora a ferramenta que falta. Se nenhuma serve, \
                      diga que não consegue fazer.)";

pub struct Agent {
    model: Arc<dyn LanguageModel>,
    tools: Vec<ToolSpec>,
    max_calls: u64,
}

impl std::fmt::Debug for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Agent")
            .field("tools", &self.tools.len())
            .field("max_calls", &self.max_calls)
            .finish_non_exhaustive()
    }
}

/// One request, from what was asked to the final answer.
#[derive(Debug)]
pub struct Turn {
    messages: Vec<ChatMessage>,
    calls: VecDeque<ToolCall>,
    called: u64,
    mistakes: u32,
    /// Tools that did what they were asked to.
    performed: Vec<String>,
    /// Tools whose last call went wrong.
    failing: Vec<String>,
    ordered: bool,
    /// The model must be told that it did nothing. It happens only once.
    notice: bool,
    notified: bool,
    /// The model has read what strangers wrote.
    exposed: bool,
}

/// Tools that bring what strangers wrote.
const ONLINE: &[&str] = &["web_search", "weather"];

impl Turn {
    pub fn new(request: &str) -> Self {
        Self {
            messages: vec![ChatMessage::User(request.to_owned())],
            calls: VecDeque::new(),
            called: 0,
            mistakes: 0,
            performed: Vec::new(),
            failing: Vec::new(),
            ordered: claims::is_order(request),
            notice: false,
            notified: false,
            exposed: false,
        }
    }

    /// What the user asked.
    pub fn request(&self) -> &str {
        match self.messages.first() {
            Some(ChatMessage::User(request)) => request,
            _ => "",
        }
    }

    /// Nothing was done about it yet.
    pub fn is_untouched(&self) -> bool {
        self.messages.len() == 1 && self.calls.is_empty()
    }

    /// A request that fixed rules already translated into a call.
    pub fn with_call(request: &str, call: ToolCall) -> Self {
        let mut turn = Self::new(request);
        turn.messages.push(ChatMessage::Assistant {
            text: String::new(),
            tool_calls: vec![call],
        });
        turn
    }

    pub fn succeeded(&mut self, tool: &str, data: Value) {
        self.failing.retain(|name| name != tool);
        self.performed.push(tool.to_owned());
        self.result(tool, data);
    }

    pub fn failed(&mut self, tool: &str, reason: &str) {
        self.failing.push(tool.to_owned());
        self.result(tool, json!({ "error": reason }));
    }

    fn result(&mut self, tool: &str, data: Value) {
        self.messages.push(ChatMessage::ToolResult {
            tool: tool.to_owned(),
            data,
        });
    }

    /// The whole exchange, with the last thing that was said.
    pub fn close(mut self, said: &str) -> Vec<ChatMessage> {
        if !said.is_empty() {
            self.messages.push(answer(said));
        }
        self.into_messages()
    }

    /// Pages are long and not to be trusted, so only the answer is remembered.
    pub fn into_messages(mut self) -> Vec<ChatMessage> {
        for message in &mut self.messages {
            if let ChatMessage::ToolResult { tool, data } = message
                && ONLINE.contains(&tool.as_str())
            {
                *data = json!({ "note": "already used in the answer" });
            }
        }
        self.messages
    }
}

fn answer(text: &str) -> ChatMessage {
    ChatMessage::Assistant {
        text: text.to_owned(),
        tool_calls: Vec::new(),
    }
}

#[derive(Debug, PartialEq)]
pub enum Step {
    /// A valid call. Report its result to the turn before going on.
    Call(ToolCall),
    /// There is nothing to run: the model has to continue.
    Think,
    /// The model insists on calls that make no sense.
    Confused,
    TooManyCalls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// The answer is complete.
    Answered,
    /// There is more to do, starting with [`Agent::next`].
    Continue,
    /// It only claims to have done something, even after being told.
    Unfounded,
}

impl Agent {
    pub fn new(model: Arc<dyn LanguageModel>, tools: Vec<ToolSpec>, max_calls: u64) -> Self {
        Self {
            model,
            tools,
            max_calls,
        }
    }

    pub fn offers(&self, tool: &str) -> bool {
        self.tools.iter().any(|spec| spec.name == tool)
    }

    pub async fn prepare(&self, system: String) -> Result<(), ModelError> {
        self.model
            .prepare(self.request(vec![ChatMessage::System(system)]))
            .await
    }

    fn request(&self, messages: Vec<ChatMessage>) -> ModelRequest {
        ModelRequest {
            messages,
            tools: self.tools.clone(),
            thinking: false,
            format: None,
        }
    }

    /// Asks for an answer in JSON, without tools.
    async fn structured(
        &self,
        instructions: &str,
        text: String,
        format: Value,
    ) -> Result<Value, ModelError> {
        let request = ModelRequest {
            messages: vec![
                ChatMessage::System(instructions.to_owned()),
                ChatMessage::User(text),
            ],
            tools: Vec::new(),
            thinking: false,
            format: Some(format),
        };
        let mut stream = self.model.stream(request).await?;
        let mut answer = String::new();
        while let Some(event) = stream.next().await {
            match event {
                ModelEvent::TextDelta(piece) => answer.push_str(&piece),
                ModelEvent::ToolCall(_) => {}
                ModelEvent::Finished => break,
                ModelEvent::Failed(reason) => return Err(ModelError::InvalidResponse(reason)),
            }
        }
        // The details of the error could quote the answer, which is private.
        serde_json::from_str(&answer)
            .map_err(|_| ModelError::InvalidResponse("JSON inválido".to_owned()))
    }

    /// What is worth keeping of a conversation that ended. `before` is the
    /// summary of an older conversation that this one continued.
    pub async fn summarize(
        &self,
        messages: &[ChatMessage],
        before: Option<&str>,
    ) -> Result<Option<Keepsake>, ModelError> {
        if !remember::is_worth_reading(messages) {
            return Ok(None);
        }
        let before = before.map_or_else(String::new, |summary| {
            format!("Resumo do que já tinha sido conversado: {summary}\n\n")
        });
        let text = format!("{before}Conversa:\n{}", remember::transcript(messages));
        let proposal = self
            .structured(remember::SUMMARY_PROMPT, text, remember::summary_schema())
            .await?;
        Ok(remember::validate(proposal, messages))
    }

    /// The memory that a new fact makes outdated, if any.
    pub async fn outdated(
        &self,
        fact: &str,
        known: &[MemoryItem],
    ) -> Result<Option<MemoryId>, ModelError> {
        let candidates = remember::candidates(fact, known);
        if candidates.is_empty() {
            return Ok(None);
        }
        let list: Vec<String> = candidates
            .iter()
            .enumerate()
            .map(|(index, item)| format!("{}. {}", index + 1, item.content))
            .collect();
        let text = format!("Fatos antigos:\n{}\n\nFato novo: {fact}", list.join("\n"));
        let answer = self
            .structured(remember::REPLACE_PROMPT, text, remember::replace_schema())
            .await?;
        Ok(remember::chosen(&answer, &candidates))
    }

    /// Takes the next call the model asked for, if it is acceptable.
    pub fn next(&self, turn: &mut Turn) -> Step {
        while let Some(call) = turn.calls.pop_front() {
            turn.called += 1;
            if turn.called > self.max_calls {
                return Step::TooManyCalls;
            }
            let problem = match self.tools.iter().find(|spec| spec.name == call.tool) {
                // A page could ask for anything. Only the user's own order counts,
                // and nothing goes back to the internet.
                Some(_)
                    if turn.exposed && (!turn.ordered || ONLINE.contains(&call.tool.as_str())) =>
                {
                    Some("not available now: answer with the results you have".to_owned())
                }
                Some(spec) => schema::check(&spec.parameters, &call.args).err(),
                None => Some("this tool does not exist".to_owned()),
            };
            let Some(problem) = problem else {
                return Step::Call(call);
            };
            turn.failed(&call.tool, &problem);
            turn.mistakes += 1;
            if turn.mistakes > CORRECTIONS {
                return Step::Confused;
            }
        }
        Step::Think
    }

    /// Lets the model speak or ask for tools. Sentences go out one by one, and
    /// those about an action that did not happen are held back.
    pub async fn think(
        &self,
        system: String,
        history: Vec<ChatMessage>,
        turn: &mut Turn,
        speak: mpsc::Sender<String>,
    ) -> Result<Progress, ModelError> {
        turn.exposed = turn
            .messages
            .iter()
            .any(|message| matches!(message, ChatMessage::ToolResult { tool, .. } if ONLINE.contains(&tool.as_str())));
        let mut messages = vec![ChatMessage::System(system)];
        messages.extend(history);
        messages.extend(turn.messages.iter().cloned());
        if std::mem::take(&mut turn.notice) {
            let notice = if turn.failing.is_empty() {
                NOTICE
            } else {
                FAILURE_NOTICE
            };
            messages.push(ChatMessage::User(notice.to_owned()));
        }
        let mut stream = self.model.stream(self.request(messages)).await?;

        let mut sentences = Sentences::default();
        let mut said = Vec::new();
        let mut calls = Vec::new();
        let mut unfounded = false;
        // An answer that may hide a failure is only spoken after it is complete.
        let mut hides_failure = !turn.failing.is_empty();
        let mut failure = None;
        loop {
            let (complete, ended) = match stream.next().await {
                Some(ModelEvent::TextDelta(piece)) => (sentences.push(&piece), false),
                Some(ModelEvent::ToolCall(call)) => {
                    calls.push(call);
                    continue;
                }
                Some(ModelEvent::Finished) => (sentences.finish().into_iter().collect(), true),
                Some(ModelEvent::Failed(reason)) => {
                    failure = Some(reason);
                    break;
                }
                None => {
                    failure = Some("a resposta acabou antes da hora".to_owned());
                    break;
                }
            };
            for sentence in complete {
                // What follows an unfounded sentence usually depends on it.
                unfounded |= claims::is_unfounded(&sentence, &turn.performed, turn.ordered);
                if unfounded {
                    break;
                }
                said.push(sentence.clone());
                if hides_failure && claims::admits_failure(&sentence) {
                    hides_failure = false;
                    for sentence in &said {
                        let _ = speak.send(sentence.clone()).await;
                    }
                } else if !hides_failure {
                    // If the voice failed, whoever is listening already knows.
                    let _ = speak.send(sentence).await;
                }
            }
            if ended {
                break;
            }
        }
        if let Some(reason) = failure {
            return Err(ModelError::InvalidResponse(reason));
        }
        if hides_failure {
            said.clear();
        }
        if !said.is_empty() || !calls.is_empty() {
            turn.messages.push(ChatMessage::Assistant {
                text: said.join(" "),
                tool_calls: calls.clone(),
            });
        }
        if !calls.is_empty() {
            turn.calls = calls.into();
            return Ok(Progress::Continue);
        }
        if !unfounded && !said.is_empty() {
            return Ok(Progress::Answered);
        }
        if turn.notified {
            return Ok(Progress::Unfounded);
        }
        turn.notice = true;
        turn.notified = true;
        Ok(Progress::Continue)
    }
}

#[cfg(test)]
mod tests;
