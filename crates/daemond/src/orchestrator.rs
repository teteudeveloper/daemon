mod capture;
mod interruption;
mod memories;
mod remote;

use std::{
    collections::HashMap,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Result, bail};
use daemon_actions::{
    AuditEntry, AuditLog, CloseApplication, OpenApplication, Stage, WebSearch, today,
};
use daemon_brain::{
    agent::{Agent, Progress, Step, Turn},
    commands,
    controls::{self, Control},
    ending,
    history::History,
    noise::is_noise,
    prompt::{self, Background},
    research,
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
    memory::{MemoryId, MemoryStore},
    model::{ChatMessage, LanguageModel, ModelError, ToolCall},
    normalize::Normalizer,
    speech::{SpeechToText, SttError, SttHint, SttPass, Transcript},
    state::AssistantState,
    text::fold,
    wake::WakeMatcher,
};
use daemon_ipc::{ControlCommand, Face, Status};
use daemon_web::RemoteRequest;
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
};
use tracing::{debug, error, info, warn};

use self::{
    capture::Capture,
    interruption::{Called, Ears, Interruption, is_echo, takes_the_floor},
};
use crate::{
    commands::request as tool_request, control::ControlRequest, forget::ForgetEverythingTool,
    pronounce::PronounceTool, rename::RenameTool, session, voice::Voice,
};

/// Lets the last sound of the speaker fade before the microphone reopens.
const ECHO_TAIL: Duration = Duration::from_millis(250);
/// The main model confirms the name with more tolerance than the first check,
/// since it may spell an unusual name differently.
const SECOND_LOOK_TOLERANCE: f64 = 0.1;
/// Requests accepted in a row without the name. Without a limit, a television
/// could keep a conversation going by itself.
const MAX_UNNAMED: u32 = 3;
/// "Confirmo" is a single word, so there is no long thought to wait for.
const REPLY_PATIENCE: Duration = Duration::from_millis(700);
/// Another device takes longer to reach a button, and to send what was said.
const REMOTE_DELAY: Duration = Duration::from_secs(7);
/// Transcribing a long speech again at each pause is a waste.
const LONG_SPEECH: Duration = Duration::from_secs(12);
const DRAFT_DELAY: Duration = Duration::from_millis(400);
/// To find out what a request would do.
const PREPARATION: Duration = Duration::from_secs(15);
/// Sentences written ahead of the one being synthesized.
const SENTENCES: usize = 16;
/// For each time the model is consulted, including loading it.
const MODEL_TIMEOUT: Duration = Duration::from_secs(60);
/// How long the model can be trusted to still be loaded after its last use.
/// Shorter than the time the server keeps it.
const MODEL_STAYS: Duration = Duration::from_secs(25 * 60);

/// The title is polite now and then, and tiresome in every sentence.
const TITLE_INTERVAL: Duration = Duration::from_secs(5 * 60);

/// How the model offers more help at the end of an answer.
const OFFERS: &[&str] = &["se quiser", "se precisar", "posso ajudar"];

/// Everything the orchestrator puts to work.
pub struct Parts {
    pub voice: Voice,
    pub stt: Arc<dyn SpeechToText>,
    pub input: Arc<dyn AudioInput>,
    /// What the input hears.
    pub events: mpsc::Receiver<SpeechEvent>,
    pub model: Arc<dyn LanguageModel>,
    pub memory: Arc<dyn MemoryStore>,
    pub tools: Vec<Arc<dyn Tool>>,
    pub audit: AuditLog,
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
    /// Exists while the microphone was turned off by the user.
    pub muted_file: PathBuf,
}

/// Decides what to do with everything that is heard.
pub struct Orchestrator {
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
    audit: AuditLog,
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
    /// See [`SttHint::vocabulary`].
    vocabulary: Arc<str>,
    last_title: Option<Instant>,
    quitting: bool,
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

impl Orchestrator {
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

    /// Keeps the current conversation before the service ends.
    pub async fn finish(&mut self) {
        self.end_conversation();
        self.finish_saving().await;
    }

    fn deadline(&self) -> Option<Instant> {
        match self.state {
            AssistantState::AwaitingConfirmation { expires_at, .. }
            | AssistantState::FollowUp { expires_at } => Some(expires_at),
            AssistantState::Idle => self.history.ends_at(),
            _ => None,
        }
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
        let face = session::face(&self.state);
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

    async fn on_control(&mut self, command: ControlCommand) {
        let muted = self.capture.is_muted();
        match command {
            ControlCommand::Mute | ControlCommand::Toggle if !muted => self.capture.mute(),
            // The eyes open, which says enough.
            ControlCommand::Unmute | ControlCommand::Toggle if muted => self.unmute(),
            ControlCommand::Quit => self.quitting = true,
            // Someone just opened the application.
            ControlCommand::Greet => {
                if muted {
                    self.unmute();
                }
                if self.pending.is_none() {
                    let text = format!("Olá, {}.", self.title());
                    self.respond(&text).await;
                }
            }
            _ => {}
        }
    }

    fn unmute(&mut self) {
        self.capture.unmute(InputMode::Listening);
        self.listening_since = now();
        if self.state == AssistantState::Muted {
            self.enter(AssistantState::Idle);
        }
    }

    /// With the microphone off and nothing left to answer, there is only
    /// waiting for it to come back.
    fn settle(&mut self) {
        if self.capture.is_muted() && self.heard.is_none() && self.pending.is_none() {
            self.enter(AssistantState::Muted);
        }
    }

    async fn on_deadline(&mut self) {
        if self.state == AssistantState::Idle {
            self.end_conversation();
            return;
        }
        let expired = self.pending.take();
        self.enter(AssistantState::Idle);
        if let Some(awaiting) = expired {
            self.record_answer(&awaiting, Stage::Expired);
            info!("confirmation expired");
            self.forsake(&awaiting, "the user did not confirm it in time");
            // The device shows it, and here there may be nobody.
            if std::mem::take(&mut self.is_remote) {
                return;
            }
            let user = &self.config.assistant.address_user_as;
            let text = format!("Não ouvi a confirmação, {user}. Cancelei.");
            self.say(&text).await;
        }
    }

    async fn on_speech(&mut self, event: SpeechEvent) {
        if self.state == AssistantState::Muted || self.is_remote {
            return;
        }
        match event {
            SpeechEvent::Started { id, at } if at >= self.listening_since => {
                self.heard = Some(Heard {
                    id,
                    at,
                    accepted: false,
                    interrupts: false,
                    overlaps: false,
                    rejected: false,
                    draft: None,
                });
            }
            SpeechEvent::Started { .. } => {}
            SpeechEvent::Glimpse { id, clip } => {
                let undecided = |heard: &Heard| heard.id == id && !heard.accepted;
                if self.heard.as_ref().is_some_and(undecided) {
                    self.accept(clip).await;
                }
            }
            SpeechEvent::Paused { id, clip } => self.on_pause(id, clip).await,
            SpeechEvent::Opening { id, clip, settled } => {
                self.on_opening(id, clip, settled).await;
            }
            SpeechEvent::Finished { id, clip, settled } => {
                let heard = self.heard.take_if(|heard| heard.id == id);
                if let Some(mut heard) = heard.filter(|heard| heard.accepted) {
                    let draft = heard.draft.take().filter(|_| settled);
                    if heard.interrupts {
                        self.on_interruption(clip, draft).await;
                    } else {
                        self.on_utterance(&heard, clip, draft).await;
                    }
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
    async fn on_opening(&mut self, id: UtteranceId, clip: AudioClip, settled: bool) {
        let Some(heard) = self.heard.as_ref().filter(|heard| heard.id == id) else {
            return;
        };
        if heard.accepted {
            return;
        }
        let known = heard.rejected && settled;
        if known || !self.accept(clip).await {
            self.capture.discard(id);
            self.heard = None;
        }
    }

    /// Gets ahead with the transcription, in case the person has finished.
    /// Nothing is rejected yet, since the name may come after the pause.
    async fn on_pause(&mut self, id: UtteranceId, clip: AudioClip) {
        let Some(heard) = self.heard.as_ref().filter(|heard| heard.id == id) else {
            return;
        };
        let accepted = heard.accepted || self.accept(clip.clone()).await;
        let draft = accepted.then(|| self.draft(id, clip));
        if let Some(heard) = &mut self.heard {
            heard.rejected = !accepted;
            heard.draft = draft;
        }
    }

    /// Transcribes what was said until a pause and, from the words, tells the
    /// microphone how long to wait for more.
    fn draft(&self, id: UtteranceId, clip: AudioClip) -> Draft {
        let (stt, hint) = (Arc::clone(&self.stt), self.hint(SttPass::Full));
        let conclude = self.capture.conclusion(id);
        // Most pauses of a long speech are not the end.
        let is_long = clip.duration() > LONG_SPEECH;
        Draft(tokio::spawn(async move {
            if is_long {
                tokio::time::sleep(DRAFT_DELAY).await;
            }
            let transcript = stt.transcribe(clip, hint).await?;
            if let Some(patience) = ending::patience(&transcript.text) {
                conclude(patience);
            }
            Ok(transcript)
        }))
    }

    async fn accept(&mut self, clip: AudioClip) -> bool {
        let accepted = match self.state {
            AssistantState::AwaitingConfirmation { .. } | AssistantState::FollowUp { .. } => true,
            _ if self.is_open() => true,
            _ => self.is_called(clip).await,
        };
        if accepted {
            if let Some(heard) = &mut self.heard {
                heard.accepted = true;
            }
            if self.state == AssistantState::Idle {
                self.enter(AssistantState::Listening);
                // While the person is still talking, so it costs no waiting.
                if self
                    .model_used
                    .is_none_or(|last| now() >= last + MODEL_STAYS)
                {
                    self.prepare_model();
                }
            }
        }
        accepted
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
            vocabulary: Arc::clone(&self.vocabulary),
        }
    }

    async fn on_utterance(&mut self, heard: &Heard, clip: AudioClip, draft: Option<Draft>) {
        self.overlap = None;
        self.unanswered = None;
        let previous = self.state;
        if !matches!(previous, AssistantState::AwaitingConfirmation { .. }) {
            self.enter(AssistantState::Transcribing);
        }
        let (request, was_named) = self.understand(clip, draft).await;
        // Without the name, a leftover of its own voice would become a request,
        // and it would talk to itself.
        let saying = self.voice.saying();
        let itself = self.is_open()
            && !was_named
            && (is_echo(&request, &saying)
                || (heard.overlaps && !takes_the_floor(&request, &saying)));

        match previous {
            AssistantState::AwaitingConfirmation { .. } => {
                self.on_reply(&request, heard.at).await;
            }
            AssistantState::FollowUp { .. }
                if itself || (is_noise(&request, true) && !was_named) =>
            {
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
            _ if self.is_open() && !was_named => {
                if itself || is_noise(&request, false) {
                    debug!("nothing was asked");
                    self.enter(AssistantState::Idle);
                } else {
                    self.on_request(&request).await;
                }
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

    /// What was said to stop the assistant from speaking. The name was already
    /// heard, but both voices overlapped, so the words may not be reliable.
    async fn on_interruption(&mut self, clip: AudioClip, draft: Option<Draft>) {
        self.enter(AssistantState::Transcribing);
        self.unnamed_requests = 0;
        let (request, was_named) = self.understand(clip, draft).await;
        let control = controls::recognize(&request);
        let is_meant = was_named || (self.is_open() && !is_noise(&request, false));
        if let Some(unanswered) = self.unanswered.take()
            && control.is_none()
        {
            // The person was not done, or only reacted to the silence.
            let whole = if is_meant {
                format!("{unanswered} {request}")
            } else {
                unanswered
            };
            self.on_request(whole.trim()).await;
        } else if self.is_open() && !is_meant {
            self.follow_up();
        } else if self.is_open() || was_named || control == Some(Control::Stop) {
            self.on_request(&request).await;
        } else {
            // It already did the most important, which was to be quiet.
            self.on_request("").await;
        }
    }

    /// The request, without the name, and whether the name was said.
    async fn understand(&mut self, clip: AudioClip, draft: Option<Draft>) -> (String, bool) {
        let started = now();
        let transcript = match draft {
            Some(mut draft) => (&mut draft.0)
                .await
                .unwrap_or_else(|error| Err(SttError::Failed(error.to_string()))),
            None => self.stt.transcribe(clip, self.hint(SttPass::Full)).await,
        };
        info!(waited = ?(now() - started), "request transcribed");
        let text = match transcript {
            Ok(transcript) => {
                // Languages without a voice are answered in Portuguese.
                self.language = if self.voice.speaks(&transcript.language) {
                    transcript.language
                } else {
                    Language::Portuguese
                };
                transcript.text
            }
            Err(error) => {
                error!(%error, "transcription failed");
                self.show_failure();
                String::new()
            }
        };
        self.unnamed(text)
    }

    /// Takes the name out of a request, and tells whether it was there.
    fn unnamed(&self, text: String) -> (String, bool) {
        let named = second_look(&self.config, &self.matcher).find(&text);
        let was_named = named.is_some();
        let request = match named {
            Some(found) if controls::closes_who_was_named(&found.request) => {
                "encerra o assistente".to_owned()
            }
            Some(found) => found.request,
            None => text,
        };
        (request, was_named)
    }

    async fn on_request(&mut self, request: &str) {
        self.enter(AssistantState::Thinking);
        let user = self.config.assistant.address_user_as.clone();
        if request.is_empty() {
            self.respond("Oi, pode falar.").await;
            return;
        }
        // The conversation may have ended while the microphone was in use.
        if self.history.ends_at().is_some_and(|end| now() >= end) {
            self.end_conversation();
        }
        match controls::recognize(request) {
            Some(Control::Rename { name }) => {
                self.direct(request, RenameTool::NAME, RenameTool::arguments(&name))
                    .await;
            }
            Some(Control::StopListening) => {
                self.say("Certo, microfone desligado.").await;
                self.capture.mute();
            }
            Some(Control::Quit) => {
                self.say("Até logo.").await;
                self.quitting = true;
            }
            Some(Control::Introduce) => {
                let is_feminine = self.config.tts.is_feminine();
                self.respond(&introduction(&user, is_feminine)).await;
            }
            Some(Control::Stop) => self.follow_up(),
            Some(Control::Remember { what }) => self.remember(what).await,
            Some(Control::ForgetLast) => self.forget_last().await,
            Some(Control::ForgetAbout { what }) => self.forget_about(&what).await,
            Some(Control::ForgetEverything) => {
                self.direct(request, ForgetEverythingTool::NAME, json!({}))
                    .await;
            }
            Some(Control::TellMemories) => self.tell_memories().await,
            Some(Control::NewConversation) => self.new_conversation().await,
            Some(Control::ResumeConversation { about }) => {
                self.resume_conversation(&about).await;
            }
            Some(Control::Pronounce { term, spoken }) => {
                let args = PronounceTool::arguments(&term, &spoken);
                self.direct(request, PronounceTool::NAME, args).await;
            }
            None => match commands::recognize(request) {
                Some(command) => {
                    let (tool, args) = tool_request(command);
                    self.direct(request, tool, args).await;
                }
                None => match research::query(request) {
                    Some(query) if self.agent.offers(WebSearch::NAME) => {
                        self.look_up(request, &query).await;
                    }
                    _ => self.converse(Turn::new(request)).await,
                },
            },
        }
    }

    /// Runs what fixed rules understood, without the model.
    async fn direct(&mut self, request: &str, name: &str, args: Value) {
        let call = ToolCall {
            tool: name.to_owned(),
            args: args.clone(),
        };
        let turn = Turn::with_call(request, call);
        match self.attempt(name, args).await {
            // Badly transcribed names are easier for the model, which knows what
            // is installed. Nothing was done yet.
            Attempt::Done(Report { result: Err(_), .. })
                if is_about_application(name) && !self.is_interrupted() =>
            {
                self.converse(Turn::new(request)).await;
            }
            Attempt::Done(report) => self.answer(turn, name, report).await,
            Attempt::NeedsConfirmation(pending) => {
                self.ask(pending, Request::Direct(turn)).await;
            }
        }
    }

    /// Searches before the model is consulted, which would only ask for it.
    async fn look_up(&mut self, request: &str, query: &str) {
        let args = json!({ "query": query });
        let call = ToolCall {
            tool: WebSearch::NAME.to_owned(),
            args: args.clone(),
        };
        let mut turn = Turn::with_call(request, call);
        if let Attempt::Done(report) = self.attempt(WebSearch::NAME, args).await {
            note(&mut turn, WebSearch::NAME, report.result);
        }
        if self.is_interrupted() {
            self.history.add(turn.close("Interrompido."), now());
        } else {
            self.converse(turn).await;
        }
    }

    /// Says the result of a direct request, which the model may need later.
    async fn answer(&mut self, mut turn: Turn, tool: &str, report: Report) {
        if self.agent.offers(tool) {
            note(&mut turn, tool, report.result);
            self.history.add(turn.close(&report.said), now());
        }
        if !self.is_interrupted() {
            self.respond(&report.said).await;
        }
    }

    /// Alternates between the model and the tools until there is an answer.
    async fn converse(&mut self, mut turn: Turn) {
        self.capture.set_mode(InputMode::Overhearing);
        // Said if the model fails after something was already done.
        let mut done = String::new();
        let trouble = loop {
            self.enter(AssistantState::Thinking);
            match self.agent.next(&mut turn) {
                Step::Call(ToolCall { tool, args }) => match self.attempt(&tool, args).await {
                    Attempt::Done(report) => {
                        if report.result.is_ok() {
                            done = report.said;
                        }
                        note(&mut turn, &tool, report.result);
                        if self.is_interrupted() {
                            self.history.add(turn.close("Interrompido."), now());
                            return;
                        }
                    }
                    Attempt::NeedsConfirmation(pending) => {
                        self.ask(pending, Request::Model(turn)).await;
                        return;
                    }
                },
                Step::Think => match self.think(&mut turn).await {
                    // Nobody heard an answer, so what comes next completes it.
                    Ok(None) if turn.is_untouched() && self.voice.saying().is_empty() => {
                        self.unanswered = Some(turn.request().to_owned());
                        return;
                    }
                    Ok(None) => {
                        let said = self.voice.saying();
                        let said = match said.trim() {
                            "" => "Interrompido.",
                            said => said,
                        };
                        self.history.add(turn.close(said), now());
                        return;
                    }
                    Ok(Some(Progress::Answered)) => {
                        self.history.add(turn.into_messages(), now());
                        self.listen_again().await;
                        self.follow_up();
                        return;
                    }
                    Ok(Some(Progress::Continue)) => {}
                    Ok(Some(Progress::Unfounded)) => break "Não consegui fazer isso",
                    Err(error) => {
                        error!(%error, "the model failed");
                        self.show_failure();
                        break match error {
                            ModelError::Unavailable(_) => {
                                "A inteligência local não está respondendo, \
                                 mas os comandos diretos continuam funcionando"
                            }
                            ModelError::ModelNotFound(_) => {
                                "O modelo de linguagem não está instalado, \
                                 mas os comandos diretos continuam funcionando"
                            }
                            ModelError::Remote(_) => {
                                "O modelo configurado roda fora deste computador, \
                                 então não vou usá-lo"
                            }
                            ModelError::InvalidResponse(_) => {
                                "A inteligência local falhou no meio da resposta"
                            }
                        };
                    }
                },
                Step::Confused => break "Não entendi bem o pedido. Pode dizer de outro jeito",
                Step::TooManyCalls => break "Parei no meio, porque o pedido tem passos demais",
            }
        };
        let text = if done.is_empty() {
            self.address(&format!("{trouble}."))
        } else {
            format!("{done} {}", self.address(&format!("{trouble}.")))
        };
        self.history.add(turn.close(&text), now());
        self.respond(&text).await;
    }

    /// Consults the model, speaking its answer while it is still being written.
    /// Returns nothing if it was interrupted.
    async fn think(&mut self, turn: &mut Turn) -> Result<Option<Progress>, ModelError> {
        let started = now();
        let system = self.instructions();
        let mut history = self.history.messages();
        history.extend(self.context(turn.request()).await.map(ChatMessage::System));
        let (speak, mut sentences) = mpsc::channel::<String>(SENTENCES);
        let (relay, texts) = mpsc::channel(1);
        let looks = self.looks();
        let (agent, voice, language) = (&self.agent, &self.voice, &self.language);
        let ears = Ears {
            events: &mut self.events,
            stt: self.stt.as_ref(),
            capture: &self.capture,
            overlap: &mut self.overlap,
            controls: &mut self.controls,
            open: !self.config.wake.name_required,
            deaf: self.is_remote,
            voice,
            looks,
        };
        let (state, status) = (&mut self.state, &self.status);
        let title = fold(&self.config.assistant.address_user_as);
        let relay = async move {
            let mut answered = false;
            while let Some(sentence) = sentences.recv().await {
                // The model sometimes leaves the title alone, after the answer,
                // or offers more help, which only makes it longer.
                let folded = fold(&sentence);
                let offers = answered && OFFERS.iter().any(|offer| folded.starts_with(offer));
                if folded == title || offers {
                    continue;
                }
                answered = true;
                if *state != AssistantState::Speaking {
                    info!(waited = ?(now() - started), "answer started");
                    *state = AssistantState::Speaking;
                    status.send_modify(|status| status.face = Face::Speaking);
                }
                if relay.send(sentence).await.is_err() {
                    break;
                }
            }
        };
        let think = tokio::time::timeout(MODEL_TIMEOUT, agent.think(system, history, turn, speak));
        let work = async { tokio::join!(think, relay, voice.say_all(texts, language)) };
        let outcome = tokio::select! {
            outcome = work => Ok(outcome),
            interruption = ears.interruption() => Err(interruption),
        };
        let (progress, (), spoken) = match outcome {
            Ok(outcome) => outcome,
            Err(interruption) => {
                self.interrupt(interruption);
                return Ok(None);
            }
        };
        if let Err(error) = spoken {
            error!(error = format!("{error:#}"), "could not speak");
        }
        let progress = progress
            .unwrap_or_else(|_| Err(ModelError::Unavailable("tempo esgotado".to_owned())))?;
        self.model_used = Some(now());
        Ok(Some(progress))
    }

    fn instructions(&self) -> String {
        let date = today().unwrap_or_else(|error| {
            warn!(%error, "could not tell the date");
            String::new()
        });
        prompt::system(&prompt::Context {
            name: &self.config.assistant.name,
            user: &self.config.assistant.address_user_as,
            is_feminine: self.config.tts.is_feminine(),
            language: match self.language {
                Language::English => "inglês",
                Language::Spanish => "espanhol",
                Language::Italian => "italiano",
                _ => "português do Brasil",
            },
            date: &date,
            online: self.agent.offers(WebSearch::NAME),
            background: &self.background,
        })
    }

    /// Loads the model in the background. Failing is not a problem yet: whoever
    /// needs it will find out.
    fn prepare_model(&mut self) {
        self.model_used = Some(now());
        let (agent, system) = (Arc::clone(&self.agent), self.instructions());
        tokio::spawn(async move {
            match agent.prepare(system).await {
                Ok(()) => info!("language model ready"),
                Err(error) => warn!(%error, "language model not ready"),
            }
        });
    }

    /// Finds out what a request would do and, if it is harmless, does it.
    async fn attempt(&mut self, name: &str, args: Value) -> Attempt {
        let Some(tool) = self.tools.get(name).cloned() else {
            error!(tool = name, "unknown tool");
            return Attempt::Done(self.failure());
        };
        let asked = args.clone();
        let decision = tokio::time::timeout(PREPARATION, propose(tool.as_ref(), args))
            .await
            .unwrap_or(Err(ToolError::TimedOut));
        Attempt::Done(match decision {
            Ok(Decision::Approved(action)) => self.execute(action, Stage::Allowed).await,
            Ok(Decision::NeedsConfirmation(pending)) => {
                return Attempt::NeedsConfirmation(pending);
            }
            Ok(Decision::Forbidden { reason }) => {
                self.record(&AuditEntry {
                    action: None,
                    tool: name,
                    args: &asked,
                    stage: Stage::Forbidden,
                    detail: Some(&reason),
                });
                let mut report = self.refusal(&reason);
                // Or the model asks whether the user is sure, for nothing.
                report.result = Err(format!(
                    "{reason}. Isto é proibido, e nenhuma confirmação muda isso: diga que não vai \
                     fazer, sem perguntar se ele tem certeza"
                ));
                report
            }
            // Nothing was done, because there was nothing to act on.
            Err(ToolError::Refused(reason)) => self.refusal(&reason),
            Err(error) => {
                error!(tool = name, %error, "could not prepare the action");
                self.failure()
            }
        })
    }

    fn refusal(&self, reason: &str) -> Report {
        let user = &self.config.assistant.address_user_as;
        Report {
            said: format!("Não deu, {user}: {}.", reason.trim_end_matches('.')),
            result: Err(reason.to_owned()),
        }
    }

    fn failure(&self) -> Report {
        self.show_failure();
        let user = &self.config.assistant.address_user_as;
        Report {
            said: format!("Não consegui concluir, {user}. Os detalhes estão no registro."),
            result: Err("a ação falhou".to_owned()),
        }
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

    async fn ask(&mut self, pending: PendingAction, request: Request) {
        let user = &self.config.assistant.address_user_as;
        let question = format!("{} Confirma, {user}?", pending.description());
        // Without hearing the whole question, nobody can answer it.
        match self.say(&question).await {
            Said::Heard => {}
            Said::Failed => {
                self.enter(AssistantState::Idle);
                return;
            }
            Said::Interrupted => {
                let (Request::Model(mut turn) | Request::Direct(mut turn)) = request;
                if self.agent.offers(pending.tool()) {
                    turn.failed(pending.tool(), "the user interrupted the question");
                    self.history.add(turn.close("Cancelado."), now());
                }
                return;
            }
        }
        self.asked_again = false;
        self.turn = Some(request);
        self.await_reply(pending.question_finished(now(), self.window()));
    }

    /// Short words are easily misheard. Asking once more is safer than guessing,
    /// and doing it only once keeps a television from prolonging the question.
    async fn ask_again(&mut self, awaiting: AwaitingAction) {
        self.asked_again = true;
        let user = &self.config.assistant.address_user_as;
        let word = &self.config.security.confirmation_words[0];
        let text = format!("Não entendi, {user}. Diga {word} ou cancela.");
        match self.say(&text).await {
            Said::Heard => self.await_reply(awaiting.question_repeated(now(), self.window())),
            Said::Failed => {
                self.turn = None;
                self.enter(AssistantState::Idle);
            }
            Said::Interrupted => {
                self.record_answer(&awaiting, Stage::Cancelled);
                self.forsake(&awaiting, "the user interrupted the question");
            }
        }
    }

    fn window(&self) -> Duration {
        let window = Duration::from_secs(self.config.security.confirmation_seconds);
        if self.is_remote {
            window + REMOTE_DELAY
        } else {
            window
        }
    }

    fn await_reply(&mut self, awaiting: AwaitingAction) {
        self.enter(AssistantState::AwaitingConfirmation {
            action_id: awaiting.id(),
            expires_at: awaiting.expires_at(),
        });
        self.pending = Some(awaiting);
        // Only what is said after the question answers it.
        self.heard = None;
        self.listening_since = now();
    }

    /// Keeps, for the model, that what was asked for was not done.
    fn forsake(&mut self, awaiting: &AwaitingAction, reason: &str) {
        let (tool, _) = awaiting.proposal();
        if let Some(Request::Model(mut turn) | Request::Direct(mut turn)) = self.turn.take()
            && self.agent.offers(tool)
        {
            turn.failed(tool, reason);
            self.history.add(turn.close("Cancelado."), now());
        }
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
            self.forsake(&awaiting, "the user did not confirm it in time");
        } else if reply == Reply::Cancel {
            self.record_answer(&awaiting, Stage::Cancelled);
            self.forsake(&awaiting, "the user cancelled it");
        }
        match awaiting.resolve(reply, heard_at) {
            Resolution::Approved(action) => {
                let tool = action.tool().to_owned();
                let report = self.execute(action, Stage::Confirmed).await;
                match self.turn.take() {
                    // Without anything to say, the computer is being turned off.
                    Some(Request::Model(mut turn))
                        if !report.said.is_empty() && !self.is_interrupted() =>
                    {
                        note(&mut turn, &tool, report.result);
                        self.converse(turn).await;
                    }
                    Some(Request::Model(turn) | Request::Direct(turn)) => {
                        self.answer(turn, &tool, report).await;
                    }
                    None => self.respond(&report.said).await,
                }
            }
            Resolution::Cancelled => {
                self.respond(&format!("Cancelado, {user}.")).await;
            }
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

    async fn execute(&mut self, action: ApprovedAction, approval: Stage) -> Report {
        let name = action.tool().to_owned();
        let Some(tool) = self.tools.get(&name).cloned() else {
            error!(tool = name, "unknown tool");
            return self.failure();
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
        if name == ForgetEverythingTool::NAME {
            self.stop_saving().await;
        }
        // Written before, because turning off the computer leaves no time after.
        if !self.record(&entry(approval, None)) && approval == Stage::Confirmed {
            return self.refusal("não consegui registrar a ação, então não a executei");
        }

        let context = ToolContext {
            timeout: tool.time_limit(),
            working_directory: PathBuf::from("/"),
        };
        let work = tokio::time::timeout(tool.time_limit(), tool.execute(action, context));
        // The others cannot be left half done, so nobody is listened to.
        let result = if tool.can_interrupt(&args) {
            self.capture.set_mode(InputMode::Overhearing);
            let looks = self.looks();
            let outcome = tokio::select! {
                result = work => Ok(result),
                interruption = self.ears(looks).interruption() => Err(interruption),
            };
            match outcome {
                Ok(result) => {
                    self.capture.set_mode(InputMode::Listening);
                    result
                }
                Err(interruption) => {
                    self.record(&entry(Stage::Cancelled, None));
                    self.interrupt(interruption);
                    return Report {
                        said: "Interrompido.".to_owned(),
                        result: Err("the user interrupted it".to_owned()),
                    };
                }
            }
        } else {
            work.await
        }
        .unwrap_or(Err(ToolError::TimedOut));
        match result {
            Ok(ToolOutcome::Verified { data }) => {
                info!(tool = name, "action completed");
                self.record(&entry(Stage::Verified, None));
                Report {
                    said: self.describe_success(&name, &data),
                    result: Ok(data),
                }
            }
            Ok(ToolOutcome::Unverified { mut data, reason }) => {
                warn!(tool = name, reason, "action not verified");
                self.record(&entry(Stage::Unverified, Some(&reason)));
                let said = match data["summary"].as_str() {
                    Some(summary) => self.address(summary),
                    None => "Fiz o pedido, mas não consegui verificar o resultado.".to_owned(),
                };
                if let Some(data) = data.as_object_mut() {
                    data.insert("verified".to_owned(), json!(false));
                }
                Report {
                    said,
                    result: Ok(data),
                }
            }
            Err(error) => {
                error!(tool = name, %error, "action failed");
                self.record(&entry(Stage::Failed, Some(&error.to_string())));
                match error {
                    ToolError::Refused(reason) => self.refusal(&reason),
                    _ => self.failure(),
                }
            }
        }
    }

    /// What to call the user, noting that it was said.
    fn title(&mut self) -> &str {
        self.last_title = Some(now());
        &self.config.assistant.address_user_as
    }

    /// Adds the user's title to a short answer, where it sounds natural and
    /// was not said for a while.
    fn address(&mut self, summary: &str) -> String {
        let recent = self
            .last_title
            .is_some_and(|last| now() < last + TITLE_INTERVAL);
        match summary.strip_suffix('.') {
            Some(sentence) if !recent && !sentence.contains(". ") => {
                format!("{sentence}, {}.", self.title())
            }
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
        if tool == ForgetEverythingTool::NAME {
            self.drop_conversation();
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
        if text.is_empty() || self.say(text).await != Said::Interrupted {
            self.follow_up();
        }
    }

    /// Stays available for a while without needing the name.
    fn follow_up(&mut self) {
        if self.unnamed_requests >= MAX_UNNAMED && !self.is_open() {
            self.unnamed_requests = 0;
            self.enter(AssistantState::Idle);
            return;
        }
        let window = Duration::from_secs(self.config.assistant.follow_up_seconds);
        self.enter(AssistantState::FollowUp {
            expires_at: now() + window,
        });
    }

    /// Speaks until the end or until someone calls.
    async fn say(&mut self, text: &str) -> Said {
        let previous = self.state;
        self.enter(AssistantState::Speaking);
        self.capture.set_mode(InputMode::Overhearing);
        let looks = self.looks();
        let ears = Ears {
            events: &mut self.events,
            stt: self.stt.as_ref(),
            capture: &self.capture,
            overlap: &mut self.overlap,
            controls: &mut self.controls,
            open: !self.config.wake.name_required,
            deaf: self.is_remote,
            voice: &self.voice,
            looks,
        };
        let outcome = tokio::select! {
            result = self.voice.say(text) => Ok(result),
            interruption = ears.interruption() => Err(interruption),
        };
        let said = match outcome {
            Ok(Ok(())) => Said::Heard,
            Ok(Err(error)) => {
                error!(error = format!("{error:#}"), "could not speak");
                self.show_failure();
                Said::Failed
            }
            Err(interruption) => {
                self.interrupt(interruption);
                return Said::Interrupted;
            }
        };
        self.listen_again().await;
        self.enter(previous);
        said
    }

    fn ears(&mut self, looks: [(SttHint, WakeMatcher); 2]) -> Ears<'_> {
        Ears {
            events: &mut self.events,
            stt: self.stt.as_ref(),
            capture: &self.capture,
            overlap: &mut self.overlap,
            controls: &mut self.controls,
            open: !self.config.wake.name_required,
            deaf: self.is_remote,
            voice: &self.voice,
            looks,
        }
    }

    fn looks(&self) -> [(SttHint, WakeMatcher); 2] {
        let careful = second_look(&self.config, &self.matcher);
        [
            (self.hint(SttPass::Wake), self.matcher.clone()),
            (self.hint(SttPass::CarefulWake), careful),
        ]
    }

    /// Goes quiet at once and pays attention to whoever called.
    fn interrupt(&mut self, interruption: Interruption) {
        self.voice.output.stop();
        info!("interrupted");
        self.capture.set_mode(InputMode::Listening);
        self.overlap = None;
        let (Called { id, at }, clip) = match interruption {
            Interruption::Called(called, clip) => (called, clip),
            Interruption::Hushed => {
                self.hushed = true;
                self.heard = None;
                self.listening_since = now();
                self.enter(AssistantState::Idle);
                return;
            }
            Interruption::Closed => {
                self.quitting = true;
                self.heard = None;
                self.enter(AssistantState::Idle);
                return;
            }
        };
        self.listening_since = at;
        self.heard = Some(Heard {
            id,
            at,
            accepted: true,
            interrupts: true,
            overlaps: false,
            rejected: false,
            draft: clip.map(|clip| self.draft(id, clip)),
        });
        self.enter(AssistantState::Listening);
    }

    /// Someone is still talking to the assistant, so it should not speak.
    fn is_interrupted(&self) -> bool {
        self.quitting || self.hushed || self.heard.as_ref().is_some_and(|heard| heard.interrupts)
    }

    /// What was captured until now may be the assistant itself, unless someone
    /// was already talking over its last words.
    async fn listen_again(&mut self) {
        if self.is_remote {
            return;
        }
        if let Some(Called { id, at }) = self.overlap.take().filter(|_| self.is_open()) {
            self.capture.set_mode(InputMode::Listening);
            self.listening_since = at;
            self.heard = Some(Heard {
                id,
                at,
                accepted: true,
                interrupts: false,
                overlaps: true,
                rejected: false,
                draft: None,
            });
            return;
        }
        self.capture.set_mode(InputMode::Paused);
        tokio::time::sleep(ECHO_TAIL).await;
        self.capture.set_mode(InputMode::Listening);
        self.heard = None;
        self.listening_since = now();
    }
}

fn is_about_application(tool: &str) -> bool {
    [OpenApplication::NAME, CloseApplication::NAME].contains(&tool)
}

/// "Sou a assistente pessoal do senhor Carlos."
fn introduction(user: &str, is_feminine: bool) -> String {
    let titles = ["senhora", "dona", "doutora"];
    let first = fold(user);
    let first = first.split(' ').next().unwrap_or_default();
    let of = if titles.contains(&first) { "da" } else { "do" };
    let the = if is_feminine { "a" } else { "o" };
    format!("Sou {the} assistente pessoal {of} {user}.")
}

/// Leaves the result of a tool where the model will see it.
fn note(turn: &mut Turn, tool: &str, result: Result<Value, String>) {
    match result {
        Ok(data) => turn.succeeded(tool, data),
        Err(reason) => turn.failed(tool, &reason),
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
