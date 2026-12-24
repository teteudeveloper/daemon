//! Requests about the assistant itself, recognized by fixed rules.

use std::sync::LazyLock;

use daemon_domain::text::fold;
use regex::Regex;

use crate::pattern;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    Rename {
        name: String,
    },
    /// Correct how a term is spoken.
    Pronounce {
        term: String,
        spoken: String,
    },
    StopListening,
}

/// Recognizes a control in what was said after the assistant's name.
pub fn recognize(request: &str) -> Option<Control> {
    static RENAME: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?ix)^
            (?: (?:e\s+|a\s+partir\s+de\s+)? agora ,?\s+ )?
            (?: (?:o\s+)? seu\s+ (?:novo\s+)? nome\s+ (?:agora\s+)? (?:é|e|será|vai\s+ser|passa\s+a\s+ser)
              | (?:muda|mude|troca|troque|altera|altere)\s+ (?:o\s+)? (?:seu\s+)? nome\s+ (?:para|pra|por)
              | (?:você\s+)? (?:agora\s+)? (?:se\s+chama|vai\s+se\s+chamar)
              | (?:eu\s+)? (?:vou|quero)\s+ (?:te|lhe)\s+ chamar\s+ de
            )\s+ (?:agora\s+)?
            (?P<name>.+)$",
        )
    });
    static STOP_LISTENING: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(por favor )?(para|pare|parar) de (me )?(ouvir|escutar)( por favor| agora)?$|^(desliga|desligue) o microfone$",
        )
    });

    if STOP_LISTENING.is_match(&fold(request)) {
        return Some(Control::StopListening);
    }
    let request = request.trim_start_matches([',', '.', '!', '?', ' ']);
    if let Some(control) = pronunciation(request) {
        return Some(control);
    }
    let name = clean_name(RENAME.captures(request)?.name("name")?.as_str())?;
    Some(Control::Rename { name })
}

/// "Spotify se pronuncia ispótifai", "a pronúncia de Spotify é ispótifai".
fn pronunciation(request: &str) -> Option<Control> {
    static CORRECTION: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?ix)^
            (?: (?:o\s+(?:certo|correto)\s+é\s+)?
                (?:(?:a\s+)? pron[úu]ncia\s+ (?:correta\s+)? d[eoa]\s+ (?P<a>.+?)\s+ é
                  | pronuncia\s+ (?P<b>.+?)\s+ como
                  | (?P<c>.+?)\s+ (?:se\s+)? (?:pronuncia(?:-se)?|se\s+(?:fala|lê|diz)) )
            )\s+ (?:assim\s*[,:]?\s+)? (?P<spoken>.+)$",
        )
    });
    let found = CORRECTION.captures(request)?;
    let term = ["a", "b", "c"].iter().find_map(|name| found.name(name))?;
    let clean = |text: &str| {
        let text = text.trim_matches(|c: char| !c.is_alphanumeric()).to_owned();
        let words = text.split_whitespace().count();
        // Longer than this, it is a sentence and not a term.
        (1..=4).contains(&words).then_some(text)
    };
    Some(Control::Pronounce {
        term: clean(term.as_str())?,
        spoken: clean(&found["spoken"])?,
    })
}

/// Keeps up to three words that look like a name, capitalized.
fn clean_name(spoken: &str) -> Option<String> {
    let words: Vec<String> = spoken
        .split([',', '.', '!', '?', ';'])
        .next()?
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphabetic()))
        .filter(|word| !word.is_empty())
        .map(capitalize)
        .collect();
    let readable = words
        .iter()
        .flat_map(|word| word.chars())
        .all(|c| c.is_alphabetic() || c == '-');
    let letters: usize = words.iter().map(|word| word.chars().count()).sum();
    ((1..=3).contains(&words.len()) && readable && letters >= 2).then(|| words.join(" "))
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renames_are_recognized() {
        for (request, name) in [
            ("agora seu nome é Jarvis.", "Jarvis"),
            ("Agora, o seu nome é jarvis", "Jarvis"),
            ("seu nome agora é Sexta-feira!", "Sexta-feira"),
            ("muda seu nome para Zé Maria, por favor", "Zé Maria"),
            ("a partir de agora você se chama Íris", "Íris"),
            (", quero te chamar de Atlas", "Atlas"),
        ] {
            let expected = Control::Rename {
                name: name.to_owned(),
            };
            assert_eq!(recognize(request), Some(expected), "{request}");
        }
    }

    #[test]
    fn pronunciation_corrections_are_recognized() {
        for (request, term, spoken) in [
            ("Spotify se pronuncia ispótifai.", "Spotify", "ispótifai"),
            ("a pronúncia de Discord é discórdi", "Discord", "discórdi"),
            ("pronuncia Steam como istím", "Steam", "istím"),
            ("Wi-Fi se fala assim: uái fái", "Wi-Fi", "uái fái"),
        ] {
            let expected = Control::Pronounce {
                term: term.to_owned(),
                spoken: spoken.to_owned(),
            };
            assert_eq!(recognize(request), Some(expected), "{request}");
        }
        for request in [
            "como se pronuncia",
            "pronuncia Steam",
            "ele me disse ontem que isso se pronuncia de outro jeito mesmo",
        ] {
            assert_eq!(recognize(request), None, "{request}");
        }
    }

    #[test]
    fn stop_listening_is_recognized() {
        for request in ["para de ouvir.", "Pare de me escutar, por favor"] {
            assert_eq!(
                recognize(request),
                Some(Control::StopListening),
                "{request}"
            );
        }
    }

    #[test]
    fn other_requests_are_left_alone() {
        for request in [
            "",
            "qual é o seu nome?",
            "seu nome é",
            "para a música",
            "não para de ouvir música",
            "seu nome é uma frase longa demais para nome",
            "seu nome é 123",
        ] {
            assert_eq!(recognize(request), None, "{request}");
        }
    }
}
