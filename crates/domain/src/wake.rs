//! Finds the assistant's name in a transcript and judges candidate names.

use crate::text::{fold, similarity};

/// Recognizes the name despite spelling variations.
#[derive(Debug, Clone, PartialEq)]
pub struct WakeMatcher {
    /// Folded name and aliases, without spaces.
    names: Vec<String>,
    threshold: f64,
    max_word_position: usize,
}

/// The name was heard. `request` is what came after it or, when the name ended
/// the sentence, before it. It may be nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WakeMatch {
    pub request: String,
}

impl WakeMatcher {
    pub fn new<S: AsRef<str>>(
        name: &str,
        aliases: &[S],
        threshold: f64,
        max_word_position: usize,
    ) -> Self {
        let mut names: Vec<String> = std::iter::once(name)
            .chain(aliases.iter().map(AsRef::as_ref))
            .map(compact)
            .filter(|name| !name.is_empty())
            .collect();
        names.sort();
        names.dedup();
        Self {
            names,
            threshold,
            max_word_position,
        }
    }

    /// The same names with a different tolerance.
    pub fn with_threshold(&self, threshold: f64) -> Self {
        Self {
            threshold,
            ..self.clone()
        }
    }

    /// Looks for the name within the first words, as in "ô Daemon, que horas são".
    pub fn find(&self, transcript: &str) -> Option<WakeMatch> {
        let words: Vec<&str> = transcript.split_whitespace().collect();
        let mut best: Option<(f64, usize, usize)> = None;
        for start in 0..words.len().min(self.max_word_position) {
            // Transcribers often break an unusual name in two, as in "dai mon".
            for end in (start + 1)..=words.len().min(start + 3) {
                let candidate = compact(&words[start..end].concat());
                let score = self.score(&candidate);
                if score >= self.threshold && best.is_none_or(|(top, ..)| score > top) {
                    best = Some((score, start, end));
                }
            }
        }
        best.map(|(_, start, end)| {
            // "Bom dia, Daemon" is a sentence, but "ô Daemon" is only a call.
            let ended = end == words.len() && start >= 2;
            let request = if ended {
                &words[..start]
            } else {
                &words[end..]
            };
            WakeMatch {
                request: request.join(" "),
            }
        })
    }

    fn score(&self, candidate: &str) -> f64 {
        self.names
            .iter()
            .map(|name| similarity(name, candidate))
            .fold(0.0, f64::max)
    }
}

fn compact(text: &str) -> String {
    fold(text).replace(' ', "")
}

/// Why a name may cause trouble. The user can still choose it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameConcern {
    TooShort,
    TooCommon,
}

pub fn assess_name(name: &str) -> Option<NameConcern> {
    const COMMON: &[&str] = &[
        "casa",
        "gente",
        "cara",
        "voce",
        "agora",
        "entao",
        "porque",
        "quando",
        "onde",
        "tudo",
        "nada",
        "isso",
        "esse",
        "essa",
        "aqui",
        "hoje",
        "amor",
        "filho",
        "filha",
        "mae",
        "pai",
        "maria",
        "joao",
        "jose",
        "ana",
        "pedro",
        "paulo",
        "carlos",
        "carlos",
        "carlos",
        "lucas",
        "claro",
        "bom",
        "boa",
        "noite",
        "tarde",
        "manha",
        "senhor",
        "senhora",
        "tambem",
        "muito",
        "computador",
        "assistente",
    ];
    let folded = compact(name);
    if folded.chars().count() < 4 {
        Some(NameConcern::TooShort)
    } else if COMMON.contains(&folded.as_str()) {
        Some(NameConcern::TooCommon)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matcher() -> WakeMatcher {
        WakeMatcher::new("Daemon", &["deimon", "daimon", "dimon", "demon"], 0.85, 4)
    }

    fn request(transcript: &str) -> Option<String> {
        matcher().find(transcript).map(|found| found.request)
    }

    #[test]
    fn the_name_is_found_among_the_first_words() {
        for (transcript, expected) in [
            ("Daemon, que horas são?", "que horas são?"),
            ("Ô Dímon, abre o Firefox.", "abre o Firefox."),
            ("ei, dai mon abre", "abre"),
            ("Daemon.", ""),
            ("Ô Daemon", ""),
            ("Que horas são, Daemon?", "Que horas são,"),
            ("Bom dia, meu DEIMON! Tudo bem?", "Tudo bem?"),
        ] {
            assert_eq!(
                request(transcript).as_deref(),
                Some(expected),
                "{transcript}"
            );
        }
    }

    #[test]
    fn other_speech_is_ignored() {
        for transcript in [
            "",
            "Que horas são?",
            "eu acho que o nome daquele Daemon é bom",
            "O demônio está nos detalhes",
            "De manhã eu saio",
            "O domínio expirou",
            "Dinheiro é bom",
            "Demos sorte ontem",
        ] {
            assert_eq!(request(transcript), None, "{transcript}");
        }
    }

    #[test]
    fn names_with_two_words_work() {
        let matcher = WakeMatcher::new::<&str>("Zé Maria", &[], 0.85, 4);
        let found = matcher.find("ô Zé Maria, toca música").unwrap();
        assert_eq!(found.request, "toca música");
    }

    #[test]
    fn the_threshold_controls_the_tolerance() {
        assert_eq!(request("Edimon, oi"), None);
        assert!(matcher().with_threshold(0.75).find("Edimon, oi").is_some());
    }

    #[test]
    fn risky_names_are_noticed() {
        assert_eq!(assess_name("Bia"), Some(NameConcern::TooShort));
        assert_eq!(assess_name("Você"), Some(NameConcern::TooCommon));
        assert_eq!(assess_name("Jarvis"), None);
    }
}
