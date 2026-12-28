use super::*;
use crate::channels::{RemoteEvent, RemoteInput};

impl Room {
    async fn send_remote(&self, input: RemoteInput) -> mpsc::Receiver<RemoteEvent> {
        let (reply, events) = mpsc::channel(64);
        let request = RemoteRequest {
            input,
            continues: true,
            reply,
        };
        self.remote.send(request).await.unwrap();
        events
    }

    async fn write(&self, text: &str) -> Vec<String> {
        let events = self.send_remote(RemoteInput::Text(text.to_owned())).await;
        collect(events).await
    }
}

async fn collect(mut events: mpsc::Receiver<RemoteEvent>) -> Vec<String> {
    let mut all = Vec::new();
    while let Some(event) = events.recv().await {
        all.push(match event {
            RemoteEvent::Heard(text) => format!("heard {text}"),
            RemoteEvent::Say(text) => format!("say {text}"),
            RemoteEvent::Audio(_) => "audio".to_owned(),
            RemoteEvent::Silence => "silence".to_owned(),
            RemoteEvent::Done { confirm_seconds } => format!("done {confirm_seconds:?}"),
        });
    }
    all
}

#[tokio::test(start_paused = true)]
async fn the_answer_plays_where_it_was_asked() {
    let room = Room::open("remote-answer");
    let expected = [
        "heard conta uma piada",
        "say Entendi.",
        "audio",
        "done None",
    ];
    assert_eq!(room.write("Daemon, conta uma piada").await, expected);
    room.wait(1).await;
    assert_eq!(room.say("conta outra piada").await, ["Entendi."]);
    let modes = room.input.modes.lock().unwrap();
    assert_eq!(modes[..2], [InputMode::Paused, InputMode::Listening]);
}

#[tokio::test(start_paused = true)]
async fn speech_from_another_device_is_transcribed() {
    let room = Room::open("remote-speech");
    let (_, clip) = room.begin("conta uma piada").await;
    let events = room.send_remote(RemoteInput::Speech(clip)).await;
    assert_eq!(
        collect(events).await[..2],
        ["heard conta uma piada", "say Entendi."]
    );
}

#[tokio::test(start_paused = true)]
async fn risky_actions_are_confirmed_on_the_same_device() {
    let room = Room::open("remote-confirm");
    let asked = room.write("desliga o computador").await;
    assert!(asked.last().unwrap().starts_with("done Some("), "{asked:?}");
    assert!(room.done().is_empty());
    room.say("confirmo").await;
    assert!(room.done().is_empty());
    let answered = room.write("confirmo").await;
    assert_eq!(answered.last().unwrap(), "done None");
    assert_eq!(room.done().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_unanswered_question_expires_in_silence() {
    let room = Room::open("remote-expired");
    room.write("desliga o computador").await;
    room.wait(1).await;
    assert!(room.wait(60).await.is_empty());
    room.write("confirmo").await;
    assert!(room.done().is_empty());
    room.wait(1).await;
    assert_eq!(room.say("conta uma piada").await, ["Entendi."]);
}

#[tokio::test(start_paused = true)]
async fn another_device_does_not_answer_what_was_asked_here() {
    let room = Room::open("remote-other");
    room.say("desliga o computador").await;
    room.write("confirmo").await;
    assert!(room.done().is_empty());
}

#[tokio::test(start_paused = true)]
async fn an_answer_can_be_given_up() {
    let room = Room::open("remote-stop");
    *room.model.delay.lock().unwrap() = Duration::from_secs(20);
    let events = room
        .send_remote(RemoteInput::Text("conta uma piada".to_owned()))
        .await;
    room.wait(1).await;
    room.control(ControlCommand::Stop).await;
    let received = collect(events).await;
    assert_eq!(received, ["heard conta uma piada", "silence", "done None"]);
    *room.model.delay.lock().unwrap() = Duration::ZERO;
    assert_eq!(
        room.write("de papagaio").await[0],
        "heard conta uma piada de papagaio"
    );
    room.wait(1).await;
    assert_eq!(room.say("conta uma piada").await, ["Entendi."]);
}

#[tokio::test(start_paused = true)]
async fn who_leaves_does_not_hold_the_assistant() {
    let room = Room::open("remote-gone");
    drop(
        room.send_remote(RemoteInput::Text("conta uma piada".to_owned()))
            .await,
    );
    room.wait(2).await;
    assert_eq!(room.say("conta uma piada").await, ["Entendi."]);
}

impl Room {
    async fn speak(&self, text: &str) -> mpsc::Receiver<RemoteEvent> {
        let (_, clip) = self.begin(text).await;
        self.send_remote(RemoteInput::Speech(clip)).await
    }
}

#[tokio::test(start_paused = true)]
async fn an_unfinished_sentence_waits_for_the_rest() {
    let room = Room::open("remote-unfinished");
    let events = room.speak("coloca o volume em").await;
    room.wait(1).await;
    assert!(room.done().is_empty());
    room.control(ControlCommand::Stop).await;
    assert_eq!(
        collect(events).await,
        ["heard coloca o volume em", "done None"]
    );
    let answered = collect(room.speak("30%").await).await;
    assert_eq!(answered[0], "heard coloca o volume em 30%");
    assert_eq!(room.done().len(), 1);
}

#[tokio::test(start_paused = true)]
async fn an_unfinished_sentence_is_answered_after_a_while() {
    let room = Room::open("remote-patience");
    let events = room.speak("eu queria saber se").await;
    assert!(collect(events).await.contains(&"say Entendi.".to_owned()));
}

#[tokio::test(start_paused = true)]
async fn the_answer_is_not_taken_as_a_request() {
    let room = Room::open("remote-echo");
    room.model.says("Hoje vai fazer bastante sol em Curitiba.");
    collect(room.speak("me conta uma novidade").await).await;
    let echo = collect(room.speak("vai fazer bastante sol").await).await;
    assert_eq!(echo, ["heard ", "done None"]);
    room.wait(5).await;
    let again = collect(room.speak("vai fazer bastante sol").await).await;
    assert!(again.contains(&"say Entendi.".to_owned()), "{again:?}");
}
