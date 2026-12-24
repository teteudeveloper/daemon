use std::sync::Arc;

use anyhow::{Context, Result};
use daemon_domain::{
    audio::AudioOutput,
    normalize::Normalizer,
    speech::{TextToSpeech, VoiceId},
};
use tokio::sync::mpsc;

/// Sentences synthesized ahead of the one being played.
const AHEAD: usize = 2;

/// Speaks text aloud, from normalization to the speaker.
pub struct Voice {
    pub normalizer: Normalizer,
    pub tts: Arc<dyn TextToSpeech>,
    pub output: Arc<dyn AudioOutput>,
    pub id: VoiceId,
}

impl Voice {
    /// Starts with the first sentence while the others are still being
    /// synthesized, and returns when everything has been heard.
    pub async fn say(&self, raw: &str) -> Result<()> {
        let sentences = self.normalizer.normalize(raw)?.sentences();
        let (ready, mut queue) = mpsc::channel(AHEAD);

        let synthesize = async move {
            for sentence in sentences {
                let clip = self.tts.synthesize(&sentence, &self.id).await?;
                if ready.send(clip).await.is_err() {
                    // Playback failed, and its error is the one worth reporting.
                    break;
                }
            }
            anyhow::Ok(())
        };
        let play = async move {
            while let Some(clip) = queue.recv().await {
                self.output.play(clip).await?;
            }
            self.output.drain().await?;
            anyhow::Ok(())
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
            id: VoiceId("pm_alex".to_owned()),
        };
        (voice, log)
    }

    #[tokio::test]
    async fn speech_starts_before_everything_is_synthesized() {
        let (voice, log) = voice(false);
        voice
            .say("Uma. Duas. Três. Quatro. Cinco. 6.")
            .await
            .unwrap();
        let log = log.lock().unwrap();
        let position = |entry: &str| log.iter().position(|e| e == entry).unwrap();
        assert!(position("play") < position("tts seis."), "{log:?}");
        assert_eq!(log.iter().filter(|entry| *entry == "play").count(), 6);
        assert_eq!(log.last().unwrap(), "drain");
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
