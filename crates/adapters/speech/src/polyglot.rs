use async_trait::async_trait;
use daemon_domain::{
    audio::AudioClip,
    normalize::SpeakableText,
    speech::{TextToSpeech, TtsError, VoiceId},
};
use ort::environment::Environment;
use tokio::sync::OnceCell;

use crate::{Pocket, PocketSettings, Supertonic, SupertonicSettings};

#[derive(Debug)]
pub struct Polyglot {
    portuguese: Pocket,
    others: OnceCell<Supertonic>,
    environment: Environment,
    settings: SupertonicSettings,
}

impl Polyglot {
    pub async fn load(
        environment: Environment,
        portuguese: PocketSettings,
        others: SupertonicSettings,
    ) -> Result<Self, TtsError> {
        Ok(Self {
            portuguese: Pocket::load(environment.clone(), portuguese).await?,
            others: OnceCell::new(),
            environment,
            settings: others,
        })
    }
}

#[async_trait]
impl TextToSpeech for Polyglot {
    async fn synthesize(
        &self,
        text: &SpeakableText,
        voice: &VoiceId,
    ) -> Result<AudioClip, TtsError> {
        if voice.0 == Pocket::VOICE {
            return self.portuguese.synthesize(text, voice).await;
        }
        self.others
            .get_or_try_init(|| Supertonic::load(self.environment.clone(), self.settings.clone()))
            .await?
            .synthesize(text, voice)
            .await
    }
}
