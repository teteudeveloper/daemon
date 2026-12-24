//! Pure text handling: comparison keys and the only gate through which text
//! may reach the synthesizer.

/// Lowercases, strips accents and punctuation, and collapses whitespace, so that
/// spoken phrases can be compared regardless of how they were transcribed.
pub fn fold(text: &str) -> String {
    let mapped: String = text
        .chars()
        .filter(|c| !is_combining_mark(*c))
        .flat_map(char::to_lowercase)
        .filter(|c| !is_combining_mark(*c))
        .map(strip_accent)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    collapse_whitespace(&mapped)
}

fn is_combining_mark(c: char) -> bool {
    ('\u{0300}'..='\u{036F}').contains(&c)
}

fn strip_accent(c: char) -> char {
    match c {
        'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ç' => 'c',
        'ñ' => 'n',
        other => other,
    }
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Text that is safe to synthesize. The field is private and [`normalize`] is the
/// only constructor, so the compiler keeps raw text away from the voice.
///
/// ```compile_fail
/// let raw = daemon_domain::text::SpeakableText("14:30".to_owned());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeakableText(String);

impl SpeakableText {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NormalizeError {
    #[error("não há nada para falar")]
    Empty,
    #[error("o texto contém \"{0}\", que não pode ser lido em voz alta")]
    Unpronounceable(char),
}

/// Turns raw text into speakable text.
///
/// It refuses whatever it cannot express in words, instead of letting the voice
/// guess. Rules that expand numbers, times and acronyms belong before this check.
pub fn normalize(raw: &str) -> Result<SpeakableText, NormalizeError> {
    if let Some(c) = raw.chars().find(|c| !is_pronounceable(*c)) {
        return Err(NormalizeError::Unpronounceable(c));
    }
    let text = collapse_whitespace(raw);
    if !text.chars().any(char::is_alphabetic) {
        return Err(NormalizeError::Empty);
    }
    Ok(SpeakableText(text))
}

fn is_pronounceable(c: char) -> bool {
    c.is_alphabetic()
        || c.is_whitespace()
        || is_combining_mark(c)
        || matches!(
            c,
            '.' | ','
                | ';'
                | ':'
                | '!'
                | '?'
                | '¿'
                | '¡'
                | '\''
                | '’'
                | '"'
                | '“'
                | '”'
                | '-'
                | '–'
                | '—'
                | '…'
                | '('
                | ')'
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fold_ignores_accents_case_and_punctuation() {
        assert_eq!(fold("  Ô, DAEMON!  Não "), "o daemon nao");
        assert_eq!(fold("na\u{0303}o"), "nao");
    }

    #[test]
    fn normalize_accepts_plain_sentences() {
        let text = normalize("Pronto,\n  senhor Carlos.").unwrap();
        assert_eq!(text.as_str(), "Pronto, senhor Carlos.");
    }

    #[test]
    fn normalize_refuses_what_the_voice_would_misread() {
        for raw in ["são 14 horas", "**pronto**", "50%", "ok 👍", "a/b"] {
            assert!(
                matches!(normalize(raw), Err(NormalizeError::Unpronounceable(_))),
                "{raw}"
            );
        }
        assert_eq!(normalize(" ... "), Err(NormalizeError::Empty));
    }
}
