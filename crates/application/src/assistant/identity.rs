use std::{
    fs, io,
    os::unix::fs::OpenOptionsExt,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, Result};
use daemon_domain::{
    audio::AudioClip,
    speaker::{SpeakerRecognizer, VoicePrint},
};
use tracing::{debug, info, warn};

use super::{Assistant, now};

const ENOUGH: f32 = 0.45;
const ENOUGH_WHEN_SHORT: f32 = 0.30;
const SHORT: Duration = Duration::from_millis(1_500);
const TOO_SHORT: Duration = Duration::from_millis(500);
const LESSON: Duration = Duration::from_secs(12);
const USEFUL: Duration = Duration::from_secs(1);
const PATIENCE: Duration = Duration::from_secs(120);

struct Lesson {
    prints: Vec<VoicePrint>,
    heard: Duration,
    expires_at: Instant,
}

pub(super) struct Identity {
    recognizer: Option<Arc<dyn SpeakerRecognizer>>,
    file: PathBuf,
    known: Option<VoicePrint>,
    lesson: Option<Lesson>,
}

pub(super) enum Learned {
    More,
    Done,
}

impl Identity {
    pub fn load(recognizer: Option<Arc<dyn SpeakerRecognizer>>, file: PathBuf) -> Result<Self> {
        let known = match fs::read(&file) {
            Ok(text) => {
                let values =
                    serde_json::from_slice(&text).context("a voz salva está corrompida")?;
                anyhow::ensure!(
                    recognizer.is_some(),
                    "falta o modelo que reconhece a sua voz; execute scripts/download-models.sh"
                );
                Some(VoicePrint::new(values).context("a voz salva está corrompida")?)
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => None,
            Err(error) => return Err(error).context("não foi possível ler a voz salva"),
        };
        Ok(Self {
            recognizer,
            file,
            known,
            lesson: None,
        })
    }

    pub fn is_known(&self) -> bool {
        self.known.is_some()
    }

    pub async fn accepts(&self, clip: &AudioClip, is_confirmation: bool) -> bool {
        let (Some(known), Some(recognizer)) = (&self.known, &self.recognizer) else {
            return true;
        };
        let duration = clip.duration();
        if duration < TOO_SHORT {
            return !is_confirmation;
        }
        match recognizer.print(clip.clone()).await {
            Ok(print) => {
                let similarity = known.similarity(&print);
                debug!(similarity, "voice compared");
                let enough = if duration < SHORT {
                    ENOUGH_WHEN_SHORT
                } else {
                    ENOUGH
                };
                similarity >= enough
            }
            Err(error) => {
                warn!(%error, "could not compare the voice");
                false
            }
        }
    }

    fn begin(&mut self) -> bool {
        self.lesson = self.recognizer.as_ref().map(|_| Lesson {
            prints: Vec::new(),
            heard: Duration::ZERO,
            expires_at: now() + PATIENCE,
        });
        self.lesson.is_some()
    }

    pub fn is_learning(&mut self) -> bool {
        self.lesson.take_if(|lesson| now() >= lesson.expires_at);
        self.lesson.is_some()
    }

    pub fn give_up(&mut self) {
        self.lesson = None;
    }

    pub async fn learn(&mut self, clip: AudioClip) -> Result<Learned> {
        let (Some(lesson), Some(recognizer)) = (&mut self.lesson, &self.recognizer) else {
            return Ok(Learned::More);
        };
        let duration = clip.duration();
        if duration >= USEFUL {
            lesson.prints.push(recognizer.print(clip).await?);
            lesson.heard += duration;
        }
        if lesson.heard < LESSON {
            return Ok(Learned::More);
        }
        let print = VoicePrint::average(&lesson.prints).context("nenhuma fala serviu")?;
        self.lesson = None;
        self.save(&print)?;
        self.known = Some(print);
        Ok(Learned::Done)
    }

    fn save(&self, print: &VoicePrint) -> Result<()> {
        let temporary = self.file.with_extension("json.new");
        let _ = fs::remove_file(&temporary);
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&temporary)?;
        serde_json::to_writer(&file, print.values())?;
        file.sync_all()?;
        fs::rename(temporary, &self.file)?;
        Ok(())
    }

    fn forget(&mut self) -> io::Result<()> {
        match fs::remove_file(&self.file) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
            _ => {}
        }
        self.known = None;
        self.lesson = None;
        Ok(())
    }
}

impl Assistant {
    pub(super) async fn learn_voice(&mut self) {
        let called = self.config.assistant.vocative();
        let text = if self.is_remote {
            format!("Isso só dá para fazer no microfone do computador{called}.")
        } else if self.identity.begin() {
            format!(
                "Certo{called}. Fale por uns quinze segundos, do seu jeito normal, sobre qualquer \
                 coisa."
            )
        } else {
            format!("Falta o modelo que reconhece vozes{called}.")
        };
        self.respond(&text).await;
    }

    pub(super) async fn on_lesson(&mut self, clip: AudioClip) {
        let called = self.config.assistant.vocative();
        let text = match self.identity.learn(clip).await {
            Ok(Learned::More) => "Continue, falta pouco.".to_owned(),
            Ok(Learned::Done) => {
                info!("voice learned");
                format!("Pronto{called}. Agora só atendo a sua voz neste computador.")
            }
            Err(error) => {
                warn!(error = format!("{error:#}"), "could not learn the voice");
                self.identity.give_up();
                self.show_failure();
                format!("Não consegui aprender a sua voz{called}.")
            }
        };
        self.respond(&text).await;
    }

    pub(super) async fn forget_voice(&mut self) {
        let called = self.config.assistant.vocative();
        let text = if !self.identity.is_known() {
            format!("Eu já atendo qualquer pessoa{called}.")
        } else {
            match self.identity.forget() {
                Ok(()) => format!("Pronto{called}. Esqueci a sua voz e volto a atender todos."),
                Err(error) => {
                    warn!(%error, "could not forget the voice");
                    self.show_failure();
                    format!("Não consegui esquecer a sua voz{called}.")
                }
            }
        };
        self.respond(&text).await;
    }
}
