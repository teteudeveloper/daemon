use std::os::unix::fs::PermissionsExt;

use super::*;

impl Room {
    async fn talk(&self, text: &str) -> Vec<String> {
        let (id, _) = self.begin(text).await;
        let index = usize::try_from(id.0).unwrap();
        let clip = AudioClip::new(vec![0.0; index + LONG], 16_000).unwrap();
        self.finish((id, clip)).await;
        self.wait(6).await
    }

    async fn taught(test: &str) -> Self {
        let room = Self::open(test);
        let said = room.talk("Aprende a minha voz").await.concat();
        assert!(said.contains("quinze segundos"), "{said}");
        let said = room.talk("Hoje eu acordei cedo e fui correr").await;
        assert_eq!(said, ["Continue, falta pouco."]);
        let said = room.talk("Depois tomei café e comecei a trabalhar").await;
        assert!(said.concat().contains("só atendo a sua voz"), "{said:?}");
        room
    }

    fn meet_stranger(&self, present: bool) {
        *self.stranger.lock().unwrap() = present;
    }
}

#[tokio::test(start_paused = true)]
async fn only_the_known_voice_is_answered() {
    let room = Room::taught("voice-known").await;
    let file = room.config_file.with_file_name("voice.json");
    let mode = fs::metadata(&file).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(room.talk("conta uma piada").await, ["Entendi."]);
    room.meet_stranger(true);
    assert!(room.talk("conta outra piada").await.is_empty());
    assert!(room.talk("esquece a minha voz").await.is_empty());
    room.meet_stranger(false);
    assert!(!room.talk("esquece a minha voz").await.is_empty());
    assert!(!file.exists());
    room.meet_stranger(true);
    assert_eq!(room.talk("conta outra piada").await, ["Entendi."]);
}

#[tokio::test(start_paused = true)]
async fn a_stranger_cannot_confirm() {
    let room = Room::taught("voice-confirm").await;
    let said = room.talk("Desliga o computador").await.concat();
    assert!(said.contains("Confirma"), "{said}");
    room.meet_stranger(true);
    room.talk("confirmo").await;
    assert!(room.done().is_empty());
}

#[tokio::test(start_paused = true)]
async fn a_stranger_does_not_interrupt() {
    let room = Room::taught("voice-interrupt").await;
    room.model
        .says("Um dois três quatro. Cinco seis sete oito.");
    let speech = room.begin("conta uma história").await;
    room.finish((
        speech.0,
        AudioClip::new(vec![0.0; speech.1.samples().len() + LONG], 16_000).unwrap(),
    ))
    .await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    room.meet_stranger(true);
    let (id, clip) = room.begin("para com isso agora mesmo").await;
    let clip = AudioClip::new(vec![0.0; clip.samples().len() + LONG], 16_000).unwrap();
    room.send(SpeechEvent::Paused { id, clip }).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert!(!room.output.0.lock().unwrap().contains(&"stop"));
}

#[tokio::test(start_paused = true)]
async fn the_lesson_can_be_cancelled() {
    let room = Room::open("voice-cancel");
    room.talk("Aprende a minha voz").await;
    assert_eq!(room.talk("cancela").await, ["Certo, deixei como estava."]);
    assert_eq!(room.talk("conta uma piada").await, ["Entendi."]);
}
