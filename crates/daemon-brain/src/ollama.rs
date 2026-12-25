//! Talks to the Ollama server of this computer.

use std::{collections::VecDeque, time::Duration};

use async_trait::async_trait;
use daemon_domain::{
    action::ToolSpec,
    model::{ChatMessage, LanguageModel, ModelError, ModelEvent, ModelRequest, ToolCall},
};
use futures_core::stream::BoxStream;
use futures_util::{StreamExt, stream};
use reqwest::{Client, Response, StatusCode, redirect::Policy};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;
use tracing::warn;

const CONNECT: Duration = Duration::from_secs(2);
/// Without any news for this long, the server is considered stuck. Loading the
/// model from a slow disk also has to fit in it.
const SILENCE: Duration = Duration::from_secs(60);
/// Holds the instructions, the tools and a few exchanges. More of it takes
/// memory of the graphics card, which the transcriber also uses.
const CONTEXT_TOKENS: u32 = 8_192;
/// About a minute and a half of speech.
const ANSWER_TOKENS: u32 = 400;
/// Cut in the middle, a structured answer would be useless.
const STRUCTURED_TOKENS: u32 = 800;
/// Added when the model cannot answer without reasoning first.
const REASONING_TOKENS: u32 = 2_000;
/// Low, since choosing tools asks for precision and not for creativity.
const TEMPERATURE: f64 = 0.3;
const MAX_LINE: usize = 1024 * 1024;

#[derive(Debug)]
pub struct Ollama {
    client: Client,
    endpoint: String,
    model: String,
    /// Asked to the server once.
    reasoning: Mutex<Option<Reasoning>>,
}

impl Ollama {
    /// How long the server keeps the model in memory after each request.
    pub const KEPT: Duration = Duration::from_secs(30 * 60);

    pub fn new(endpoint: &str, model: &str) -> Result<Self, ModelError> {
        let client = Client::builder()
            // What is said must not leave this computer by any detour.
            .no_proxy()
            .redirect(Policy::none())
            .connect_timeout(CONNECT)
            .read_timeout(SILENCE)
            .build()
            .map_err(unavailable)?;
        Ok(Self {
            client,
            endpoint: endpoint.trim_end_matches('/').to_owned(),
            model: model.to_owned(),
            reasoning: Mutex::new(None),
        })
    }

    async fn post(&self, path: &str, body: &Value) -> Result<Response, ModelError> {
        let response = self
            .client
            .post(format!("{}{path}", self.endpoint))
            .json(body)
            .send()
            .await
            .map_err(unavailable)?;
        match response.status() {
            status if status.is_success() => Ok(response),
            StatusCode::NOT_FOUND => Err(ModelError::ModelNotFound(self.model.clone())),
            status => Err(ModelError::InvalidResponse(status.to_string())),
        }
    }

    async fn reasoning(&self) -> Result<Reasoning, ModelError> {
        let mut known = self.reasoning.lock().await;
        if let Some(reasoning) = *known {
            return Ok(reasoning);
        }
        let details: Details = self
            .post("/api/show", &json!({ "model": self.model }))
            .await?
            .json()
            .await
            .map_err(invalid)?;
        // Ollama also offers models that run on its own servers.
        if !details.remote_host.is_empty() || !details.remote_model.is_empty() {
            return Err(ModelError::Remote(self.model.clone()));
        }
        let reasoning = Reasoning::of(&details);
        if reasoning == Reasoning::Always {
            warn!(
                model = self.model,
                "this model always reasons before answering, which makes it slow"
            );
        }
        *known = Some(reasoning);
        Ok(reasoning)
    }

    async fn chat(&self, request: &ModelRequest, tokens: u32) -> Result<Response, ModelError> {
        let think = match self.reasoning().await? {
            Reasoning::Never => false,
            Reasoning::Optional => request.thinking,
            // Otherwise the reasoning would come mixed with the answer.
            Reasoning::Always => true,
        };
        let tokens = if think {
            tokens + REASONING_TOKENS
        } else {
            tokens
        };
        let mut body = json!({
            "model": self.model,
            "messages": request.messages.iter().map(message).collect::<Vec<_>>(),
            "tools": request.tools.iter().map(tool).collect::<Vec<_>>(),
            "stream": true,
            "think": think,
            "keep_alive": format!("{}s", Self::KEPT.as_secs()),
            "options": {
                "num_ctx": CONTEXT_TOKENS,
                "num_predict": tokens,
                "temperature": TEMPERATURE,
            },
        });
        if let Some(format) = &request.format {
            body["format"] = format.clone();
        }
        self.post("/api/chat", &body).await
    }
}

#[async_trait]
impl LanguageModel for Ollama {
    async fn prepare(&self, request: ModelRequest) -> Result<(), ModelError> {
        // A single word is enough to load the model and read the instructions,
        // which the server then remembers.
        let response = self.chat(&request, 1).await?;
        response.bytes().await.map(drop).map_err(unavailable)
    }

    async fn stream(
        &self,
        request: ModelRequest,
    ) -> Result<BoxStream<'static, ModelEvent>, ModelError> {
        let reader = Reader {
            response: self
                .chat(
                    &request,
                    if request.format.is_some() {
                        STRUCTURED_TOKENS
                    } else {
                        ANSWER_TOKENS
                    },
                )
                .await?,
            buffer: Vec::new(),
            ready: VecDeque::new(),
            ended: false,
        };
        Ok(stream::unfold(reader, |mut reader| async {
            reader.next().await.map(|event| (event, reader))
        })
        .boxed())
    }
}

/// Whether a model writes its reasoning before the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reasoning {
    Never,
    Optional,
    /// Asking it not to has no effect.
    Always,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Details {
    capabilities: Vec<String>,
    template: String,
    remote_host: String,
    remote_model: String,
}

impl Reasoning {
    fn of(details: &Details) -> Self {
        if !details.capabilities.iter().any(|name| name == "thinking") {
            return Self::Never;
        }
        // The end of the template is where the answer starts. A block opened
        // there and left for the model to close cannot be avoided.
        let template = details.template.to_lowercase();
        let answer = template
            .rfind("assistant")
            .map_or("", |start| &template[start..]);
        if answer.contains("<think>") && !answer.contains("</think>") {
            Self::Always
        } else {
            Self::Optional
        }
    }
}

fn message(message: &ChatMessage) -> Value {
    match message {
        ChatMessage::System(text) => json!({ "role": "system", "content": text }),
        ChatMessage::User(text) => json!({ "role": "user", "content": text }),
        ChatMessage::Assistant { text, tool_calls } => {
            let calls: Vec<Value> = tool_calls
                .iter()
                .map(|call| json!({ "function": { "name": call.tool, "arguments": call.args } }))
                .collect();
            json!({ "role": "assistant", "content": text, "tool_calls": calls })
        }
        ChatMessage::ToolResult { tool, data } => {
            json!({ "role": "tool", "tool_name": tool, "content": data.to_string() })
        }
    }
}

fn tool(spec: &ToolSpec) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": spec.name,
            "description": spec.description,
            "parameters": spec.parameters,
        },
    })
}

/// Splits the answer into lines, each one a JSON object.
struct Reader {
    response: Response,
    buffer: Vec<u8>,
    ready: VecDeque<ModelEvent>,
    ended: bool,
}

impl Reader {
    async fn next(&mut self) -> Option<ModelEvent> {
        loop {
            if let Some(event) = self.ready.pop_front() {
                return Some(event);
            }
            if self.ended {
                return None;
            }
            match self.response.chunk().await {
                Ok(Some(bytes)) => self.receive(&bytes),
                Ok(None) => self.fail("a resposta foi interrompida"),
                Err(error) => self.fail(&error.without_url().to_string()),
            }
        }
    }

    fn receive(&mut self, bytes: &[u8]) {
        self.buffer.extend_from_slice(bytes);
        while let Some(end) = self.buffer.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = self.buffer.drain(..=end).collect();
            if !self.ended && !line.trim_ascii().is_empty() {
                self.read(&line);
            }
        }
        if self.buffer.len() > MAX_LINE {
            self.fail("linha longa demais");
        }
    }

    fn read(&mut self, line: &[u8]) {
        let line: Line = match serde_json::from_slice(line) {
            Ok(line) => line,
            // The details of the error could quote the answer, which is private.
            Err(_) => return self.fail("linha inválida"),
        };
        if let Some(error) = line.error {
            return self.fail(&error);
        }
        if !line.message.content.is_empty() {
            self.ready
                .push_back(ModelEvent::TextDelta(line.message.content));
        }
        for call in line.message.tool_calls {
            self.ready.push_back(ModelEvent::ToolCall(ToolCall {
                tool: call.function.name,
                args: call.function.arguments,
            }));
        }
        if line.done {
            self.ready.push_back(ModelEvent::Finished);
            self.ended = true;
        }
    }

    fn fail(&mut self, reason: &str) {
        self.ready.push_back(ModelEvent::Failed(reason.to_owned()));
        self.ended = true;
    }
}

/// The reasoning, when there is any, comes in a field that is ignored here.
#[derive(Debug, Deserialize)]
struct Line {
    #[serde(default)]
    message: Message,
    #[serde(default)]
    done: bool,
    error: Option<String>,
}

#[derive(Debug, Default, Deserialize)]
struct Message {
    #[serde(default)]
    content: String,
    #[serde(default)]
    tool_calls: Vec<Call>,
}

#[derive(Debug, Deserialize)]
struct Call {
    function: Function,
}

#[derive(Debug, Deserialize)]
struct Function {
    name: String,
    #[serde(default)]
    arguments: Value,
}

fn unavailable(error: reqwest::Error) -> ModelError {
    ModelError::Unavailable(error.without_url().to_string())
}

fn invalid(error: reqwest::Error) -> ModelError {
    ModelError::InvalidResponse(error.without_url().to_string())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    use super::*;

    const HYBRID: &str = "<|im_start|>assistant\n{{ if not $.Think }}<think>\n\n</think>{{ end }}";
    const REASONS: &str = "{{ .Thinking }}</think>...<|im_start|>assistant\n<think>\n{{ end }}";

    /// Answers each connection with the next response, and keeps the requests.
    async fn server(answers: Vec<String>) -> (Ollama, Arc<Mutex<Vec<String>>>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        let requests = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&requests);
        tokio::spawn(async move {
            for answer in answers {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                loop {
                    let mut part = [0; 4096];
                    let count = socket.read(&mut part).await.unwrap();
                    request.extend_from_slice(&part[..count]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    if let Some((head, body)) = text.split_once("\r\n\r\n") {
                        let length: usize = head
                            .lines()
                            .find_map(|line| {
                                line.to_lowercase()
                                    .strip_prefix("content-length: ")
                                    .map(|length| length.parse().unwrap())
                            })
                            .unwrap();
                        if body.len() >= length {
                            seen.lock().await.push(body.to_owned());
                            break;
                        }
                    }
                }
                // In small pieces, to cut lines and letters in the middle.
                for piece in answer.as_bytes().chunks(7) {
                    socket.write_all(piece).await.unwrap();
                    socket.flush().await.unwrap();
                    tokio::task::yield_now().await;
                }
            }
        });
        (Ollama::new(&endpoint, "teste").unwrap(), requests)
    }

    fn ok(body: &str) -> String {
        format!("HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n{body}")
    }

    fn details(template: &str) -> String {
        ok(&json!({ "capabilities": ["thinking"], "template": template }).to_string())
    }

    fn request() -> ModelRequest {
        ModelRequest {
            messages: vec![ChatMessage::User("oi".to_owned())],
            tools: Vec::new(),
            thinking: false,
            format: None,
        }
    }

    async fn events(ollama: &Ollama) -> Vec<ModelEvent> {
        ollama.stream(request()).await.unwrap().collect().await
    }

    #[tokio::test]
    async fn reads_text_and_tool_calls() {
        let body = concat!(
            r#"{"message":{"role":"assistant","content":"Olá, "}}"#,
            "\n",
            r#"{"message":{"content":"você","thinking":"segredo"}}"#,
            "\n",
            r#"{"message":{"content":"","tool_calls":[{"function":{"name":"volume","arguments":{"action":"up"}}}]}}"#,
            "\n",
            r#"{"message":{"content":""},"done":true}"#,
            "\n"
        );
        let (ollama, requests) = server(vec![details(HYBRID), ok(body)]).await;
        assert_eq!(
            events(&ollama).await,
            [
                ModelEvent::TextDelta("Olá, ".to_owned()),
                ModelEvent::TextDelta("você".to_owned()),
                ModelEvent::ToolCall(ToolCall {
                    tool: "volume".to_owned(),
                    args: json!({ "action": "up" }),
                }),
                ModelEvent::Finished,
            ]
        );
        let sent: Value = serde_json::from_str(&requests.lock().await[1]).unwrap();
        assert_eq!(sent["think"], false);
        assert_eq!(sent["messages"][0]["content"], "oi");
    }

    #[tokio::test]
    async fn unavoidable_reasoning_is_kept_apart() {
        let done = ok("{\"done\":true}\n");
        let (ollama, requests) = server(vec![details(REASONS), done]).await;
        events(&ollama).await;
        let sent: Value = serde_json::from_str(&requests.lock().await[1]).unwrap();
        assert_eq!(sent["think"], true);
    }

    #[tokio::test]
    async fn an_interrupted_answer_is_a_failure() {
        for body in [
            "{\"message\":{\"content\":\"Oi\"}}\n",
            "{\"message\":{\"content\":\"Oi\"}}\n{\"error\":\"acabou a memória\"}\n",
            "{\"message\":{\"content\":\"Oi\"}}\nisto não é json\n",
        ] {
            let (ollama, _) = server(vec![details(HYBRID), ok(body)]).await;
            let events = events(&ollama).await;
            assert_eq!(events.len(), 2, "{events:?}");
            assert!(matches!(events[1], ModelEvent::Failed(_)), "{events:?}");
        }
    }

    #[tokio::test]
    async fn problems_are_told_apart() {
        let missing = "HTTP/1.1 404 Not Found\r\nconnection: close\r\n\r\n".to_owned();
        let (ollama, _) = server(vec![missing]).await;
        let error = ollama.stream(request()).await.err().unwrap();
        assert!(matches!(error, ModelError::ModelNotFound(_)), "{error}");

        let elsewhere = ok(r#"{"remote_host":"https://ollama.com"}"#);
        let (ollama, _) = server(vec![elsewhere]).await;
        let error = ollama.stream(request()).await.err().unwrap();
        assert!(matches!(error, ModelError::Remote(_)), "{error}");

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let endpoint = format!("http://{}", listener.local_addr().unwrap());
        drop(listener);
        let ollama = Ollama::new(&endpoint, "teste").unwrap();
        let error = ollama.stream(request()).await.err().unwrap();
        assert!(matches!(error, ModelError::Unavailable(_)), "{error}");
    }
}
