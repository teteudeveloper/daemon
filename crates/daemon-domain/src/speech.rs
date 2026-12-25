use std::{fmt, sync::Arc};

use async_trait::async_trait;

use crate::{audio::AudioClip, language::Language, normalize::SpeakableText};

#[derive(Clone, PartialEq)]
pub struct Transcript {
    pub text: String,
    pub language: Language,
    pub language_confidence: f32,
}

/// The transcribed text is private, so it never shows up in logs.
impl fmt::Debug for Transcript {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Transcript")
            .field("language", &self.language)
            .field("language_confidence", &self.language_confidence)
            .finish_non_exhaustive()
    }
}

/// Which of the transcription passes is being requested.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SttPass {
    /// Small model, only to look for the assistant's name.
    Wake,
    /// Main model, also to look for the name, when other sounds cover it. Assumes
    /// the default language, which cannot be told from a few unclear words.
    CarefulWake,
    /// Main model, for the whole request.
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SttHint {
    pub pass: SttPass,
    /// Assumed when the detection is not reliable enough.
    pub default_language: Language,
    /// Lets the transcriber expect an unusual name.
    pub assistant_name: Option<String>,
    /// Names that are likely to be said, separated by commas.
    pub vocabulary: Arc<str>,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct VoiceId(pub String);

#[derive(Debug, thiserror::Error)]
pub enum SttError {
    #[error("o modelo de transcrição \"{0}\" não está disponível")]
    ModelUnavailable(String),
    #[error("falha ao transcrever: {0}")]
    Failed(String),
}

#[derive(Debug, thiserror::Error)]
pub enum TtsError {
    #[error("o modelo de voz não está disponível: {0}")]
    ModelUnavailable(String),
    #[error("a voz \"{0}\" não existe")]
    UnknownVoice(String),
    #[error("falha ao sintetizar: {0}")]
    Failed(String),
}

#[async_trait]
pub trait SpeechToText: Send + Sync {
    async fn transcribe(&self, audio: AudioClip, hint: SttHint) -> Result<Transcript, SttError>;
}

#[async_trait]
pub trait TextToSpeech: Send + Sync {
    async fn synthesize(
        &self,
        text: &SpeakableText,
        voice: &VoiceId,
    ) -> Result<AudioClip, TtsError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_output_hides_what_was_said() {
        let transcript = Transcript {
            text: "minha senha secreta".to_owned(),
            language: Language::Portuguese,
            language_confidence: 0.9,
        };
        assert!(!format!("{transcript:?}").contains("secreta"));
    }
}
