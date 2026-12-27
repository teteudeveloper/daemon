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

const CORRECTIONS: u32 = 1;
const REPEATED: &str = "this exact call already failed: do not repeat it. Use another tool, or say \
                        what went wrong";
const FAILURE_NOTICE: &str = "(Aviso do sistema: uma das ferramentas falhou, e isso ainda não foi \
                              dito. Diga em uma frase o que não deu certo.)";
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

#[derive(Debug)]
pub struct Turn {
    messages: Vec<ChatMessage>,
    calls: VecDeque<ToolCall>,
    called: u64,
    mistakes: u32,
    performed: Vec<String>,
    failing: Vec<String>,
    ordered: bool,
    notice: bool,
    notified: bool,
    exposed: bool,
    foreign: bool,
    current: Option<ToolCall>,
    failed: Vec<ToolCall>,
}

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
            foreign: false,
            current: None,
            failed: Vec::new(),
        }
    }

    pub fn understood_as(mut self, request: &str, foreign: bool) -> Self {
        self.ordered = claims::is_order(request);
        self.foreign = foreign;
        self
    }

    pub fn request(&self) -> &str {
        match self.messages.first() {
            Some(ChatMessage::User(request)) => request,
            _ => "",
        }
    }

    pub fn is_untouched(&self) -> bool {
        self.messages.len() == 1 && self.calls.is_empty()
    }

    pub fn with_call(request: &str, call: ToolCall) -> Self {
        let mut turn = Self::new(request);
        turn.messages.push(ChatMessage::Assistant {
            text: String::new(),
            tool_calls: vec![call.clone()],
        });
        turn.current = Some(call);
        turn
    }

    pub fn succeeded(&mut self, tool: &str, data: Value) {
        self.failing.retain(|name| name != tool);
        self.performed.push(tool.to_owned());
        self.result(tool, data);
    }

    pub fn failed(&mut self, tool: &str, reason: &str) {
        self.failing.push(tool.to_owned());
        self.failed
            .extend(self.current.take().filter(|call| call.tool == tool));
        self.result(tool, json!({ "error": reason }));
    }

    fn result(&mut self, tool: &str, data: Value) {
        self.messages.push(ChatMessage::ToolResult {
            tool: tool.to_owned(),
            data,
        });
    }

    pub fn close(mut self, said: &str) -> Vec<ChatMessage> {
        if !said.is_empty() {
            self.messages.push(answer(said));
        }
        self.into_messages()
    }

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
    Call(ToolCall),
    Think,
    Confused,
    TooManyCalls,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    Answered,
    Continue,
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

    pub(crate) async fn structured(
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
        serde_json::from_str(&answer)
            .map_err(|_| ModelError::InvalidResponse("JSON inválido".to_owned()))
    }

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

    pub fn next(&self, turn: &mut Turn) -> Step {
        while let Some(call) = turn.calls.pop_front() {
            turn.called += 1;
            if turn.called > self.max_calls {
                return Step::TooManyCalls;
            }
            if turn.failed.contains(&call) {
                turn.failed(&call.tool, REPEATED);
                turn.mistakes += 1;
                if turn.mistakes > CORRECTIONS {
                    return Step::Confused;
                }
                continue;
            }
            let problem = match self.tools.iter().find(|spec| spec.name == call.tool) {
                Some(_)
                    if turn.exposed && (!turn.ordered || ONLINE.contains(&call.tool.as_str())) =>
                {
                    Some("not available now: answer with the results you have".to_owned())
                }
                Some(spec) => schema::check(&spec.parameters, &call.args).err(),
                None => Some("this tool does not exist".to_owned()),
            };
            let Some(problem) = problem else {
                turn.current = Some(call.clone());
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

    pub async fn think(
        &self,
        system: String,
        history: Vec<ChatMessage>,
        turn: &mut Turn,
        reminder: Option<&str>,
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
        messages.extend(reminder.map(|text| ChatMessage::System(text.to_owned())));
        let mut stream = self.model.stream(self.request(messages)).await?;

        let mut sentences = Sentences::default();
        let mut said = Vec::new();
        let mut calls = Vec::new();
        let mut unfounded = false;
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
                unfounded |= claims::is_unfounded(&sentence, &turn.performed, turn.ordered)
                    || (turn.foreign
                        && turn.ordered
                        && turn.performed.is_empty()
                        && claims::pretends_abroad(&sentence));
                if unfounded {
                    break;
                }
                said.push(sentence.clone());
                if hides_failure
                    && (claims::admits_failure(&sentence)
                        || (turn.foreign && claims::admits_failure_abroad(&sentence)))
                {
                    hides_failure = false;
                    for sentence in &said {
                        let _ = speak.send(sentence.clone()).await;
                    }
                } else if !hides_failure {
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
