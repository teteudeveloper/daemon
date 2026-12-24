use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use daemon_actions::{AuditEntry, AuditLog, Stage};
use daemon_brain::{
    commands,
    controls::{self, Control},
};
use daemon_config::{Config, load_pronunciations};
use daemon_domain::{
    action::{Tool, ToolContext, ToolError, ToolOutcome},
    approval::{
        ApprovedAction, AwaitingAction, ConfirmationRules, Decision, PendingAction, Reply,
        Resolution, propose,
    },
    audio::AudioClip,
    language::Language,
    listening::{AudioInput, InputMode, SpeechEvent, UtteranceId},
    normalize::Normalizer,
    speech::{SpeechToText, SttHint, SttPass},
    state::AssistantState,
    wake::WakeMatcher,
};
use serde_json::Value;
use tokio::sync::mpsc;
use tracing::{debug, error, info, warn};

use crate::{
    commands::request as tool_request,
    control::{ControlCommand, ControlRequest},
    pronounce::PronounceTool,
    rename::RenameTool,
    voice::Voice,
};

/// Lets the last sound of the speaker fade before the microphone reopens.
const ECHO_TAIL: Duration = Duration::from_millis(250);
/// The main model confirms the name with more tolerance than the first check,
/// since it may spell an unusual name differently.
const SECOND_LOOK_TOLERANCE: f64 = 0.1;
/// Requests accepted in a row without the name. Without a limit, a television
/// could keep a conversation going by itself.
const MAX_UNNAMED: u32 = 3;
/// Longer than any tool waits to see its own effect.
const TOOL_TIMEOUT: Duration = Duration::from_secs(15);

/// Everything the orchestrator puts to work.
pub struct Parts {
    pub voice: Voice,
    pub stt: Arc<dyn SpeechToText>,
    pub input: Arc<dyn AudioInput>,
    pub tools: Vec<Arc<dyn Tool>>,
    pub audit: AuditLog,
    pub config: Config,
    pub config_file: PathBuf,
    /// The user's pronunciations.
    pub dictionary: PathBuf,
}

/// Decides what to do with everything that is heard.
pub struct Orchestrator {
    voice: Voice,
    stt: Arc<dyn SpeechToText>,
    input: Arc<dyn AudioInput>,
    tools: HashMap<String, Arc<dyn Tool>>,
    audit: AuditLog,
    dictionary: PathBuf,
    config: Config,
    matcher: WakeMatcher,
    rules: ConfirmationRules,
    state: AssistantState,
    pending: Option<AwaitingAction>,
    /// The pending question was already repeated once.
    asked_again: bool,
    /// Speech in progress.
    heard: Option<Heard>,
    /// Speech that began earlier answers nothing that was said since.
    listening_since: Instant,
    unnamed_requests: u32,
}

#[derive(Debug, Clone, Copy)]
struct Heard {
    id: UtteranceId,
    at: Instant,
    /// Addressed to the assistant, by name or as a continuation.
    accepted: bool,
}

/// Follows the runtime's clock, which tests can control.
fn now() -> Instant {
    tokio::time::Instant::now().into_std()
}

impl Orchestrator {
    pub fn new(parts: Parts) -> Result<Self> {
        let Parts {
            voice,
            stt,
            input,
            mut tools,
            audit,
            config,
            config_file,
            dictionary,
        } = parts;
        tools.push(Arc::new(RenameTool { config_file }));
        tools.push(Arc::new(PronounceTool {
            dictionary: dictionary.clone(),
        }));
        Ok(Self {
            voice,
            stt,
            input,
            tools: tools
                .into_iter()
                .map(|tool| (tool.spec().name, tool))
                .collect(),
            audit,
            dictionary,
            matcher: matcher(&config),
            rules: ConfirmationRules::new(&config.security.confirmation_words)?,
            config,
            state: AssistantState::Idle,
            pending: None,
            asked_again: false,
            heard: None,
            listening_since: now(),
            unnamed_requests: 0,
        })
    }

    /// Runs until one of the sources ends.
    pub async fn run(
        &mut self,
        events: &mut mpsc::Receiver<SpeechEvent>,
        controls: &mut mpsc::Receiver<ControlRequest>,
    ) -> Result<()> {
        loop {
            // An answer that began in time is waited for, even past the deadline.
            let deadline = self.deadline().filter(|_| self.heard.is_none());
            tokio::select! {
                biased;
                control = controls.recv() => match control {
                    Some((command, done)) => {
                        self.on_control(command).await;
                        // The requester may have given up waiting.
                        let _ = done.send(());
                    }
                    None => bail!("o canal de controle foi encerrado"),
                },
                event = events.recv() => match event {
                    Some(event) => self.on_speech(event).await,
                    None => bail!("a escuta foi encerrada"),
                },
                () = sleep_until(deadline) => self.on_deadline().await,
            }
        }
    }

    fn deadline(&self) -> Option<Instant> {
        match self.state {
            AssistantState::AwaitingConfirmation { expires_at, .. }
            | AssistantState::FollowUp { expires_at } => Some(expires_at),
            _ => None,
        }
    }

    fn enter(&mut self, state: AssistantState) {
        if state != self.state {
            debug!(from = ?self.state, to = ?state, "state changed");
            self.state = state;
        }
    }

    async fn on_control(&mut self, command: ControlCommand) {
        let muted = self.state == AssistantState::Muted;
        match command {
            ControlCommand::Mute if !muted => self.mute(),
            ControlCommand::Unmute if muted => {
                info!("listening again");
                self.enter(AssistantState::Idle);
                let user = &self.config.assistant.address_user_as;
                let text = format!("Voltei a ouvir, {user}.");
                self.say(&text).await;
            }
            _ => {}
        }
    }

    /// Releases the microphone and gives up on whatever was pending.
    fn mute(&mut self) {
        info!("microphone released");
        self.pending = None;
        self.heard = None;
        self.input.set_mode(InputMode::Released);
        self.enter(AssistantState::Muted);
    }

    async fn on_deadline(&mut self) {
        let expired = self.pending.take();
        self.enter(AssistantState::Idle);
        if let Some(awaiting) = expired {
            self.record_answer(&awaiting, Stage::Expired);
            info!("confirmation expired");
            let user = &self.config.assistant.address_user_as;
            let text = format!("Não ouvi a confirmação, {user}. Cancelei.");
            self.say(&text).await;
        }
    }

    async fn on_speech(&mut self, event: SpeechEvent) {
        if self.state == AssistantState::Muted {
            return;
        }
        match event {
            SpeechEvent::Started { id, at } if at >= self.listening_since => {
                self.heard = Some(Heard {
                    id,
                    at,
                    accepted: false,
                });
            }
            SpeechEvent::Started { .. } => {}
            SpeechEvent::Opening { id, clip } => self.on_opening(id, clip).await,
            SpeechEvent::Finished { id, clip } => {
                let heard = self.heard.take_if(|heard| heard.id == id);
                if let Some(heard) = heard.filter(|heard| heard.accepted) {
                    self.on_utterance(heard, clip).await;
                }
            }
            SpeechEvent::Dropped { id } => {
                self.heard.take_if(|heard| heard.id == id);
                if self.state == AssistantState::Listening {
                    self.enter(AssistantState::Idle);
                }
            }
        }
    }

    /// Decides whether the speech in progress is meant for the assistant.
    async fn on_opening(&mut self, id: UtteranceId, clip: AudioClip) {
        if self.heard.is_none_or(|heard| heard.id != id) {
            return;
        }
        let accepted = match self.state {
            AssistantState::AwaitingConfirmation { .. } | AssistantState::FollowUp { .. } => true,
            _ => self.is_called(clip).await,
        };
        if accepted {
            if let Some(heard) = &mut self.heard {
                heard.accepted = true;
            }
            if self.state == AssistantState::Idle {
                self.enter(AssistantState::Listening);
            }
        } else {
            self.input.discard(id);
            self.heard = None;
        }
    }

    async fn is_called(&self, clip: AudioClip) -> bool {
        match self.stt.transcribe(clip, self.hint(SttPass::Wake)).await {
            Ok(transcript) => self.matcher.find(&transcript.text).is_some(),
            Err(error) => {
                warn!(%error, "could not look for the name");
                false
            }
        }
    }

    fn hint(&self, pass: SttPass) -> SttHint {
        SttHint {
            pass,
            default_language: Language::from_tag(&self.config.assistant.default_language),
            assistant_name: Some(self.config.assistant.name.clone()),
        }
    }

    async fn on_utterance(&mut self, heard: Heard, clip: AudioClip) {
        let previous = self.state;
        if !matches!(previous, AssistantState::AwaitingConfirmation { .. }) {
            self.enter(AssistantState::Transcribing);
        }
        let text = match self.stt.transcribe(clip, self.hint(SttPass::Full)).await {
            Ok(transcript) => transcript.text,
            Err(error) => {
                error!(%error, "transcription failed");
                String::new()
            }
        };
        let named = second_look(&self.config, &self.matcher).find(&text);
        let was_named = named.is_some();
        let request = named.map_or(text, |found| found.request);

        match previous {
            AssistantState::AwaitingConfirmation { .. } => {
                self.on_reply(&request, heard.at).await;
            }
            AssistantState::FollowUp { .. } if request.is_empty() && !was_named => {
                self.enter(previous);
            }
            AssistantState::FollowUp { .. } => {
                self.unnamed_requests = if was_named {
                    0
                } else {
                    self.unnamed_requests + 1
                };
                self.on_request(&request).await;
            }
            // The first model heard the name, but the better one did not.
            _ if !was_named => {
                debug!("the name was not confirmed");
                self.enter(AssistantState::Idle);
            }
            _ => {
                self.unnamed_requests = 0;
                self.on_request(&request).await;
            }
        }
    }

    async fn on_request(&mut self, request: &str) {
        self.enter(AssistantState::Thinking);
        let user = self.config.assistant.address_user_as.clone();
        if request.is_empty() {
            self.respond(&format!("Pois não, {user}?")).await;
            return;
        }
        match controls::recognize(request) {
            Some(Control::Rename { name }) => {
                self.propose(RenameTool::NAME, RenameTool::arguments(&name))
                    .await;
            }
            Some(Control::StopListening) => {
                self.say(&format!(
                    "Certo, {user}. Vou parar de ouvir até que o microfone seja reativado."
                ))
                .await;
                self.mute();
            }
            Some(Control::Pronounce { term, spoken }) => {
                let args = PronounceTool::arguments(&term, &spoken);
                self.propose(PronounceTool::NAME, args).await;
            }
            None => match commands::recognize(request) {
                Some(command) => {
                    let (tool, args) = tool_request(command);
                    self.propose(tool, args).await;
                }
                // Until there is a language model, what was understood is read back.
                None => {
                    self.respond(&format!(
                        "Entendi: {request}. Ainda não sei fazer isso, {user}."
                    ))
                    .await;
                }
            },
        }
    }

    async fn propose(&mut self, name: &str, args: Value) {
        let Some(tool) = self.tools.get(name).cloned() else {
            error!(tool = name, "unknown tool");
            self.respond_failure().await;
            return;
        };
        let asked = args.clone();
        let decision = tokio::time::timeout(TOOL_TIMEOUT, propose(tool.as_ref(), args))
            .await
            .unwrap_or(Err(ToolError::TimedOut));
        match decision {
            Ok(Decision::Approved(action)) => self.execute(action, Stage::Allowed).await,
            Ok(Decision::NeedsConfirmation(pending)) => self.ask(pending).await,
            Ok(Decision::Forbidden { reason }) => {
                self.record(&AuditEntry {
                    action: None,
                    tool: name,
                    args: &asked,
                    stage: Stage::Forbidden,
                    detail: Some(&reason),
                });
                self.respond_refusal(&reason).await;
            }
            // Nothing was done, because there was nothing to act on.
            Err(ToolError::Refused(reason)) => self.respond_refusal(&reason).await,
            Err(error) => {
                error!(tool = name, %error, "could not prepare the action");
                self.respond_failure().await;
            }
        }
    }

    async fn respond_refusal(&mut self, reason: &str) {
        let user = &self.config.assistant.address_user_as;
        let text = format!("Não deu, {user}: {}.", reason.trim_end_matches('.'));
        self.respond(&text).await;
    }

    async fn respond_failure(&mut self) {
        let user = &self.config.assistant.address_user_as;
        let text = format!("Não consegui concluir, {user}. Os detalhes estão no registro.");
        self.respond(&text).await;
    }

    /// Returns whether the entry was written.
    fn record(&self, entry: &AuditEntry<'_>) -> bool {
        match self.audit.record(entry) {
            Ok(()) => true,
            Err(error) => {
                error!(%error, "could not write to the audit log");
                false
            }
        }
    }

    fn record_answer(&self, awaiting: &AwaitingAction, stage: Stage) {
        let (tool, args) = awaiting.proposal();
        self.record(&AuditEntry {
            action: Some(awaiting.id().get()),
            tool,
            args,
            stage,
            detail: None,
        });
    }

    async fn ask(&mut self, pending: PendingAction) {
        let user = &self.config.assistant.address_user_as;
        let question = format!("{} Confirma, {user}?", pending.description());
        // Without hearing the question, nobody can answer it.
        if !self.say(&question).await {
            self.enter(AssistantState::Idle);
            return;
        }
        self.asked_again = false;
        self.await_reply(pending.question_finished(now(), self.window()));
    }

    /// Short words are easily misheard. Asking once more is safer than guessing,
    /// and doing it only once keeps a television from prolonging the question.
    async fn ask_again(&mut self, awaiting: AwaitingAction) {
        self.asked_again = true;
        let user = &self.config.assistant.address_user_as;
        let word = &self.config.security.confirmation_words[0];
        let text = format!("Não entendi, {user}. Diga {word} ou cancela.");
        if self.say(&text).await {
            self.await_reply(awaiting.question_repeated(now(), self.window()));
        } else {
            self.enter(AssistantState::Idle);
        }
    }

    fn window(&self) -> Duration {
        Duration::from_secs(self.config.security.confirmation_seconds)
    }

    fn await_reply(&mut self, awaiting: AwaitingAction) {
        self.enter(AssistantState::AwaitingConfirmation {
            action_id: awaiting.id(),
            expires_at: awaiting.expires_at(),
        });
        self.pending = Some(awaiting);
    }

    async fn on_reply(&mut self, spoken: &str, heard_at: Instant) {
        let Some(awaiting) = self.pending.take() else {
            self.enter(AssistantState::Idle);
            return;
        };
        let user = self.config.assistant.address_user_as.clone();
        let reply = self.rules.read(spoken);
        if heard_at >= awaiting.expires_at() {
            self.record_answer(&awaiting, Stage::Expired);
        } else if reply == Reply::Cancel {
            self.record_answer(&awaiting, Stage::Cancelled);
        }
        match awaiting.resolve(reply, heard_at) {
            Resolution::Approved(action) => self.execute(action, Stage::Confirmed).await,
            Resolution::Cancelled => self.respond(&format!("Cancelado, {user}.")).await,
            Resolution::Expired => {
                self.respond(&format!("O prazo acabou, {user}. Cancelei."))
                    .await;
            }
            Resolution::StillWaiting(awaiting) if spoken.is_empty() || self.asked_again => {
                self.pending = Some(awaiting);
            }
            Resolution::StillWaiting(awaiting) => self.ask_again(awaiting).await,
        }
    }

    async fn execute(&mut self, action: ApprovedAction, approval: Stage) {
        let name = action.tool().to_owned();
        let Some(tool) = self.tools.get(&name).cloned() else {
            error!(tool = name, "unknown tool");
            self.respond_failure().await;
            return;
        };
        let (id, args) = (action.id(), action.args().clone());
        let entry = |stage, detail| AuditEntry {
            action: Some(id.get()),
            tool: &name,
            args: &args,
            stage,
            detail,
        };
        self.enter(AssistantState::Executing { action_id: id });
        // Written before, because turning off the computer leaves no time after.
        if !self.record(&entry(approval, None)) && approval == Stage::Confirmed {
            self.respond_refusal("não consegui registrar a ação, então não a executei")
                .await;
            return;
        }

        let context = ToolContext {
            timeout: TOOL_TIMEOUT,
            working_directory: PathBuf::from("/"),
        };
        let result = tokio::time::timeout(TOOL_TIMEOUT, tool.execute(action, context))
            .await
            .unwrap_or(Err(ToolError::TimedOut));
        match result {
            Ok(ToolOutcome::Verified { data }) => {
                info!(tool = name, "action completed");
                self.record(&entry(Stage::Verified, None));
                let text = self.describe_success(&name, &data);
                self.respond(&text).await;
            }
            Ok(ToolOutcome::Unverified { data, reason }) => {
                warn!(tool = name, reason, "action not verified");
                self.record(&entry(Stage::Unverified, Some(&reason)));
                let text = match data["summary"].as_str() {
                    Some(summary) => self.address(summary),
                    None => "Fiz o pedido, mas não consegui verificar o resultado.".to_owned(),
                };
                self.respond(&text).await;
            }
            Err(error) => {
                error!(tool = name, %error, "action failed");
                self.record(&entry(Stage::Failed, Some(&error.to_string())));
                match error {
                    ToolError::Refused(reason) => self.respond_refusal(&reason).await,
                    _ => self.respond_failure().await,
                }
            }
        }
    }

    /// Adds the user's title to a short answer, where it sounds natural.
    fn address(&self, summary: &str) -> String {
        let user = &self.config.assistant.address_user_as;
        match summary.strip_suffix('.') {
            Some(sentence) if !sentence.contains(". ") => format!("{sentence}, {user}."),
            _ => summary.to_owned(),
        }
    }

    /// Also applies at once what changed in the assistant itself.
    fn describe_success(&mut self, tool: &str, data: &Value) -> String {
        if tool == RenameTool::NAME
            && let Some(name) = data["name"].as_str()
        {
            self.config.assistant.name = name.to_owned();
            self.config.assistant.aliases.clear();
            self.matcher = matcher(&self.config);
            let user = &self.config.assistant.address_user_as;
            return format!("Pronto, {user}. Agora pode me chamar de {name}.");
        }
        if tool == PronounceTool::NAME {
            match load_pronunciations(&self.dictionary) {
                Ok(terms) => self.voice.normalizer = Normalizer::new(terms),
                Err(error) => error!(%error, "could not reload the pronunciations"),
            }
        }
        self.address(data["summary"].as_str().unwrap_or("Pronto."))
    }

    /// Answers and stays available for a continuation.
    async fn respond(&mut self, text: &str) {
        // Some actions, such as suspending, leave nothing to be said.
        if !text.is_empty() {
            self.say(text).await;
        }
        if self.unnamed_requests >= MAX_UNNAMED {
            self.unnamed_requests = 0;
            self.enter(AssistantState::Idle);
            return;
        }
        let window = Duration::from_secs(self.config.assistant.follow_up_seconds);
        self.enter(AssistantState::FollowUp {
            expires_at: now() + window,
        });
    }

    /// Speaks with the microphone paused. Returns whether it could be heard.
    async fn say(&mut self, text: &str) -> bool {
        let previous = self.state;
        self.enter(AssistantState::Speaking);
        self.input.set_mode(InputMode::Paused);
        let result = self.voice.say(text).await;
        if let Err(error) = &result {
            error!(error = format!("{error:#}"), "could not speak");
        }
        tokio::time::sleep(ECHO_TAIL).await;
        self.input.set_mode(InputMode::Listening);
        self.heard = None;
        self.listening_since = now();
        self.enter(previous);
        result.is_ok()
    }
}

pub fn matcher(config: &Config) -> WakeMatcher {
    WakeMatcher::new(
        &config.assistant.name,
        &config.assistant.aliases,
        config.wake.similarity_threshold,
        usize::try_from(config.wake.max_word_position).unwrap_or(usize::MAX),
    )
}

/// The tolerance used on what the main model understood.
pub fn second_look(config: &Config, matcher: &WakeMatcher) -> WakeMatcher {
    matcher.with_threshold(config.wake.similarity_threshold - SECOND_LOOK_TOLERANCE)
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
