//! Being called while speaking or busy.

use std::time::Instant;

use daemon_domain::{
    audio::AudioClip,
    listening::{InputMode, SpeechEvent, UtteranceId},
    speech::{SpeechToText, SttHint, SttPass},
    text::fold,
    wake::WakeMatcher,
};
use daemon_ipc::ControlCommand;
use tokio::sync::mpsc;
use tracing::warn;

use super::capture::Capture;
use crate::{
    channels::ControlRequest,
    understanding::{
        controls::{self, Control},
        noise::is_noise,
    },
    voice::Voice,
};

/// Why the assistant should stop what it is doing.
#[derive(Debug)]
pub(super) enum Interruption {
    /// With what was said, if the person already stopped.
    Called(Called, Option<AudioClip>),
    /// The answer is no longer wanted.
    Hushed,
    /// Closed, such as by a click.
    Closed,
}

/// Someone called the assistant, and has not necessarily finished.
#[derive(Debug, Clone, Copy)]
pub(super) struct Called {
    pub id: UtteranceId,
    pub at: Instant,
}

/// What is needed to notice an interruption.
pub(super) struct Ears<'a> {
    pub events: &'a mut mpsc::Receiver<SpeechEvent>,
    pub stt: &'a dyn SpeechToText,
    pub capture: &'a Capture,
    /// The speech in progress, which may outlast this.
    pub overlap: &'a mut Option<Called>,
    pub controls: &'a mut mpsc::Receiver<ControlRequest>,
    /// Whoever talks to it does not need to say its name.
    pub open: bool,
    /// The answer is for another device, so what is heard here is ignored.
    pub deaf: bool,
    pub voice: &'a Voice,
    /// The quick look and the careful one, each with its own tolerance.
    pub looks: [(SttHint, WakeMatcher); 2],
}

impl Ears<'_> {
    /// Waits until someone calls, for as long as it takes.
    pub async fn interruption(self) -> Interruption {
        // The volume cannot stay low when this is given up.
        let _volume = Quiet(self.voice);
        loop {
            let event = tokio::select! {
                biased;
                control = self.controls.recv() => match control {
                    Some((command, done)) => {
                        // Whoever asked does not wait for the rest.
                        let _ = done.send(());
                        let muted = self.capture.is_muted();
                        match command {
                            ControlCommand::Quit => return Interruption::Closed,
                            ControlCommand::Stop => return Interruption::Hushed,
                            // Stops hearing, and not what it is doing.
                            ControlCommand::Mute | ControlCommand::Toggle if !muted => {
                                self.capture.mute();
                                *self.overlap = None;
                                self.voice.give_way(false);
                            }
                            ControlCommand::Unmute
                            | ControlCommand::Toggle
                            | ControlCommand::Greet
                                if muted =>
                            {
                                self.capture.unmute(InputMode::Overhearing);
                            }
                            _ => {}
                        }
                        continue;
                    }
                    None => return std::future::pending().await,
                },
                event = self.events.recv() => event,
            };
            let Some(event) = event else {
                // Whoever runs the service finds out that listening ended.
                return std::future::pending().await;
            };
            if self.deaf {
                continue;
            }
            let paused = matches!(event, SpeechEvent::Paused { .. });
            let (id, clip, last) = match event {
                // It was already on its way when the microphone was turned off.
                SpeechEvent::Started { .. } if self.capture.is_muted() => continue,
                SpeechEvent::Started { id, at } => {
                    *self.overlap = Some(Called { id, at });
                    // Makes the name easier to hear.
                    self.voice.give_way(true);
                    continue;
                }
                SpeechEvent::Glimpse { id, clip } | SpeechEvent::Paused { id, clip } => {
                    (id, clip, false)
                }
                SpeechEvent::Opening { id, clip, .. } => (id, clip, true),
                SpeechEvent::Finished { .. } | SpeechEvent::Dropped { .. } => {
                    *self.overlap = None;
                    self.voice.give_way(false);
                    continue;
                }
            };
            let Some(found) = self.overlap.filter(|current| current.id == id) else {
                continue;
            };
            if self.is_called(&clip).await {
                return Interruption::Called(found, paused.then_some(clip));
            }
            // Only a reaction, or its own echo.
            if paused || last {
                self.voice.give_way(false);
            }
            if last {
                self.capture.discard(id);
                *self.overlap = None;
            }
        }
    }

    async fn is_called(&self, clip: &AudioClip) -> bool {
        for (hint, matcher) in &self.looks {
            // It only looks for the name, which nobody has to say.
            if self.open && hint.pass == SttPass::Wake {
                continue;
            }
            match self.stt.transcribe(clip.clone(), hint.clone()).await {
                Ok(transcript) => {
                    let saying = self.voice.saying();
                    if let Some(found) = matcher.find(&transcript.text)
                        && !is_echo(&found.request, &saying)
                    {
                        return true;
                    }
                    if self.open && takes_the_floor(&transcript.text, &saying) {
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
        self.0.give_way(false);
    }
}

/// How people cut in.
const OBJECTIONS: &[&str] = &[
    "espera", "pera", "perai", "calma", "nao", "mas", "ei", "escuta", "olha",
];

/// Whether someone wants to talk, instead of just reacting to what they hear.
pub(super) fn takes_the_floor(heard: &str, saying: &str) -> bool {
    // "Tá bom" stops it after the name, but alone it is only a reaction.
    if is_noise(heard, false) {
        return false;
    }
    if controls::recognize(heard) == Some(Control::Stop) {
        return !fold(saying).split(' ').any(|word| word == fold(heard));
    }
    // While it is still thinking, there is no answer to react to.
    if saying.trim().is_empty() {
        return true;
    }
    let folded = fold(heard);
    let mut words = folded.split(' ');
    if words
        .next()
        .is_some_and(|first| OBJECTIONS.contains(&first))
        && !is_echo(heard, saying)
    {
        return !fold(saying).contains(&folded);
    }
    let words = folded.split(' ').filter(|word| word.len() > 1).count();
    words >= 3 && !is_echo(heard, saying)
}

/// The echo is never cancelled entirely, and the transcriber may find the name
/// in what is left. The other words tell where it came from.
pub(super) fn is_echo(heard: &str, saying: &str) -> bool {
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
    fn only_who_wants_to_talk_takes_the_floor() {
        let saying = "Gramado é um ótimo destino em julho, com clima agradável.";
        for heard in [
            "para",
            "chega",
            "espera aí",
            "não, Natal",
            "não, eu quero saber de Natal",
            "espera um pouco aí",
        ] {
            assert!(takes_the_floor(heard, saying), "{heard}");
        }
        for heard in [
            "",
            "aham",
            "tá bom",
            "Obrigado.",
            "um ótimo destino em julho",
        ] {
            assert!(!takes_the_floor(heard, saying), "{heard}");
        }
    }

    #[test]
    fn anything_said_in_the_silence_counts() {
        assert!(takes_the_floor("de Natal", ""));
        assert!(!takes_the_floor("aham", ""));
    }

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
