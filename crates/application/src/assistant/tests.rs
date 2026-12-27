use std::{
    collections::{HashMap, VecDeque},
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use async_trait::async_trait;
use daemon_config::Config;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
    audio::{AudioClip, AudioError, AudioOutput},
    language::Language,
    listening::{AudioInput, InputMode, SpeechEvent, UtteranceId},
    memory::MemoryStore,
    model::{ChatMessage, LanguageModel, ModelError, ModelEvent, ModelRequest, ToolCall},
    normalize::{Normalizer, SpeakableText},
    reminder::Notifier,
    speaker::{SpeakerError, SpeakerRecognizer, VoicePrint},
    speech::{
        SpeechToText, SttError, SttHint, SttPass, TextToSpeech, Transcript, TtsError, VoiceId,
    },
};
use daemon_ipc::{ControlCommand, Face, Status};
use daemon_memory::SqliteMemory;
use daemon_system::AuditLog;
use futures_util::{StreamExt, stream, stream::BoxStream};
use serde_json::{Value, json};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinHandle,
};

use super::*;
use crate::{
    agent::prompt::Background,
    channels::{ControlRequest, RemoteRequest},
    voice::Voice,
};

mod identity;
mod languages;
mod reminders;
mod remote;
mod routines;

const LONG: usize = 100_000;

#[derive(Default)]
struct FakeStt {
    script: Mutex<Vec<String>>,
    transcribed: Mutex<u32>,
}

#[async_trait]
impl SpeechToText for FakeStt {
    async fn transcribe(&self, audio: AudioClip, hint: SttHint) -> Result<Transcript, SttError> {
        *self.transcribed.lock().unwrap() += u32::from(hint.pass == SttPass::Full);
        let text = self.script.lock().unwrap()[audio.samples().len() % LONG].clone();
        let (language, text) = match text.strip_prefix("[en] ") {
            Some(text) => (Language::English, text.to_owned()),
            None => (Language::Portuguese, text),
        };
        Ok(Transcript {
            text,
            language,
            language_confidence: 1.0,
        })
    }
}

#[derive(Default)]
struct FakeTts {
    said: Mutex<Vec<String>>,
}

#[async_trait]
impl TextToSpeech for FakeTts {
    async fn synthesize(
        &self,
        text: &SpeakableText,
        voice: &VoiceId,
    ) -> Result<AudioClip, TtsError> {
        let said = match voice.0.as_str() {
            "pm_alex" => text.as_str().to_owned(),
            other => format!("[{other}] {}", text.as_str()),
        };
        self.said.lock().unwrap().push(said);
        AudioClip::new(vec![0.0], 24_000).map_err(|error| TtsError::Failed(error.to_string()))
    }
}

#[derive(Default)]
struct FakeOutput(Mutex<Vec<&'static str>>);

#[async_trait]
impl AudioOutput for FakeOutput {
    async fn play(&self, _: AudioClip) -> Result<(), AudioError> {
        tokio::time::sleep(Duration::from_secs(1)).await;
        Ok(())
    }

    async fn drain(&self) -> Result<(), AudioError> {
        Ok(())
    }

    fn stop(&self) {
        self.0.lock().unwrap().push("stop");
    }

    fn duck(&self, quiet: bool) {
        let entry = if quiet { "low" } else { "normal" };
        self.0.lock().unwrap().push(entry);
    }
}

#[derive(Default)]
struct FakeInput {
    modes: Mutex<Vec<InputMode>>,
    patience: Mutex<Duration>,
    discarded: Mutex<Vec<UtteranceId>>,
    concluded: Mutex<Vec<Duration>>,
}

impl AudioInput for FakeInput {
    fn set_mode(&self, mode: InputMode) {
        self.modes.lock().unwrap().push(mode);
    }

    fn set_patience(&self, patience: Duration) {
        *self.patience.lock().unwrap() = patience;
    }

    fn conclude(&self, _: UtteranceId, after: Duration) {
        self.concluded.lock().unwrap().push(after);
    }

    fn discard(&self, id: UtteranceId) {
        self.discarded.lock().unwrap().push(id);
    }
}

#[derive(Default)]
struct FakeModel {
    script: Mutex<VecDeque<Vec<ModelEvent>>>,
    asked: Mutex<Vec<ModelRequest>>,
    offline: Mutex<bool>,
    delay: Mutex<Duration>,
}

impl FakeModel {
    fn says(&self, text: &str) {
        self.plan(ModelEvent::TextDelta(text.to_owned()));
    }

    fn calls(&self, tool: &str, args: Value) {
        self.plan(ModelEvent::ToolCall(ToolCall {
            tool: tool.to_owned(),
            args,
        }));
    }

    fn plan(&self, event: ModelEvent) {
        self.script
            .lock()
            .unwrap()
            .push_back(vec![event, ModelEvent::Finished]);
    }
}

#[async_trait]
impl LanguageModel for FakeModel {
    async fn stream(
        &self,
        request: ModelRequest,
    ) -> Result<BoxStream<'static, ModelEvent>, ModelError> {
        if *self.offline.lock().unwrap() {
            return Err(ModelError::Unavailable("teste".to_owned()));
        }
        self.asked.lock().unwrap().push(request);
        let delay = *self.delay.lock().unwrap();
        tokio::time::sleep(delay).await;
        let events = self.script.lock().unwrap().pop_front().unwrap_or_else(|| {
            vec![
                ModelEvent::TextDelta("Entendi.".to_owned()),
                ModelEvent::Finished,
            ]
        });
        Ok(stream::iter(events).boxed())
    }
}

struct FakeTool {
    name: &'static str,
    done: Arc<Mutex<Vec<String>>>,
}

#[async_trait]
impl Tool for FakeTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: self.name.to_owned(),
            description: String::new(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": { "type": "string" },
                    "percent": { "type": "integer" },
                    "query": { "type": "string" },
                    "application": { "type": "string" },
                },
            }),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        if args["application"] == "ve esse code" {
            return Err(ToolError::Refused("não encontrei".to_owned()));
        }
        if args["query"] == "arquivo sumido" {
            return Err(ToolError::Refused("não encontrei sumido".to_owned()));
        }
        Ok(args)
    }

    fn assess(&self, args: &Value) -> Risk {
        match self.name {
            _ if args["percent"] == 100 => Risk::Forbidden {
                reason: "é alto demais".to_owned(),
            },
            "volume" | "open_application" | "web_search" => Risk::Safe,
            _ => Risk::Confirm {
                reason: "teste".to_owned(),
            },
        }
    }

    fn describe(&self, _: &Value) -> String {
        "Vou fazer algo arriscado.".to_owned()
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let args = action.into_args_for(self.name)?;
        if args["query"] == "falha" {
            return Err(ToolError::Refused("deu errado".to_owned()));
        }
        self.done
            .lock()
            .unwrap()
            .push(format!("{} {args}", self.name));
        Ok(ToolOutcome::Verified {
            data: serde_json::json!({ "summary": "Feito." }),
        })
    }
}

struct FakeSpeaker(Arc<Mutex<bool>>);

#[async_trait]
impl SpeakerRecognizer for FakeSpeaker {
    async fn print(&self, _: AudioClip) -> Result<VoicePrint, SpeakerError> {
        let values = if *self.0.lock().unwrap() {
            vec![0.0, 1.0]
        } else {
            vec![1.0, 0.0]
        };
        VoicePrint::new(values).ok_or_else(|| SpeakerError("teste".to_owned()))
    }
}

struct FakeNotifier(Arc<Mutex<Vec<String>>>);

impl Notifier for FakeNotifier {
    fn notify(&self, text: &str) {
        self.0.lock().unwrap().push(text.to_owned());
    }
}

struct Room {
    stt: Arc<FakeStt>,
    model: Arc<FakeModel>,
    memory: Arc<SqliteMemory>,
    tts: Arc<FakeTts>,
    input: Arc<FakeInput>,
    output: Arc<FakeOutput>,
    status: Arc<watch::Sender<Status>>,
    events: mpsc::Sender<SpeechEvent>,
    controls: mpsc::Sender<ControlRequest>,
    remote: mpsc::Sender<RemoteRequest>,
    config_file: PathBuf,
    done: Arc<Mutex<Vec<String>>>,
    notified: Arc<Mutex<Vec<String>>>,
    stranger: Arc<Mutex<bool>>,
    service: JoinHandle<()>,
}

impl Room {
    fn new(test: &str) -> Self {
        Self::with(test, "[wake]\nname_required = true")
    }

    fn open(test: &str) -> Self {
        Self::with(test, "")
    }

    fn with(test: &str, config: &str) -> Self {
        let directory =
            std::env::temp_dir().join(format!("daemon-room-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        fs::create_dir_all(&directory).unwrap();
        let config_file = directory.join("daemon.toml");
        let output = Arc::new(FakeOutput::default());
        let status = Arc::new(watch::Sender::default());
        let (stt, tts, input) = (
            Arc::new(FakeStt::default()),
            Arc::new(FakeTts::default()),
            Arc::new(FakeInput::default()),
        );
        let voice = Voice {
            normalizer: Normalizer::default(),
            tts: tts.clone(),
            output: output.clone(),
            voices: HashMap::from([
                (Language::Portuguese, VoiceId("pm_alex".to_owned())),
                (Language::English, VoiceId("am_michael".to_owned())),
            ]),
            said: Mutex::default(),
            yielding: watch::Sender::default(),
        };
        let mut config = Config::parse(config).unwrap();
        config.assistant.address_user_as = "senhor Carlos".to_owned();
        let model = Arc::new(FakeModel::default());
        let memory = Arc::new(SqliteMemory::new(directory.join("memory.db")));
        let done = Arc::new(Mutex::default());
        let tools = [
            "volume",
            "power",
            "trash_file",
            "open_application",
            "web_search",
        ]
        .map(|name| {
            Arc::new(FakeTool {
                name,
                done: Arc::clone(&done),
            }) as Arc<dyn Tool>
        });
        let (events, event_queue) = mpsc::channel(32);
        let (controls, control_queue) = mpsc::channel(4);
        let (remote, remote_queue) = mpsc::channel(1);
        let background = Background {
            profile: "Ele se chama Carlos.".to_owned(),
            ..Background::default()
        };
        let stranger = Arc::new(Mutex::new(false));
        let notified = Arc::new(Mutex::default());
        let mut assistant = Assistant::new(Parts {
            voice,
            stt: stt.clone(),
            input: input.clone(),
            events: event_queue,
            model: model.clone(),
            memory: memory.clone(),
            tools: tools.into(),
            audit: Arc::new(AuditLog::new(directory.join("audit.jsonl"))),
            config,
            config_file: config_file.clone(),
            dictionary: directory.join("pronunciation.toml"),
            status: status.clone(),
            controls: control_queue,
            remote: remote_queue,
            background,
            today: || daemon_system::Calendar::now().overview(),
            reminders: memory.clone(),
            notifier: Arc::new(FakeNotifier(Arc::clone(&notified))),
            clock: {
                let (start, base) = (now(), std::time::SystemTime::now());
                Arc::new(move || base + (now() - start))
            },
            speaker: Some(Arc::new(FakeSpeaker(Arc::clone(&stranger)))),
            voice_file: directory.join("voice.json"),
            muted_file: directory.join("muted"),
        })
        .unwrap();
        let service = tokio::spawn(async move {
            let _ = assistant.run().await;
        });
        Self {
            stt,
            model,
            memory,
            tts,
            input,
            output,
            status,
            events,
            controls,
            remote,
            config_file,
            done,
            notified,
            stranger,
            service,
        }
    }

    async fn begin(&self, text: &str) -> (UtteranceId, AudioClip) {
        let index = {
            let mut script = self.stt.script.lock().unwrap();
            script.push(text.to_owned());
            script.len() - 1
        };
        let id = UtteranceId(index as u64);
        self.send(SpeechEvent::Started { id, at: now() }).await;
        (id, AudioClip::new(vec![0.0; index], 16_000).unwrap())
    }

    async fn finish(&self, (id, clip): (UtteranceId, AudioClip)) {
        let opening = clip.clone();
        self.send(SpeechEvent::Opening {
            id,
            clip: opening,
            settled: false,
        })
        .await;
        self.send(SpeechEvent::Finished {
            id,
            clip,
            settled: false,
        })
        .await;
    }

    async fn send(&self, event: SpeechEvent) {
        self.events.send(event).await.unwrap();
    }

    async fn say(&self, text: &str) -> Vec<String> {
        let speech = self.begin(text).await;
        self.finish(speech).await;
        self.wait(6).await
    }

    async fn wait(&self, seconds: u64) -> Vec<String> {
        tokio::time::sleep(Duration::from_secs(seconds)).await;
        std::mem::take(&mut *self.tts.said.lock().unwrap())
    }

    async fn control(&self, command: ControlCommand) {
        let (done, finished) = oneshot::channel();
        self.controls.send((command, done)).await.unwrap();
        finished.await.unwrap();
    }

    fn done(&self) -> Vec<String> {
        std::mem::take(&mut *self.done.lock().unwrap())
    }

    fn audited(&self) -> Vec<String> {
        let file = self.config_file.with_file_name("audit.jsonl");
        fs::read_to_string(file)
            .unwrap_or_default()
            .lines()
            .map(|line| {
                let line: Value = serde_json::from_str(line).unwrap();
                format!("{} {}", line["tool"], line["stage"]).replace('"', "")
            })
            .collect()
    }

    async fn memories(&self) -> Vec<String> {
        let all = self.memory.permanent().await.unwrap();
        all.into_iter().map(|item| item.content).collect()
    }

    fn saved_name(&self) -> Option<String> {
        Config::load(&self.config_file)
            .ok()
            .map(|config| config.assistant.name)
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.service.abort();
        if let Some(directory) = self.config_file.parent() {
            let _ = fs::remove_dir_all(directory);
        }
    }
}

#[tokio::test(start_paused = true)]
async fn speech_without_the_name_is_erased() {
    let room = Room::new("ignored");
    assert!(room.say("Que horas são?").await.is_empty());
    assert_eq!(*room.input.discarded.lock().unwrap(), [UtteranceId(0)]);
}

#[tokio::test(start_paused = true)]
async fn the_name_and_the_request_come_together() {
    let room = Room::new("request");
    let said = room.say("Ô Daemon, conta uma piada").await;
    assert_eq!(said, ["Entendi."]);
    let asked = room.model.asked.lock().unwrap();
    assert_eq!(
        asked[0].messages.last(),
        Some(&ChatMessage::User("conta uma piada".to_owned()))
    );
    let modes = room.input.modes.lock().unwrap();
    let expected = [
        InputMode::Overhearing,
        InputMode::Paused,
        InputMode::Listening,
    ];
    assert_eq!(*modes, expected);
}

#[tokio::test(start_paused = true)]
async fn a_continuation_needs_no_name_for_a_while() {
    let room = Room::new("follow-up");
    assert_eq!(room.say("Daemon").await, ["Oi, pode falar."]);
    assert_eq!(room.say("conta uma piada").await, ["Entendi."]);
    room.wait(20).await;
    assert!(room.say("conta uma piada").await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_television_cannot_keep_the_conversation_going() {
    let room = Room::new("television");
    room.say("Daemon").await;
    let mut answers = 0;
    for _ in 0..10 {
        answers += usize::from(!room.say("e agora a previsão do tempo").await.is_empty());
    }
    assert_eq!(answers, 3);
}

#[tokio::test(start_paused = true)]
async fn renaming_takes_effect_after_the_confirmation() {
    let room = Room::new("rename");
    let question = room.say("Daemon, agora seu nome é Jarvis").await.join(" ");
    assert!(question.contains("Jarvis. Confirma"), "{question}");
    assert_eq!(room.saved_name(), None);

    let answer = room.say("Confirmo.").await.join(" ");
    assert!(
        answer.contains("Agora pode me chamar de Jarvis"),
        "{answer}"
    );
    assert_eq!(room.saved_name().as_deref(), Some("Jarvis"));

    room.wait(20).await;
    assert!(room.say("Daemon, oi").await.is_empty());
    assert!(!room.say("Jarvis, oi").await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn only_the_right_word_confirms() {
    let room = Room::new("confirm");
    room.say("Daemon, agora seu nome é Jarvis").await;
    let again = room.say("Sim").await.join(" ");
    assert!(again.contains("Diga confirmo ou cancela"), "{again}");
    let speech = room.begin("Tá bom").await;
    room.finish(speech).await;
    assert!(room.wait(1).await.is_empty());
    assert_eq!(room.saved_name(), None);
    let speech = room.begin("Não, cancela").await;
    room.finish(speech).await;
    assert_eq!(room.wait(4).await, ["Cancelado, senhor Carlos."]);
    room.say("Confirmo").await;
    assert_eq!(room.saved_name(), None);
}

#[tokio::test(start_paused = true)]
async fn a_misheard_confirmation_can_be_repeated() {
    let room = Room::new("misheard");
    room.say("Daemon, agora seu nome é Jarvis").await;
    room.say("Confira, amor").await;
    assert_eq!(room.saved_name(), None);
    room.say("Confirmo").await;
    assert_eq!(room.saved_name().as_deref(), Some("Jarvis"));
}

#[tokio::test(start_paused = true)]
async fn silence_cancels() {
    let room = Room::new("silence");
    room.say("Daemon, agora seu nome é Jarvis").await;
    let said = room.wait(18).await;
    assert_eq!(said[0], "Não ouvi a confirmação, senhor Carlos.");
    room.say("Confirmo").await;
    assert_eq!(room.saved_name(), None);
}

#[tokio::test(start_paused = true)]
async fn an_answer_started_in_time_is_waited_for() {
    let room = Room::new("late");
    let speech = room.begin("Daemon, agora seu nome é Jarvis").await;
    room.finish(speech).await;
    room.wait(9).await;
    let speech = room.begin("Confirmo").await;
    room.wait(3).await;
    room.finish(speech).await;
    room.wait(3).await;
    assert_eq!(room.saved_name().as_deref(), Some("Jarvis"));
}

#[tokio::test(start_paused = true)]
async fn speech_from_before_the_question_does_not_confirm() {
    let room = Room::new("early");
    let earlier = now();
    room.say("Daemon, agora seu nome é Jarvis").await;
    let (id, clip) = room.begin("Confirmo").await;
    room.send(SpeechEvent::Dropped { id }).await;
    room.send(SpeechEvent::Started { id, at: earlier }).await;
    room.finish((id, clip)).await;
    room.wait(2).await;
    assert_eq!(room.saved_name(), None);
}

#[tokio::test(start_paused = true)]
async fn muting_releases_the_microphone_until_it_is_undone() {
    let room = Room::new("mute");
    room.say("Daemon, para de ouvir").await;
    let last_mode = || *room.input.modes.lock().unwrap().last().unwrap();
    assert_eq!(last_mode(), InputMode::Released);
    assert!(room.say("Daemon, oi").await.is_empty());

    room.control(ControlCommand::Unmute).await;
    assert_eq!(last_mode(), InputMode::Listening);
    room.wait(1).await;
    assert!(!room.say("Daemon, oi").await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn safe_actions_run_at_once_and_are_recorded() {
    let room = Room::new("safe");
    assert_eq!(
        room.say("Daemon, aumenta o volume").await,
        ["Feito, senhor Carlos."]
    );
    assert_eq!(room.done(), [r#"volume {"action":"up"}"#]);
    assert_eq!(room.audited(), ["volume allowed", "volume verified"]);

    let refused = room.say("volume 100").await.join(" ");
    assert!(refused.contains("é alto demais"), "{refused}");
    assert!(room.done().is_empty());
    assert_eq!(room.audited()[2..], ["volume forbidden"]);
}

#[tokio::test(start_paused = true)]
async fn risky_actions_run_only_after_the_exact_word_and_only_once() {
    let room = Room::new("risky");
    let question = room.say("Daemon, desliga o computador").await.join(" ");
    assert!(question.contains("Confirma?"), "{question}");
    assert!(room.done().is_empty());
    room.say("Sim").await;
    assert!(room.done().is_empty());
    room.say("Confirmo").await;
    assert_eq!(room.done(), [r#"power {"action":"power_off"}"#]);
    room.say("Confirmo").await;
    assert!(room.done().is_empty());
    assert_eq!(room.audited(), ["power confirmed", "power verified"]);
}

#[tokio::test(start_paused = true)]
async fn unconfirmed_actions_never_run() {
    let room = Room::new("unconfirmed");
    room.say("Daemon, reinicia o computador").await;
    room.say("Não").await;
    room.say("Daemon, desliga o computador").await;
    room.wait(18).await;
    room.say("Daemon, confirmo").await;
    assert!(room.done().is_empty());
    assert_eq!(room.audited(), ["power cancelled", "power expired"]);
}

#[tokio::test(start_paused = true)]
async fn a_confirmation_does_not_reach_another_action() {
    let room = Room::new("another");
    room.say("Daemon, desliga o computador").await;
    room.say("apaga o arquivo nota").await;
    assert!(room.done().is_empty());
    room.say("Confirmo").await;
    assert_eq!(room.done(), [r#"power {"action":"power_off"}"#]);
}

#[tokio::test(start_paused = true)]
async fn a_confirmed_action_that_cannot_be_recorded_does_not_run() {
    let room = Room::new("unrecorded");
    fs::create_dir_all(room.config_file.with_file_name("audit.jsonl")).unwrap();
    room.say("Daemon, desliga o computador").await;
    let answer = room.say("Confirmo").await.join(" ");
    assert!(answer.contains("não a executei"), "{answer}");
    assert!(room.done().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_missing_target_is_explained() {
    let room = Room::new("missing");
    let answer = room.say("Daemon, apaga o arquivo sumido").await;
    assert_eq!(answer, ["Não deu, senhor Carlos: não encontrei sumido."]);
    assert!(room.done().is_empty() && room.audited().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_corrected_pronunciation_is_used_at_once() {
    let room = Room::new("pronounce");
    let question = room.say("Daemon, Steam se pronuncia istím").await.join(" ");
    assert!(question.contains("vou passar a dizer istím"), "{question}");
    let answer = room.say("Confirmo").await.join(" ");
    assert!(answer.contains("Aprendi a dizer istím"), "{answer}");
}

#[tokio::test(start_paused = true)]
async fn the_model_can_chain_tools() {
    let room = Room::new("chain");
    room.model.calls("volume", json!({ "action": "get" }));
    room.model
        .calls("volume", json!({ "action": "set", "percent": 20 }));
    room.model.says("Ajustei o volume, senhor Carlos.");
    let said = room.say("Daemon, deixa o som mais confortável").await;
    assert_eq!(said, ["Ajustei o volume, senhor Carlos."]);
    assert_eq!(
        room.done(),
        [
            r#"volume {"action":"get"}"#,
            r#"volume {"action":"set","percent":20}"#
        ]
    );
    assert_eq!(room.audited().len(), 4);
}

#[tokio::test(start_paused = true)]
async fn the_model_goes_on_after_a_confirmation() {
    let room = Room::new("resume");
    room.model.calls("trash_file", json!({ "query": "nota" }));
    room.model.calls("volume", json!({ "action": "up" }));
    room.model.says("Tudo pronto.");
    let question = room
        .say("Daemon, some com a nota e me deixa ouvir melhor")
        .await
        .join(" ");
    assert!(question.contains("Confirma?"), "{question}");
    assert!(room.done().is_empty());
    assert_eq!(room.say("Confirmo").await, ["Tudo pronto."]);
    assert_eq!(
        room.done(),
        [
            r#"trash_file {"query":"nota"}"#,
            r#"volume {"action":"up"}"#
        ]
    );
}

#[tokio::test(start_paused = true)]
async fn cancelling_ends_everything_the_model_had_planned() {
    let room = Room::new("abandon");
    room.model.calls("power", json!({ "action": "power_off" }));
    room.model.calls("volume", json!({ "action": "up" }));
    room.say("Daemon, já terminei por hoje").await;
    assert_eq!(room.say("Não").await, ["Cancelado, senhor Carlos."]);
    assert!(room.done().is_empty());
    assert_eq!(room.audited(), ["power cancelled"]);
}

#[tokio::test(start_paused = true)]
async fn the_title_is_not_spoken_alone() {
    let room = Room::new("title");
    room.model.says("É Canberra. Senhor Carlos.");
    let said = room.say("Daemon, qual a capital da Austrália?").await;
    assert_eq!(said, ["É Canberra."]);
}

#[tokio::test(start_paused = true)]
async fn the_model_cannot_confirm_by_itself() {
    let room = Room::new("self-confirm");
    room.model
        .calls("power", json!({ "action": "power_off", "confirmed": true }));
    room.model.says("Confirmo.");
    room.say("Daemon, já terminei por hoje").await;
    assert!(room.done().is_empty());

    room.model.says("Desliguei o computador.");
    room.model
        .says("O computador já foi. Desliguei o computador.");
    let said = room.say("Daemon, já terminei por hoje").await.join(" ");
    assert!(!said.contains("Desliguei"), "{said}");
    assert!(said.contains("Não consegui fazer isso"), "{said}");
    assert!(room.done().is_empty());
}

#[tokio::test(start_paused = true)]
async fn commands_work_without_the_model() {
    let room = Room::new("offline");
    *room.model.offline.lock().unwrap() = true;
    let said = room.say("Daemon, conta uma piada").await.join(" ");
    assert!(said.contains("não está respondendo"), "{said}");
    assert_eq!(room.say("aumenta o volume").await, ["Feito."]);
    assert_eq!(room.done(), [r#"volume {"action":"up"}"#]);
}

#[tokio::test(start_paused = true)]
async fn the_model_knows_what_was_done_before() {
    let room = Room::new("history");
    room.say("Daemon, aumenta o volume").await;
    room.say("conta uma piada").await;
    let messages = room.model.asked.lock().unwrap()[0].messages.clone();
    assert!(matches!(&messages[0], ChatMessage::System(text) if text.contains("Daemon")));
    assert_eq!(
        messages[1],
        ChatMessage::User("aumenta o volume".to_owned())
    );
    assert!(matches!(&messages[3], ChatMessage::ToolResult { tool, .. } if tool == "volume"));

    room.wait(700).await;
    room.say("Daemon, conta outra").await;
    assert_eq!(room.model.asked.lock().unwrap()[1].messages.len(), 2);
}

#[tokio::test(start_paused = true)]
async fn the_transcription_starts_at_the_pause() {
    let room = Room::new("early-transcription");
    let transcribed = || *room.stt.transcribed.lock().unwrap();
    for settled in [true, false] {
        let before = transcribed();
        let (id, clip) = room.begin("Daemon, aumenta o volume").await;
        room.send(SpeechEvent::Paused {
            id,
            clip: clip.clone(),
        })
        .await;
        room.wait(2).await;
        assert_eq!(transcribed() - before, 1);
        room.send(SpeechEvent::Opening {
            id,
            clip: clip.clone(),
            settled,
        })
        .await;
        room.send(SpeechEvent::Finished { id, clip, settled }).await;
        room.wait(20).await;
        assert_eq!(transcribed() - before, if settled { 1 } else { 2 });
        assert_eq!(room.done(), [r#"volume {"action":"up"}"#]);
    }
}

#[tokio::test(start_paused = true)]
async fn a_pause_does_not_reject_what_comes_next() {
    let room = Room::new("late-name");
    let (id, clip) = room.begin("É...").await;
    room.send(SpeechEvent::Paused { id, clip }).await;
    let (_, clip) = room.begin("É... Daemon, aumenta o volume").await;
    room.finish((UtteranceId(1), clip)).await;
    room.wait(6).await;
    assert_eq!(room.done().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn the_first_words_can_only_help() {
    let room = Room::new("glimpse");
    for first in ["Daemon, aumenta", "É que o"] {
        let (id, clip) = room.begin(first).await;
        room.send(SpeechEvent::Glimpse { id, clip }).await;
        let (_, clip) = room.begin("Daemon, aumenta o volume").await;
        room.finish((UtteranceId(id.0 + 1), clip)).await;
        room.wait(20).await;
        assert_eq!(room.done().len(), 1, "{first}");
    }
}

#[tokio::test(start_paused = true)]
async fn memories_are_kept_and_forgotten_by_voice() {
    let room = Room::new("remember");
    let said = room
        .say("Daemon, lembra que eu prefiro café sem açúcar")
        .await;
    assert_eq!(said, ["Certo, senhor Carlos.", "Vou lembrar."]);
    assert_eq!(room.memories().await, ["eu prefiro café sem açúcar"]);

    let told = room.say("o que você sabe sobre mim?").await.join(" ");
    assert!(told.contains("eu prefiro café sem açúcar"), "{told}");
    room.say("Daemon, qual café você recomenda?").await;
    let messages = room.model.asked.lock().unwrap()[0].messages.clone();
    let context = &messages[messages.len() - 2];
    assert!(
        matches!(context, ChatMessage::System(text) if text.contains("eu prefiro café sem açúcar"))
    );

    room.say("esquece isso").await;
    assert!(room.memories().await.is_empty());
    room.say("Daemon, qual café você recomenda?").await;
    let asked = room.model.asked.lock().unwrap();
    let messages = format!("{:?}", asked[1].messages);
    assert!(!messages.contains("açúcar"), "{messages}");
}

#[tokio::test(start_paused = true)]
async fn secrets_are_refused_with_an_explanation() {
    let room = Room::new("secret");
    let said = room
        .say("Daemon, lembra que a senha do banco é batata")
        .await
        .join(" ");
    assert!(said.contains("não guardei"), "{said}");
    assert!(room.memories().await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_newer_fact_replaces_the_older_one() {
    let room = Room::new("outdated");
    room.say("Daemon, lembra que eu moro em Recife").await;
    room.model.says(r#"{"outdated": 1}"#);
    let said = room
        .say("Daemon, lembra que eu moro em Natal")
        .await
        .join(" ");
    assert!(said.contains("no lugar de"), "{said}");
    assert_eq!(room.memories().await, ["eu moro em Natal"]);
}

#[tokio::test(start_paused = true)]
async fn erasing_everything_needs_a_confirmation() {
    let room = Room::new("erase");
    room.say("Daemon, lembra que eu moro em Recife").await;
    let question = room.say("apaga todas as memórias").await.join(" ");
    assert!(question.contains("Confirma"), "{question}");
    room.say("Sim").await;
    assert_eq!(room.memories().await.len(), 1);
    room.say("Confirmo").await;
    assert!(room.memories().await.is_empty());
    assert_eq!(
        room.audited(),
        ["forget_everything confirmed", "forget_everything verified"]
    );
}

#[tokio::test(start_paused = true)]
async fn a_conversation_is_summarized_when_it_ends_and_can_be_resumed() {
    let room = Room::new("resume-conversation");
    room.say("Daemon, me ajuda com a viagem, eu prefiro hotel na praia")
        .await;
    room.model.says(
        r#"{"keep": true, "topic": "Viagem", "summary": "Escolher um hotel.",
            "notes": ["reservar o hotel"],
            "facts": ["eu prefiro hotel na praia", "o usuário é rico"]}"#,
    );
    room.wait(700).await;
    assert_eq!(room.memories().await, ["eu prefiro hotel na praia"]);

    room.say("Daemon, conta uma piada").await;
    let last = || format!("{:?}", room.model.asked.lock().unwrap().last().unwrap());
    assert!(!last().contains("reservar o hotel"), "{}", last());

    room.model
        .says(r#"{"keep": false, "topic": "", "summary": "", "notes": [], "facts": []}"#);
    let said = room.say("continua a conversa sobre a viagem").await;
    assert_eq!(said, ["Retomando, senhor Carlos.", "Escolher um hotel."]);
    room.say("o que falta fazer?").await;
    assert!(last().contains("reservar o hotel") && last().contains("Escolher um hotel."));
}

#[tokio::test(start_paused = true)]
async fn the_answer_comes_in_the_language_of_the_question() {
    let room = Room::new("english");
    room.model
        .says(r#"{"text": "quanta bateria tem o meu carro?"}"#);
    room.model.says("It is 25%.");
    let said = room
        .say("[en] Daemon, how full is the battery of my car?")
        .await;
    assert_eq!(said, ["[am_michael] It is 25 percent."]);
    let asked = format!("{:?}", room.model.asked.lock().unwrap()[1].messages);
    assert!(asked.contains("Fale inglês"), "{asked}");

    assert_eq!(room.say("Daemon, conta uma piada").await, ["Entendi."]);
}

impl Room {
    async fn long_answer(&self) {
        self.model.says(&format!(
            "Segunda frase. Terceira frase. {}Última frase.",
            "E mais uma. ".repeat(6)
        ));
        let speech = self.begin("Daemon, conta uma história").await;
        self.finish(speech).await;
        tokio::time::sleep(Duration::from_millis(1_500)).await;
        self.output.0.lock().unwrap().clear();
    }

    fn played(&self) -> Vec<&'static str> {
        std::mem::take(&mut *self.output.0.lock().unwrap())
    }
}

#[tokio::test(start_paused = true)]
async fn the_name_and_stop_silence_the_answer_at_once() {
    let room = Room::new("interrupt");
    room.long_answer().await;
    let (id, clip) = room.begin("Daemon, para").await;
    room.send(SpeechEvent::Paused {
        id,
        clip: clip.clone(),
    })
    .await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(room.played().starts_with(&["low", "normal", "stop"]));
    let before = room.tts.said.lock().unwrap().len();
    room.finish((id, clip)).await;
    room.wait(20).await;
    assert!(before < 9, "{before}");
    assert!(room.tts.said.lock().unwrap().is_empty());

    assert_eq!(room.say("Daemon, conta uma piada").await, ["Entendi."]);
}

#[tokio::test(start_paused = true)]
async fn an_interruption_can_bring_another_request() {
    let room = Room::new("interrupt-request");
    room.long_answer().await;
    let said = room.say("Daemon, volume 30").await;
    assert!(
        said.contains(&"Feito, senhor Carlos.".to_owned()),
        "{said:?}"
    );
    assert_eq!(room.done(), [r#"volume {"action":"set","percent":30}"#]);
}

#[tokio::test(start_paused = true)]
async fn the_own_voice_and_other_people_do_not_interrupt() {
    let room = Room::new("own-voice");
    room.long_answer().await;
    for heard in [
        "e a previsão do tempo",
        "Daemon segunda frase terceira frase",
    ] {
        let speech = room.begin(heard).await;
        room.finish(speech).await;
    }
    let said = room.wait(20).await;
    assert_eq!(said.last().unwrap(), "Última frase.");
    let played = room.played();
    assert!(!played.contains(&"stop"), "{played:?}");
    assert_eq!(played.last(), Some(&"normal"));
}

#[tokio::test(start_paused = true)]
async fn an_interrupted_question_confirms_nothing() {
    let room = Room::new("interrupt-question");
    let speech = room.begin("Daemon, desliga o computador").await;
    room.finish(speech).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    room.say("Daemon, confirmo").await;
    room.say("confirmo").await;
    assert!(room.done().is_empty());
}

#[tokio::test(start_paused = true)]
async fn the_indicator_follows_the_conversation() {
    let room = Room::new("indicator");
    let face = || room.status.borrow().face;
    room.wait(1).await;
    assert_eq!(face(), Face::Idle);
    let speech = room.begin("Daemon, desliga o computador").await;
    room.finish(speech).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(face(), Face::Speaking);
    room.wait(4).await;
    assert_eq!(face(), Face::Confirming);
    room.say("cancela").await;
    assert_eq!(face(), Face::Listening);
    room.wait(10).await;
    assert_eq!(face(), Face::Idle);

    *room.model.offline.lock().unwrap() = true;
    room.say("Daemon, conta uma piada").await;
    assert_eq!(room.status.borrow().errors, 1);
    room.control(ControlCommand::Mute).await;
    assert_eq!(face(), Face::Muted);
}

#[tokio::test(start_paused = true)]
async fn opening_the_application_makes_it_answer() {
    let room = Room::new("greet");
    room.control(ControlCommand::Mute).await;
    room.control(ControlCommand::Greet).await;
    let said = room.wait(1).await;
    assert_eq!(said[0], "Olá, senhor Carlos.");
    assert_eq!(room.say("conta uma piada").await, ["Entendi."]);
}

#[tokio::test(start_paused = true)]
async fn an_open_conversation_needs_no_name() {
    let room = Room::open("open");
    assert_eq!(room.say("conta uma piada").await, ["Entendi."]);
    room.wait(60).await;
    room.say("aumenta o volume").await;
    assert_eq!(room.done(), [r#"volume {"action":"up"}"#]);
    room.say("Daemon, aumenta o volume").await;
    assert_eq!(room.done().len(), 1);
    for _ in 0..5 {
        assert_eq!(room.say("conta uma piada").await, ["Entendi."]);
    }
}

#[tokio::test(start_paused = true)]
async fn noises_are_not_answered() {
    let room = Room::open("noises");
    for noise in [
        "",
        "Hum.",
        "Obrigado.",
        "Legendas pela comunidade Amara.org",
    ] {
        assert!(room.say(noise).await.is_empty(), "{noise}");
    }
    assert_eq!(room.status.borrow().face, Face::Idle);
    assert!(room.model.asked.lock().unwrap().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_open_conversation_still_asks_for_the_exact_word() {
    let room = Room::open("open-risky");
    room.say("desliga o computador").await;
    room.say("sim").await;
    assert!(room.done().is_empty());
    room.say("confirmo").await;
    assert_eq!(room.done().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn whoever_takes_the_floor_is_heard() {
    let room = Room::open("open-interrupt");
    room.long_answer().await;
    let speech = room.begin("aham").await;
    room.finish(speech).await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!room.played().contains(&"stop"));
    room.say("espera, coloca o volume em 30").await;
    assert!(room.played().contains(&"stop"));
}

#[tokio::test(start_paused = true)]
async fn a_click_only_stops_the_hearing() {
    let room = Room::open("click");
    let status = || *room.status.borrow();
    let last_mode = || *room.input.modes.lock().unwrap().last().unwrap();
    let muted = room.config_file.with_file_name("muted");
    room.long_answer().await;
    let speech = room.begin("espera, coloca o volume em 30").await;
    room.control(ControlCommand::Toggle).await;
    room.finish(speech).await;
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!((status().face, status().muted), (Face::Speaking, true));
    assert_eq!(last_mode(), InputMode::Released);
    assert!(muted.exists());

    let said = room.wait(20).await;
    assert_eq!(said.last().unwrap(), "Última frase.");
    assert!(!room.played().contains(&"stop") && room.done().is_empty());
    assert_eq!(status().face, Face::Muted);
    assert_eq!(last_mode(), InputMode::Released);
    assert!(room.say("conta uma piada").await.is_empty());

    room.control(ControlCommand::Toggle).await;
    assert!(room.wait(3).await.is_empty() && !muted.exists());
    assert_eq!((status().face, status().muted), (Face::Idle, false));
    assert_eq!(last_mode(), InputMode::Listening);
    assert_eq!(room.say("conta uma piada").await, ["Entendi."]);
}

#[tokio::test(start_paused = true)]
async fn the_microphone_can_come_back_during_the_answer() {
    let room = Room::open("click-twice");
    room.long_answer().await;
    room.control(ControlCommand::Toggle).await;
    room.control(ControlCommand::Toggle).await;
    let last_mode = || *room.input.modes.lock().unwrap().last().unwrap();
    assert_eq!(last_mode(), InputMode::Overhearing);
    room.say("espera, coloca o volume em 30").await;
    assert!(room.played().contains(&"stop"));
}

#[tokio::test(start_paused = true)]
async fn what_was_asked_before_the_click_is_answered() {
    let room = Room::open("click-after-asking");
    let speech = room.begin("conta uma piada").await;
    let (id, clip) = speech.clone();
    room.send(SpeechEvent::Paused { id, clip }).await;
    room.control(ControlCommand::Mute).await;
    room.finish(speech).await;
    assert_eq!(room.wait(6).await, ["Entendi."]);
    assert_eq!(room.status.borrow().face, Face::Muted);
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_question_expires_without_the_microphone() {
    let room = Room::open("click-question");
    room.say("desliga o computador").await;
    room.control(ControlCommand::Mute).await;
    assert_eq!(room.status.borrow().face, Face::Confirming);
    let said = room.wait(20).await.join(" ");
    assert!(said.contains("Não ouvi a confirmação"), "{said}");
    assert_eq!(room.status.borrow().face, Face::Muted);
    assert!(room.done().is_empty());
}

#[tokio::test(start_paused = true)]
async fn whoever_goes_on_talking_completes_the_request() {
    let room = Room::open("goes-on");
    *room.model.delay.lock().unwrap() = Duration::from_secs(2);
    for (more, expected) in [
        ("em Natal", "quero viajar em julho em Natal"),
        ("aham", "quero viajar em julho"),
    ] {
        let speech = room.begin("quero viajar em julho").await;
        room.finish(speech).await;
        room.wait(1).await;
        assert_eq!(room.say(more).await, ["Entendi."]);
        let asked = std::mem::take(&mut *room.model.asked.lock().unwrap());
        assert_eq!(
            asked.last().unwrap().messages.last(),
            Some(&ChatMessage::User(expected.to_owned()))
        );
        room.wait(20).await;
    }
    let speech = room.begin("quero viajar em julho").await;
    room.finish(speech).await;
    room.wait(1).await;
    assert!(room.say("para").await.is_empty());
}

#[tokio::test(start_paused = true)]
async fn talking_over_the_last_words_is_heard() {
    let room = Room::open("overlap");
    for (text, answers) in [("e quanto custa a passagem", 1), ("frase", 0)] {
        let speech = room.begin("conta uma piada").await;
        room.finish(speech).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
        let speech = room.begin(text).await;
        assert_eq!(room.wait(2).await, ["Entendi."]);
        room.finish(speech).await;
        assert_eq!(room.wait(6).await.len(), answers, "{text}");
        room.wait(20).await;
    }
}

#[tokio::test(start_paused = true)]
async fn it_waits_longer_for_a_request_than_for_a_confirmation() {
    let room = Room::open("patience");
    let patience = || *room.input.patience.lock().unwrap();
    room.say("desliga o computador").await;
    assert_eq!(patience(), Duration::from_millis(700));
    room.say("cancela").await;
    assert_eq!(patience(), Duration::from_secs(3));
}

#[tokio::test(start_paused = true)]
async fn it_introduces_itself_and_can_be_closed_by_voice() {
    let room = Room::open("introduce");
    assert_eq!(
        room.say("Quem é você?").await,
        ["Sou a assistente pessoal do senhor Carlos."]
    );
    room.say("fecha o").await;
    assert!(!room.service.is_finished());
    assert_eq!(room.say("fecha o Daemon").await, ["Até logo."]);
    assert!(room.service.is_finished());
}

#[tokio::test(start_paused = true)]
async fn the_model_knows_who_the_user_is() {
    let room = Room::open("profile");
    room.say("conta uma piada").await;
    let asked = format!("{:?}", room.model.asked.lock().unwrap()[0].messages);
    assert!(asked.contains("Ele se chama Carlos."), "{asked}");
}

#[tokio::test(start_paused = true)]
async fn the_model_finds_out_which_application_was_meant() {
    let room = Room::open("misheard-application");
    let args = json!({ "application": "Visual Studio Code" });
    room.model.calls("open_application", args);
    room.model.says("Abri.");
    assert_eq!(room.say("abre o vê esse code").await, ["Abri."]);
    assert_eq!(
        room.done(),
        [r#"open_application {"application":"Visual Studio Code"}"#]
    );
}

#[tokio::test(start_paused = true)]
async fn it_does_not_talk_to_itself() {
    let room = Room::open("itself");
    room.model.says("Gramado é um ótimo destino em julho.");
    room.say("onde eu passo as férias?").await;
    assert!(room.say("um ótimo destino em julho").await.is_empty());
    assert_eq!(room.say("e em agosto, vale a pena?").await, ["Entendi."]);
}

#[tokio::test(start_paused = true)]
async fn offers_of_more_help_are_left_out() {
    let room = Room::open("offers");
    room.model.says("É Canberra. Se quiser, posso contar mais.");
    let said = room.say("qual a capital da Austrália?").await;
    assert_eq!(said, ["É Canberra."]);
}

#[tokio::test(start_paused = true)]
async fn the_words_tell_how_long_to_wait() {
    let room = Room::open("ending");
    for (text, waits) in [
        ("Que horas são?", 1),
        ("Eu queria saber se", 0),
        ("Eu gosto muito de café", 1),
    ] {
        let (id, clip) = room.begin(text).await;
        room.send(SpeechEvent::Paused { id, clip }).await;
        room.wait(1).await;
        let concluded = std::mem::take(&mut *room.input.concluded.lock().unwrap());
        assert_eq!(concluded.len(), waits, "{text}");
        assert!(concluded.iter().all(|wait| *wait < Duration::from_secs(1)));
        room.send(SpeechEvent::Dropped { id }).await;
    }
}

#[tokio::test(start_paused = true)]
async fn it_does_not_start_over_someone() {
    let room = Room::open("give-way");
    *room.model.delay.lock().unwrap() = Duration::from_secs(1);
    let speech = room.begin("conta uma piada").await;
    room.finish(speech).await;
    room.wait(0).await;
    tokio::time::sleep(Duration::from_millis(900)).await;
    let (id, clip) = room.begin("aham").await;
    tokio::time::sleep(Duration::from_secs(3)).await;
    assert_eq!(room.status.borrow().face, Face::Speaking);
    assert!(room.played().ends_with(&["low"]));
    room.send(SpeechEvent::Paused { id, clip }).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(room.status.borrow().face, Face::Speaking);
    room.wait(2).await;
    assert_eq!(room.status.borrow().face, Face::Listening);
    assert!(!room.played().contains(&"stop"));
}

#[tokio::test(start_paused = true)]
async fn recent_things_are_searched_before_answering() {
    let room = Room::open("research");
    assert_eq!(room.say("Quanto tá o dólar hoje?").await, ["Entendi."]);
    assert_eq!(
        room.done(),
        [r#"web_search {"query":"Quanto tá o dólar hoje"}"#]
    );

    room.model
        .calls("open_application", json!({ "application": "x" }));
    room.model
        .calls("web_search", json!({ "query": "segredo" }));
    room.say("Quanto tá o euro hoje?").await;
    assert_eq!(
        room.done(),
        [r#"web_search {"query":"Quanto tá o euro hoje"}"#]
    );

    room.say("conta uma piada").await;
    let asked = room.model.asked.lock().unwrap();
    let kept = format!("{:?}", asked.last().unwrap().messages);
    assert!(
        kept.contains("already used") && !kept.contains("Feito."),
        "{kept}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_failed_command_is_not_asked_again() {
    let room = Room::open("failed-command");
    room.model.calls("trash_file", json!({ "query": "falha" }));
    room.model.calls("trash_file", json!({ "query": "falha" }));
    room.model.says("Não consegui apagar.");
    room.say("some com a nota").await;
    let said = room.say("confirmo").await.join(" ");
    assert!(said.contains("Não consegui apagar"), "{said}");
    assert!(!said.contains("Confirma"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn an_answer_that_starts_with_the_end_of_the_question_counts() {
    let room = Room::open("eager");
    let speech = room.begin("desliga o computador").await;
    room.finish(speech).await;
    tokio::time::sleep(Duration::from_millis(1_500)).await;
    let speech = room.begin("confirmo").await;
    tokio::time::sleep(Duration::from_millis(2_500)).await;
    room.finish(speech).await;
    room.wait(2).await;
    assert_eq!(room.done().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn a_late_confirmation_is_explained() {
    let room = Room::open("nothing-pending");
    let said = room.say("confirmo").await.join(" ");
    assert!(said.contains("nada esperando confirmação"), "{said}");
}

#[tokio::test(start_paused = true)]
async fn it_keeps_asking_for_the_word() {
    let room = Room::open("yes-yes");
    room.say("desliga o computador").await;
    for _ in 0..2 {
        let said = room.say("sim").await.join(" ");
        assert!(said.contains("Diga confirmo ou cancela"), "{said}");
    }
    room.say("sim, confirmo").await;
    assert_eq!(room.done().len(), 1);
}
