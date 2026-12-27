use std::{
    error::Error,
    f32::consts::TAU,
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use daemon_domain::audio::AudioClip;
use daemon_ipc::Status;
use daemon_web::{Access, Invitation, Preferences, Remote, RemoteEvent, RemoteInput, Values, bind};
use tokio::sync::{mpsc, watch};

#[derive(Debug)]
struct Sample(Mutex<Values>);

fn sample() -> Values {
    let text = r#"{
        "assistant.name": "Daemon",
        "assistant.address_user_as": "senhor Carlos",
        "assistant.answer_after_seconds": 3.0,
        "wake.name_required": false,
        "tts.voices.pt-BR": "erinome",
        "tts.pitch": 1.1,
        "web.enabled": true,
        "indicator.enabled": true,
        "indicator.corner": "bottom-right"
    }"#;
    serde_json::from_str(text).unwrap_or_default()
}

impl Preferences for Sample {
    fn current(&self) -> Result<Values, String> {
        Ok(self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone())
    }

    fn change(&self, values: &Values) -> Result<(), String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .extend(values.clone());
        Ok(())
    }

    fn apply(&self) {}
}

const PORT: u16 = 18_443;

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let access = Access::new(
        std::env::args_os()
            .nth(1)
            .ok_or("where to keep it?")?
            .into(),
    );
    let (requests, mut asked) = mpsc::channel(1);
    let (controls, mut controlled) = mpsc::channel(4);
    let (status, watched) = watch::channel(Status::default());
    let server = bind(
        Remote {
            access: access.clone(),
            name: "Daemon".to_owned(),
            requests,
            controls,
            status: watched,
            preferences: Arc::new(Sample(Mutex::new(sample()))),
        },
        PORT,
    )?;
    let invitation = Invitation::new(&access, PORT)?;
    std::fs::write(access_page(), invitation.page())?;
    println!("https://localhost:{PORT}/#{}", invitation.code);
    tokio::spawn(async move {
        while let Some((_, done)) = controlled.recv().await {
            status.send_modify(|status| status.muted = !status.muted);
            let _ = done.send(());
        }
    });
    tokio::spawn(async move {
        while let Some(request) = asked.recv().await {
            let text = match request.input {
                RemoteInput::Text(text) => text,
                RemoteInput::Speech(clip) => {
                    format!("{:.1} s de fala", clip.duration().as_secs_f32())
                }
            };
            let risky = text.contains("desliga");
            let answer = if risky {
                "Vou desligar o computador. Confirma, senhor Carlos?"
            } else {
                "Claro! Abri o Spotify pra você."
            };
            let _ = request.reply.send(RemoteEvent::Heard(text)).await;
            tokio::time::sleep(Duration::from_millis(700)).await;
            let _ = request
                .reply
                .send(RemoteEvent::Say(answer.to_owned()))
                .await;
            let samples: Vec<f32> = (0..24_000 * 3)
                .map(|i| {
                    let time = i as f32 / 24_000.0;
                    (time * 220.0 * TAU).sin() * 0.25 * (time * 3.0 * TAU).sin().abs()
                })
                .collect();
            if let Ok(clip) = AudioClip::new(samples, 24_000) {
                let _ = request.reply.send(RemoteEvent::Audio(clip)).await;
            }
            let confirm_seconds = risky.then_some(10);
            let _ = request
                .reply
                .send(RemoteEvent::Done { confirm_seconds })
                .await;
        }
    });
    server.run().await?;
    Ok(())
}

fn access_page() -> std::path::PathBuf {
    std::env::args_os()
        .nth(1)
        .map(std::path::PathBuf::from)
        .unwrap_or_default()
        .join("connect.html")
}
