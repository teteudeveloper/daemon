//! Being called while speaking or busy.

use std::time::Instant;

use daemon_domain::{
    audio::AudioClip,
    listening::{AudioInput, SpeechEvent, UtteranceId},
    speech::{SpeechToText, SttHint},
    text::fold,
    wake::WakeMatcher,
};
use tokio::sync::mpsc;
use tracing::warn;

use crate::voice::Voice;

/// Someone called the assistant, and has not necessarily finished.
#[derive(Debug, Clone, Copy)]
pub(super) struct Interruption {
    pub id: UtteranceId,
    pub at: Instant,
}

/// What is needed to notice an interruption.
pub(super) struct Ears<'a> {
    pub events: &'a mut mpsc::Receiver<SpeechEvent>,
    pub stt: &'a dyn SpeechToText,
    pub input: &'a dyn AudioInput,
    pub voice: &'a Voice,
    /// The quick look and the careful one, each with its own tolerance.
    pub looks: [(SttHint, WakeMatcher); 2],
}

impl Ears<'_> {
    /// Waits until someone says the name, for as long as it takes.
    pub async fn interruption(self) -> Interruption {
        // The volume cannot stay low when this is given up.
        let _volume = Quiet(self.voice);
        let mut current: Option<Interruption> = None;
        loop {
            let Some(event) = self.events.recv().await else {
                // Whoever runs the service finds out that listening ended.
                return std::future::pending().await;
            };
            let (id, clip, last) = match event {
                SpeechEvent::Started { id, at } => {
                    current = Some(Interruption { id, at });
                    // Makes the name easier to hear.
                    self.voice.output.duck(true);
                    continue;
                }
                SpeechEvent::Glimpse { id, clip } | SpeechEvent::Paused { id, clip } => {
                    (id, clip, false)
                }
                SpeechEvent::Opening { id, clip, .. } => (id, clip, true),
                SpeechEvent::Finished { .. } | SpeechEvent::Dropped { .. } => {
                    current = None;
                    self.voice.output.duck(false);
                    continue;
                }
            };
            let Some(found) = current.filter(|current| current.id == id) else {
                continue;
            };
            if self.is_called(&clip).await {
                return found;
            }
            if last {
                self.input.discard(id);
                self.voice.output.duck(false);
                current = None;
            }
        }
    }

    async fn is_called(&self, clip: &AudioClip) -> bool {
        for (hint, matcher) in &self.looks {
            match self.stt.transcribe(clip.clone(), hint.clone()).await {
                Ok(transcript) => {
                    if let Some(found) = matcher.find(&transcript.text)
                        && !is_echo(&found.request, &self.voice.saying())
                    {
                        return true;
                    }
                }
                Err(error) => warn!(%error, "could not look for the name"),
            }
        }
        false
    }
}

/// Restores the volume.
struct Quiet<'a>(&'a Voice);

impl Drop for Quiet<'_> {
    fn drop(&mut self) {
        self.0.output.duck(false);
    }
}

/// The echo is never cancelled entirely, and the transcriber may find the name
/// in what is left. The other words tell where it came from.
fn is_echo(heard: &str, saying: &str) -> bool {
    let saying = fold(saying);
    let said: Vec<&str> = saying.split(' ').collect();
    let heard = fold(heard);
    let words: Vec<&str> = heard.split(' ').filter(|word| word.len() > 2).collect();
    let same = words.iter().filter(|word| said.contains(word)).count();
    words.len() >= 3 && same * 3 >= words.len() * 2
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_own_voice_is_recognized() {
        let saying = "Gramado é um ótimo destino em julho, com clima agradável.";
        assert!(is_echo("ótimo destino em julho com clima", saying));
        assert!(is_echo("um ótimo destino em junho com clima", saying));
        for request in ["para", "", "que horas são", "e em agosto, como é o clima?"] {
            assert!(!is_echo(request, saying), "{request}");
        }
    }
}
