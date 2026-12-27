mod actions;
mod capture;
mod confirmation;
mod indicator;
mod interruption;
mod lifecycle;
mod listening;
mod memories;
mod reasoning;
mod remote;
mod requests;
mod speaking;

pub use self::{
    indicator::meter,
    listening::{matcher, second_look},
};

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use daemon_config::Config;
use daemon_domain::{
    action::{Tool, ToolError},
    approval::{AwaitingAction, ConfirmationRules, PendingAction},
    audit::AuditTrail,
    language::Language,
    listening::{AudioInput, SpeechEvent, UtteranceId},
    memory::{MemoryId, MemoryStore},
    model::LanguageModel,
    speech::{SpeechToText, SttError, Transcript},
    state::AssistantState,
    wake::WakeMatcher,
};
use daemon_ipc::Status;
use serde_json::Value;
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
};
use tracing::debug;

use crate::{
    agent::{Agent, Turn, history::History, prompt::Background},
    channels::{ControlRequest, RemoteRequest},
    tools::{ForgetEverythingTool, PronounceTool, RenameTool},
    voice::Voice,
};

use self::{capture::Capture, interruption::Called, requests::note};

/// "Confirmo" is a single word, so there is no long thought to wait for.
const REPLY_PATIENCE: Duration = Duration::from_millis(700);

/// Everything the assistant puts to work.
pub struct Parts {
    pub voice: Voice,
    pub stt: Arc<dyn SpeechToText>,
    pub input: Arc<dyn AudioInput>,
    /// What the input hears.
    pub events: mpsc::Receiver<SpeechEvent>,
    pub model: Arc<dyn LanguageModel>,
    pub memory: Arc<dyn MemoryStore>,
    pub tools: Vec<Arc<dyn Tool>>,
    pub audit: Arc<dyn AuditTrail>,
    pub config: Config,
    pub config_file: PathBuf,
    /// The user's pronunciations.
    pub dictionary: PathBuf,
    /// What the indicator shows.
    pub status: Arc<watch::Sender<Status>>,
    /// What the indicator, the menu and other programs ask for.
    pub controls: mpsc::Receiver<ControlRequest>,
    /// What is asked from other devices.
    pub remote: mpsc::Receiver<RemoteRequest>,
    pub background: Background,
    /// Describes the current date, for the model.
    pub today: fn() -> Result<String, ToolError>,
    /// Exists while the microphone was turned off by the user.
    pub muted_file: PathBuf,
}

impl std::fmt::Debug for Parts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parts").finish_non_exhaustive()
    }
}

/// Decides what to do with everything that is heard.
pub struct Assistant {
    voice: Voice,
    stt: Arc<dyn SpeechToText>,
    capture: Capture,
    events: mpsc::Receiver<SpeechEvent>,
    agent: Arc<Agent>,
    history: History,
    memory: Arc<dyn MemoryStore>,
    /// The last thing kept in this conversation, for "esquece isso".
    last_memory: Option<(MemoryId, String)>,
    resumed: Option<memories::Resumed>,
    /// The previous conversation, being summarized.
    saving: Option<JoinHandle<()>>,
    /// Of the current request, and so of its answer.
    language: Language,
    /// When the model was last used.
    model_used: Option<Instant>,
    tools: HashMap<String, Arc<dyn Tool>>,
    audit: Arc<dyn AuditTrail>,
    dictionary: PathBuf,
    config: Config,
    matcher: WakeMatcher,
    rules: ConfirmationRules,
    state: AssistantState,
    status: Arc<watch::Sender<Status>>,
    pending: Option<AwaitingAction>,
    /// The request that led to the pending question.
    turn: Option<Request>,
    /// The pending question was already repeated once.
    asked_again: bool,
    /// Speech in progress.
    heard: Option<Heard>,
    /// Speech that began earlier answers nothing that was said since.
    listening_since: Instant,
    unnamed_requests: u32,
    controls: mpsc::Receiver<ControlRequest>,
    remote: mpsc::Receiver<RemoteRequest>,
    /// The current answer, or pending question, is for another device.
    is_remote: bool,
    /// The current answer was given up.
    hushed: bool,
    /// Speech that began while the assistant was busy or speaking.
    overlap: Option<Called>,
    /// A request whose answer had not begun when the person went on talking.
    unanswered: Option<String>,
    background: Background,
    today: fn() -> Result<String, ToolError>,
    /// See [`SttHint::vocabulary`].
    vocabulary: Arc<str>,
    last_title: Option<Instant>,
    quitting: bool,
}

impl std::fmt::Debug for Assistant {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Assistant").finish_non_exhaustive()
    }
}

#[derive(Debug)]
struct Heard {
    id: UtteranceId,
    at: Instant,
    /// Addressed to the assistant, by name or as a continuation.
    accepted: bool,
    /// The assistant was speaking or busy.
    interrupts: bool,
    /// It began during the last words of the assistant.
    overlaps: bool,
    /// The name was already looked for at the last pause, and was not there.
    rejected: bool,
    /// The transcription started at the last pause, in case it was the end.
    draft: Option<Draft>,
}

/// A transcription in progress, given up when it is no longer needed.
#[derive(Debug)]
struct Draft(JoinHandle<Result<Transcript, SttError>>);

impl Drop for Draft {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Who asked for an action, which decides what happens to its result.
#[derive(Debug)]
enum Request {
    /// Fixed rules understood it, so the result itself is the answer.
    Direct(Turn),
    /// The model continues from the result.
    Model(Turn),
}

/// What came out of an attempt to act.
enum Attempt {
    Done(Report),
    NeedsConfirmation(PendingAction),
}

struct Report {
    said: String,
    /// What the model gets to know: the data, or why it failed.
    result: Result<Value, String>,
}

/// How an attempt to speak ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Heard,
    Failed,
    Interrupted,
}

/// Follows the runtime's clock, which tests can control.
fn now() -> Instant {
    tokio::time::Instant::now().into_std()
}

impl Assistant {
    pub fn new(parts: Parts) -> Result<Self> {
        let Parts {
            voice,
            stt,
            input,
            events,
            model,
            memory,
            mut tools,
            audit,
            config,
            config_file,
            dictionary,
            status,
            controls,
            remote,
            background,
            today,
            muted_file,
        } = parts;
        // The ones about the assistant itself are only for the fixed rules.
        let specs = tools.iter().map(|tool| tool.spec()).collect();
        tools.push(Arc::new(RenameTool { config_file }));
        tools.push(Arc::new(ForgetEverythingTool {
            memory: Arc::clone(&memory),
        }));
        tools.push(Arc::new(PronounceTool {
            dictionary: dictionary.clone(),
        }));
        let mut vocabulary = config.stt.vocabulary.clone();
        vocabulary.extend(background.programs.iter().cloned());
        let vocabulary = vocabulary.join(", ");
        Ok(Self {
            voice,
            stt,
            capture: Capture::new(input, Arc::clone(&status), muted_file),
            events,
            tools: tools
                .into_iter()
                .map(|tool| (tool.spec().name, tool))
                .collect(),
            audit,
            agent: Arc::new(Agent::new(model, specs, config.llm.max_tool_calls)),
            history: History::new(Duration::from_secs(
                config.memory.conversation_idle_minutes * 60,
            )),
            memory,
            last_memory: None,
            resumed: None,
            saving: None,
            language: Language::Portuguese,
            model_used: None,
            dictionary,
            matcher: matcher(&config),
            rules: ConfirmationRules::new(&config.security.confirmation_words)?,
            config,
            state: AssistantState::Idle,
            status,
            pending: None,
            turn: None,
            asked_again: false,
            heard: None,
            listening_since: now(),
            unnamed_requests: 0,
            controls,
            remote,
            is_remote: false,
            hushed: false,
            overlap: None,
            unanswered: None,
            vocabulary: vocabulary.into(),
            background,
            today,
            last_title: None,
            quitting: false,
        })
    }

    /// Runs until someone closes it. Fails if one of the sources ends.
    pub async fn run(&mut self) -> Result<()> {
        self.prepare_model();
        self.enter(AssistantState::Idle);
        self.publish();
        while !self.quitting {
            self.settle();
            self.hushed = false;
            // An answer that began in time is waited for, even past the deadline.
            let deadline = self.deadline().filter(|_| self.heard.is_none());
            tokio::select! {
                biased;
                // What was said before a click comes before it.
                event = self.events.recv() => match event {
                    Some(event) => self.on_speech(event).await,
                    None => bail!("a escuta foi encerrada"),
                },
                control = self.controls.recv() => match control {
                    Some((command, done)) => {
                        self.on_control(command).await;
                        // The requester may have given up waiting.
                        let _ = done.send(());
                    }
                    None => bail!("o canal de controle foi encerrado"),
                },
                Some(request) = self.remote.recv() => self.on_remote(request).await,
                () = sleep_until(deadline) => self.on_deadline().await,
            }
        }
        Ok(())
    }

    /// Answers a written request, for development. Returns whether it was left
    /// waiting for a confirmation, which is then given up.
    #[cfg(feature = "dev-text")]
    pub async fn answer_written(&mut self, request: &str) -> bool {
        self.on_request(request).await;
        let pending = self.pending.take();
        if let Some(awaiting) = &pending {
            self.forsake(awaiting, "the user cancelled it");
        }
        self.enter(AssistantState::Idle);
        pending.is_some()
    }

    fn enter(&mut self, state: AssistantState) {
        if state != self.state {
            debug!(from = ?self.state, to = ?state, "state changed");
            self.state = state;
            self.capture.set_patience(self.patience());
            self.publish();
        }
    }

    /// The silence that means that the person has finished.
    fn patience(&self) -> Duration {
        let usual = Duration::from_secs_f64(self.config.assistant.answer_after_seconds);
        match self.state {
            AssistantState::AwaitingConfirmation { .. } => usual.min(REPLY_PATIENCE),
            _ => usual,
        }
    }

    fn publish(&self) {
        let face = indicator::face(&self.state);
        self.status.send_modify(|status| status.face = face);
    }

    /// Everything said is a request, without calling by the name.
    fn is_open(&self) -> bool {
        !self.config.wake.name_required
    }

    /// Shows that something went wrong.
    fn show_failure(&self) {
        self.status.send_modify(|status| status.errors += 1);
    }
}

/// Without a deadline, it never wakes up.
async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;
