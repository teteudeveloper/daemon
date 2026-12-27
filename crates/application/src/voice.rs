use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use anyhow::{Context, Result};
use daemon_domain::{
    audio::AudioOutput,
    language::Language,
    normalize::{Normalizer, SpeakableText},
    speech::{TextToSpeech, VoiceId},
};
use tokio::sync::{mpsc, watch};

/// Sentences synthesized ahead of the one being played.
const AHEAD: usize = 2;

/// Speaks text aloud, from normalization to the speaker.
pub struct Voice {
    pub normalizer: Normalizer,
    pub tts: Arc<dyn TextToSpeech>,
    pub output: Arc<dyn AudioOutput>,
    /// The Portuguese one is always there.
    pub voices: HashMap<Language, VoiceId>,
    /// What was said since the last time it started speaking.
    pub said: Mutex<String>,
    /// Someone else is talking, so nothing new is said.
    pub yielding: watch::Sender<bool>,
}

impl std::fmt::Debug for Voice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Voice").finish_non_exhaustive()
    }
}

impl Voice {
    pub fn speaks(&self, language: &Language) -> bool {
        self.voices.contains_key(language)
    }

    /// The words already on their way to the speaker.
    pub fn saying(&self) -> String {
        self.words().clone()
    }

    /// Speaks low, and starts no other sentence, while someone else talks.
    pub fn give_way(&self, yielding: bool) {
        self.output.duck(yielding);
        self.yielding.send_replace(yielding);
    }

    fn words(&self) -> std::sync::MutexGuard<'_, String> {
        self.said.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Says something in Portuguese.
    ///
    /// Starts with the first sentence while the others are still being
    /// synthesized, and returns when everything has been heard.
    pub async fn say(&self, raw: &str) -> Result<()> {
        let (sender, texts) = mpsc::channel(1);
        // Fails early, instead of staying silent.
        self.normalizer.normalize(raw)?;
        let send = async move {
            // The receiver only leaves early when it has an error to report.
            let _ = sender.send(raw.to_owned()).await;
        };
        tokio::join!(send, self.say_all(texts, &Language::Portuguese))
            .1
            .map(drop)
    }

    /// Speaks texts as they arrive, until there are no more. Returns whether
    /// there was anything to say.
    pub async fn say_all(
        &self,
        mut texts: mpsc::Receiver<String>,
        language: &Language,
    ) -> Result<bool> {
        let voice = self
            .voices
            .get(language)
            .with_context(|| format!("nenhuma voz para o idioma {language}"))?;
        let (ready, mut queue) = mpsc::channel(AHEAD);
        self.words().clear();

        let mut first = true;
        let synthesize = async move {
            while let Some(mut raw) = texts.recv().await {
                // What was written meanwhile is read in the same breath.
                while !first && let Ok(more) = texts.try_recv() {
                    raw = format!("{raw} {more}");
                }
                // Something like a lone emoji leaves nothing to be said.
                let Ok(text) = self.normalizer.normalize_in(&raw, language) else {
                    continue;
                };
                {
                    let mut words = self.words();
                    words.push_str(&raw);
                    words.push(' ');
                }
                let mut caption = Some(raw);
                let mut sentences = text.sentences();
                // The sooner the first words are ready, the sooner it speaks.
                if first && !sentences.is_empty() {
                    first = false;
                    let rest = SpeakableText::flowing(sentences.split_off(1));
                    sentences = sentences.remove(0).opening();
                    sentences.extend(rest);
                } else {
                    sentences = SpeakableText::flowing(sentences);
                }
                for sentence in sentences {
                    let clip = self.tts.synthesize(&sentence, voice).await?;
                    if ready.send((caption.take(), clip)).await.is_err() {
                        // Playback failed, and its error is the one worth reporting.
                        return anyhow::Ok(());
                    }
                }
            }
            anyhow::Ok(())
        };
        let play = async move {
            let mut spoke = false;
            while let Some((caption, clip)) = queue.recv().await {
                // The sender is part of the voice, so it is always there.
                let _ = self
                    .yielding
                    .subscribe()
                    .wait_for(|yielding| !yielding)
                    .await;
                if let Some(caption) = caption {
                    self.output.caption(&caption).await;
                }
                self.output.play(clip).await?;
                spoke = true;
            }
            if spoke {
                self.output.drain().await?;
            }
            anyhow::Ok(spoke)
        };
        let (synthesized, played) = tokio::join!(synthesize, play);
        synthesized.context("não foi possível gerar a fala")?;
        played.context("não foi possível tocar a fala")
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use async_trait::async_trait;
    use daemon_domain::{
        audio::{AudioClip, AudioError},
        normalize::SpeakableText,
        speech::TtsError,
    };

    use super::*;

    type Log = Arc<Mutex<Vec<String>>>;

    /// Encodes the sentence number in the clip length, to follow it to the output.
    struct FakeTts(Log);

    #[async_trait]
    impl TextToSpeech for FakeTts {
        async fn synthesize(
            &self,
            text: &SpeakableText,
            _: &VoiceId,
        ) -> Result<AudioClip, TtsError> {
            if text.as_str().contains("falha") {
                return Err(TtsError::Failed("teste".to_owned()));
            }
            let mut log = self.0.lock().unwrap();
            log.push(format!("tts {}", text.as_str()));
            Ok(AudioClip::new(vec![0.0; log.len()], 24_000).unwrap())
        }
    }

    struct FakeOutput {
        log: Log,
        broken: bool,
    }

    #[async_trait]
    impl AudioOutput for FakeOutput {
        async fn play(&self, _: AudioClip) -> Result<(), AudioError> {
            if self.broken {
                return Err(AudioError::NoOutput("teste".to_owned()));
            }
            self.log.lock().unwrap().push("play".to_owned());
            tokio::task::yield_now().await;
            Ok(())
        }

        async fn drain(&self) -> Result<(), AudioError> {
            self.log.lock().unwrap().push("drain".to_owned());
            Ok(())
        }

        fn stop(&self) {}
    }

    fn voice(broken: bool) -> (Voice, Log) {
        let log = Log::default();
        let voice = Voice {
            normalizer: Normalizer::default(),
            tts: Arc::new(FakeTts(Arc::clone(&log))),
            output: Arc::new(FakeOutput {
                log: Arc::clone(&log),
                broken,
            }),
            voices: HashMap::from([(Language::Portuguese, VoiceId("pm_alex".to_owned()))]),
            said: Mutex::default(),
            yielding: watch::Sender::default(),
        };
        (voice, log)
    }

    #[tokio::test]
    async fn speech_starts_before_everything_is_synthesized() {
        let (voice, log) = voice(false);
        // Shorter ones would be read together.
        let long = format!("{}fim.", "palavra ".repeat(20));
        voice
            .say(&format!("Uma. {long} {long} {long} 6."))
            .await
            .unwrap();
        let log = log.lock().unwrap();
        let last = log.iter().rposition(|e| e.starts_with("tts ")).unwrap();
        let position = |entry: &str| log.iter().position(|e| e == entry).unwrap();
        assert!(position("play") < last, "{log:?}");
        assert_eq!(log.iter().filter(|entry| *entry == "play").count(), 4);
        assert_eq!(log.last().unwrap(), "drain");
    }

    #[tokio::test]
    async fn an_answer_is_spoken_while_it_is_written() {
        let (voice, log) = voice(false);
        let (sender, texts) = mpsc::channel(1);
        let write = async {
            sender.send("Um.".to_owned()).await.unwrap();
            while !log.lock().unwrap().contains(&"play".to_owned()) {
                tokio::task::yield_now().await;
            }
            sender.send("🙂".to_owned()).await.unwrap();
            sender.send("Dois.".to_owned()).await.unwrap();
            drop(sender);
        };
        let (_, spoke) = tokio::join!(write, voice.say_all(texts, &Language::Portuguese));
        assert!(spoke.unwrap());
        assert_eq!(
            *log.lock().unwrap(),
            ["tts Um.", "play", "tts Dois.", "play", "drain"]
        );
    }

    #[tokio::test]
    async fn failures_are_reported() {
        let (tts_fails, _) = voice(false);
        let error = tts_fails.say("Isto falha.").await.unwrap_err();
        assert!(error.to_string().contains("gerar a fala"), "{error}");

        let (output_fails, _) = voice(true);
        let error = output_fails.say("Um. Dois. Três. Quatro. Cinco.").await;
        assert!(error.unwrap_err().to_string().contains("tocar a fala"));
    }
}
