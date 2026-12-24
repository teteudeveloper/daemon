use std::{fs, sync::Mutex};

use async_trait::async_trait;
use daemon_domain::{
    audio::{AudioError, AudioOutput},
    normalize::{Normalizer, SpeakableText},
    speech::{SttError, TextToSpeech, Transcript, TtsError, VoiceId},
};
use tokio::{sync::oneshot, task::JoinHandle};

use super::*;

/// The length of a clip selects, from a script, what was said in it.
#[derive(Default)]
struct FakeStt {
    script: Mutex<Vec<String>>,
}

#[async_trait]
impl SpeechToText for FakeStt {
    async fn transcribe(&self, audio: AudioClip, _: SttHint) -> Result<Transcript, SttError> {
        let text = self.script.lock().unwrap()[audio.samples().len()].clone();
        Ok(Transcript {
            text,
            language: Language::Portuguese,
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
    async fn synthesize(&self, text: &SpeakableText, _: &VoiceId) -> Result<AudioClip, TtsError> {
        self.said.lock().unwrap().push(text.as_str().to_owned());
        AudioClip::new(vec![0.0], 24_000).map_err(|error| TtsError::Failed(error.to_string()))
    }
}

struct FakeOutput;

#[async_trait]
impl AudioOutput for FakeOutput {
    async fn play(&self, _: AudioClip) -> Result<(), AudioError> {
        tokio::time::sleep(Duration::from_secs(1)).await;
        Ok(())
    }

    async fn drain(&self) -> Result<(), AudioError> {
        Ok(())
    }

    fn stop(&self) {}
}

#[derive(Default)]
struct FakeInput {
    modes: Mutex<Vec<InputMode>>,
    discarded: Mutex<Vec<UtteranceId>>,
}

impl AudioInput for FakeInput {
    fn set_mode(&self, mode: InputMode) {
        self.modes.lock().unwrap().push(mode);
    }

    fn discard(&self, id: UtteranceId) {
        self.discarded.lock().unwrap().push(id);
    }
}

/// A running assistant, with its clock under control.
struct Room {
    stt: Arc<FakeStt>,
    tts: Arc<FakeTts>,
    input: Arc<FakeInput>,
    events: mpsc::Sender<SpeechEvent>,
    controls: mpsc::Sender<ControlRequest>,
    config_file: PathBuf,
    service: JoinHandle<()>,
}

impl Room {
    fn new(test: &str) -> Self {
        let directory =
            std::env::temp_dir().join(format!("daemon-room-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        let config_file = directory.join("daemon.toml");
        let (stt, tts, input) = (
            Arc::new(FakeStt::default()),
            Arc::new(FakeTts::default()),
            Arc::new(FakeInput::default()),
        );
        let voice = Voice {
            normalizer: Normalizer::default(),
            tts: tts.clone(),
            output: Arc::new(FakeOutput),
            id: VoiceId("pm_alex".to_owned()),
        };
        let config = Config::parse("").unwrap();
        let mut orchestrator = Orchestrator::new(
            voice,
            stt.clone(),
            input.clone(),
            config,
            config_file.clone(),
        )
        .unwrap();
        let (events, mut event_queue) = mpsc::channel(32);
        let (controls, mut control_queue) = mpsc::channel(4);
        let service = tokio::spawn(async move {
            let _ = orchestrator.run(&mut event_queue, &mut control_queue).await;
        });
        Self {
            stt,
            tts,
            input,
            events,
            controls,
            config_file,
            service,
        }
    }

    /// Starts a sentence; the result finishes it.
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
        self.send(SpeechEvent::Opening { id, clip: opening }).await;
        self.send(SpeechEvent::Finished { id, clip }).await;
    }

    async fn send(&self, event: SpeechEvent) {
        self.events.send(event).await.unwrap();
    }

    /// Says a sentence and returns what was answered.
    async fn say(&self, text: &str) -> Vec<String> {
        let speech = self.begin(text).await;
        self.finish(speech).await;
        // Enough for the fake voice to speak, and less than any deadline.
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
    let said = room.say("Ô Daemon, abre o navegador").await;
    assert_eq!(said[0], "Entendi: abre o navegador.");
    let modes = room.input.modes.lock().unwrap();
    assert_eq!(*modes, [InputMode::Paused, InputMode::Listening]);
}

#[tokio::test(start_paused = true)]
async fn a_continuation_needs_no_name_for_a_while() {
    let room = Room::new("follow-up");
    assert_eq!(room.say("Daemon").await, ["Pois não, senhor Carlos?"]);
    assert_eq!(
        room.say("abre o navegador").await[0],
        "Entendi: abre o navegador."
    );
    room.wait(20).await;
    assert!(room.say("abre o navegador").await.is_empty());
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
    let said = room.wait(10).await;
    assert_eq!(said[0], "Não ouvi a confirmação, senhor Carlos.");
    room.say("Confirmo").await;
    assert_eq!(room.saved_name(), None);
}

#[tokio::test(start_paused = true)]
async fn an_answer_started_in_time_is_waited_for() {
    let room = Room::new("late");
    let speech = room.begin("Daemon, agora seu nome é Jarvis").await;
    room.finish(speech).await;
    // The question takes two seconds, and then the eight-second window opens.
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
