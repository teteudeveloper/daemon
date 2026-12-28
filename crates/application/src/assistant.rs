mod actions;
mod capture;
mod confirmation;
mod identity;
mod indicator;
mod interruption;
mod lifecycle;
mod listening;
mod memories;
mod reasoning;
mod reminders;
mod remote;
mod requests;
mod routines;
mod speaking;

pub use self::{
    indicator::meter,
    listening::{matcher, second_look},
    reminders::Clock,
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
    action::Tool,
    approval::{AwaitingAction, ConfirmationRules, PendingAction},
    audit::AuditTrail,
    language::Language,
    listening::{AudioInput, SpeechEvent, UtteranceId},
    memory::{MemoryId, MemoryStore},
    model::LanguageModel,
    reminder::{Notifier, ReminderStore},
    speaker::SpeakerRecognizer,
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

use self::identity::Identity;
use self::{capture::Capture, interruption::Called, reminders::Reminders, requests::note};

const REPLY_PATIENCE: Duration = Duration::from_millis(700);

pub struct Parts {
    pub voice: Voice,
    pub stt: Arc<dyn SpeechToText>,
    pub input: Arc<dyn AudioInput>,
    pub events: mpsc::Receiver<SpeechEvent>,
    pub model: Arc<dyn LanguageModel>,
    pub memory: Arc<dyn MemoryStore>,
    pub tools: Vec<Arc<dyn Tool>>,
    pub audit: Arc<dyn AuditTrail>,
    pub config: Config,
    pub config_file: PathBuf,
    pub dictionary: PathBuf,
    pub status: Arc<watch::Sender<Status>>,
    pub controls: mpsc::Receiver<ControlRequest>,
    pub remote: mpsc::Receiver<RemoteRequest>,
    pub background: Background,
    pub today: fn() -> String,
    pub reminders: Arc<dyn ReminderStore>,
    pub notifier: Arc<dyn Notifier>,
    pub clock: Clock,
    pub speaker: Option<Arc<dyn SpeakerRecognizer>>,
    pub voice_file: PathBuf,
    pub muted_file: PathBuf,
}

impl std::fmt::Debug for Parts {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Parts").finish_non_exhaustive()
    }
}

pub struct Assistant {
    voice: Voice,
    stt: Arc<dyn SpeechToText>,
    capture: Capture,
    events: mpsc::Receiver<SpeechEvent>,
    agent: Arc<Agent>,
    history: History,
    memory: Arc<dyn MemoryStore>,
    identity: Identity,
    reminders: Reminders,
    last_memory: Option<(MemoryId, String)>,
    resumed: Option<memories::Resumed>,
    saving: Option<JoinHandle<()>>,
    language: Language,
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
    turn: Option<Request>,
    questions: u32,
    asking: bool,
    heard: Option<Heard>,
    listening_since: Instant,
    unnamed_requests: u32,
    controls: mpsc::Receiver<ControlRequest>,
    remote: mpsc::Receiver<RemoteRequest>,
    is_remote: bool,
    remote_ended: Option<Instant>,
    hushed: bool,
    overlap: Option<Called>,
    unanswered: Option<String>,
    background: Background,
    today: fn() -> String,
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
    accepted: bool,
    interrupts: bool,
    overlaps: bool,
    rejected: bool,
    draft: Option<Draft>,
}

#[derive(Debug)]
struct Draft(JoinHandle<Result<Transcript, SttError>>);

impl Drop for Draft {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Debug)]
enum Request {
    Direct(Turn),
    Model(Turn),
}

enum Attempt {
    Done(Report),
    NeedsConfirmation(PendingAction),
}

struct Report {
    said: String,
    result: Result<Value, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Heard,
    Failed,
    Interrupted,
}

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
            reminders,
            notifier,
            clock,
            speaker,
            voice_file,
            muted_file,
        } = parts;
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
            identity: Identity::load(speaker, voice_file)?,
            reminders: Reminders::new(reminders, notifier, clock),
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
            questions: 0,
            asking: false,
            heard: None,
            listening_since: now(),
            unnamed_requests: 0,
            controls,
            remote,
            is_remote: false,
            remote_ended: None,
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

    pub async fn run(&mut self) -> Result<()> {
        self.prepare_model();
        self.enter(AssistantState::Idle);
        self.publish();
        self.reminders.load().await;
        while !self.quitting {
            self.settle();
            self.hushed = false;
            let deadline = self.deadline().filter(|_| self.heard.is_none());
            let reminder = self
                .reminders
                .next()
                .filter(|_| self.can_remind())
                .map(|left| now() + left);
            tokio::select! {
                biased;
                event = self.events.recv() => match event {
                    Some(event) => self.on_speech(event).await,
                    None => bail!("a escuta foi encerrada"),
                },
                control = self.controls.recv() => match control {
                    Some((command, done)) => {
                        self.on_control(command).await;
                        let _ = done.send(());
                    }
                    None => bail!("o canal de controle foi encerrado"),
                },
                Some(request) = self.remote.recv() => self.on_remote(request).await,
                () = sleep_until(reminder) => self.on_reminder().await,
                () = sleep_until(deadline) => self.on_deadline().await,
            }
        }
        Ok(())
    }

    #[cfg(feature = "dev-text")]
    pub async fn answer_written(&mut self, request: &str) -> bool {
        self.language = self.language_written(request);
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

    fn is_open(&self) -> bool {
        !self.config.wake.name_required
    }

    fn show_failure(&self) {
        self.status.send_modify(|status| status.errors += 1);
    }
}

async fn sleep_until(deadline: Option<Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline.into()).await,
        None => std::future::pending().await,
    }
}

#[cfg(test)]
mod tests;
