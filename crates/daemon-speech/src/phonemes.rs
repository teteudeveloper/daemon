use std::{
    io::{self, Write},
    process::{Command, Stdio},
};

use daemon_domain::speech::TtsError;

/// Languages Kokoro speaks, by the first letter of the voice name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Accent {
    American,
    British,
    Spanish,
    Italian,
    Brazilian,
}

impl Accent {
    pub(crate) fn of_voice(voice: &str) -> Option<Self> {
        Some(match voice.chars().next()? {
            'a' => Self::American,
            'b' => Self::British,
            'e' => Self::Spanish,
            'i' => Self::Italian,
            'p' => Self::Brazilian,
            _ => return None,
        })
    }

    fn espeak_voice(self) -> &'static str {
        match self {
            Self::American => "en-us",
            Self::British => "en-gb",
            Self::Spanish => "es",
            Self::Italian => "it",
            Self::Brazilian => "pt-br",
        }
    }
}

/// Converts text to phonemes, keeping the punctuation that shapes the intonation.
///
/// espeak-ng runs as a separate program because it is licensed under the GPL and
/// linking it would extend that license to this project.
pub(crate) fn phonemize(text: &str, accent: Accent) -> Result<String, TtsError> {
    let pieces = split_punctuation(text);
    let words: Vec<String> = pieces
        .iter()
        .filter_map(|piece| match piece {
            Piece::Words(words) => Some(protect_vowels(words.trim(), accent)),
            Piece::Mark(_) => None,
        })
        .collect();
    let mut spoken = run_lines(&words, accent)?.into_iter();
    let mut phonemes = String::new();
    for piece in &pieces {
        match piece {
            Piece::Mark(mark) => phonemes.push(*mark),
            Piece::Words(words) => {
                if words.starts_with(' ') {
                    phonemes.push(' ');
                }
                phonemes.push_str(&spoken.next().unwrap_or_default());
                if words.ends_with(' ') {
                    phonemes.push(' ');
                }
            }
        }
    }
    Ok(phonemes)
}

#[derive(Debug, PartialEq, Eq)]
enum Piece {
    Words(String),
    Mark(char),
}

fn split_punctuation(text: &str) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut words = String::new();
    let flush = |words: &mut String, pieces: &mut Vec<Piece>| {
        let words = std::mem::take(words);
        if words.trim().is_empty() {
            // A lone space between two marks still separates them.
            if !words.is_empty() {
                pieces.push(Piece::Mark(' '));
            }
        } else {
            pieces.push(Piece::Words(words));
        }
    };
    for c in text.chars() {
        match c {
            ',' | '.' | ';' | ':' | '!' | '?' | '…' | '—' | '"' | '“' | '”' | '(' | ')' => {
                flush(&mut words, &mut pieces);
                pieces.push(Piece::Mark(c));
            }
            '–' => {
                flush(&mut words, &mut pieces);
                pieces.push(Piece::Mark('—'));
            }
            '¿' | '¡' => {}
            c if c.is_whitespace() => words.push(' '),
            c => words.push(c),
        }
    }
    flush(&mut words, &mut pieces);
    pieces
}

/// In Portuguese, espeak-ng names an accented vowel that stands alone: "ô" is read
/// as "o circunflexo". A silent "h" makes it a word again.
fn protect_vowels(phrase: &str, accent: Accent) -> String {
    if accent != Accent::Brazilian {
        return phrase.to_owned();
    }
    let is_alone = !phrase.contains(' ');
    phrase
        .split(' ')
        .map(|word| match word.to_lowercase().as_str() {
            vowel @ ("ô" | "ê" | "â") => format!("{vowel}h"),
            vowel @ ("é" | "à" | "í" | "ú") if is_alone => format!("{vowel}h"),
            _ => word.to_owned(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Sends one phrase per line. espeak-ng breaks very long phrases into several
/// lines; when that happens each phrase is converted on its own.
fn run_lines(phrases: &[String], accent: Accent) -> Result<Vec<String>, TtsError> {
    if phrases.is_empty() {
        return Ok(Vec::new());
    }
    let output = run(&phrases.join("\n"), accent)?;
    let lines: Vec<String> = output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| to_kokoro(line, accent))
        .collect();
    if lines.len() == phrases.len() {
        return Ok(lines);
    }
    phrases
        .iter()
        .map(|phrase| {
            let output = run(phrase, accent)?;
            let joined = output.split_whitespace().collect::<Vec<_>>().join(" ");
            Ok(to_kokoro(&joined, accent))
        })
        .collect()
}

fn run(input: &str, accent: Accent) -> Result<String, TtsError> {
    let mut child = Command::new("espeak-ng")
        .args(["-q", "--ipa", "--tie=^", "-v", accent.espeak_voice()])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| match error.kind() {
            io::ErrorKind::NotFound => {
                TtsError::ModelUnavailable("o programa espeak-ng não está instalado".to_owned())
            }
            _ => failed(&error),
        })?;
    // Dropping the pipe afterwards signals the end of the input.
    if let Some(mut stdin) = child.stdin.take() {
        writeln!(stdin, "{input}").map_err(|error| failed(&error))?;
    }
    let output = child.wait_with_output().map_err(|error| failed(&error))?;
    if !output.status.success() {
        return Err(TtsError::Failed(format!("espeak-ng: {}", output.status)));
    }
    String::from_utf8(output.stdout)
        .map_err(|_| TtsError::Failed("espeak-ng: saída ilegível".to_owned()))
}

fn failed(error: &io::Error) -> TtsError {
    TtsError::Failed(format!("espeak-ng: {error}"))
}

/// Maps espeak's notation to the one Kokoro was trained with, following misaki,
/// the official phonemizer. The order of the replacements matters.
fn to_kokoro(ipa: &str, accent: Accent) -> String {
    const COMMON: &[(&str, &str)] = &[
        ("a^ɪ", "I"),
        ("a^ʊ", "W"),
        ("d^z", "ʣ"),
        ("d^ʒ", "ʤ"),
        ("e^ɪ", "A"),
        ("o^ʊ", "O"),
        ("ə^ʊ", "Q"),
        ("s^s", "S"),
        ("t^s", "ʦ"),
        ("t^ʃ", "ʧ"),
        ("ɔ^ɪ", "Y"),
        ("-", ""),
    ];
    const ENGLISH: &[(&str, &str)] = &[
        ("a^ɪ", "I"),
        ("a^ʊ", "W"),
        ("d^ʒ", "ʤ"),
        ("e^ɪ", "A"),
        ("t^ʃ", "ʧ"),
        ("ɔ^ɪ", "Y"),
        ("ə^l", "ᵊl"),
        ("ʲ", ""),
        ("ɚ", "əɹ"),
        ("r", "ɹ"),
        ("x", "k"),
        ("ç", "k"),
        ("ɐ", "ə"),
        ("ɬ", "l"),
        ("\u{0303}", ""),
    ];
    const AMERICAN: &[(&str, &str)] = &[
        ("o^ʊ", "O"),
        ("ɜːɹ", "ɜɹ"),
        ("ɜː", "ɜɹ"),
        ("ɪə", "iə"),
        ("ː", ""),
        ("ɾ", "T"),
        ("ʔ", "t"),
    ];
    const BRITISH: &[(&str, &str)] = &[("e^ə", "ɛː"), ("iə", "ɪə"), ("ə^ʊ", "Q")];

    let tables: &[&[(&str, &str)]] = match accent {
        Accent::American => &[ENGLISH, AMERICAN],
        Accent::British => &[ENGLISH, BRITISH],
        _ => &[COMMON],
    };
    tables
        .iter()
        .flat_map(|table| table.iter())
        .fold(without_language_flags(ipa.trim()), |text, (from, to)| {
            text.replace(from, to)
        })
        .replace('^', "")
}

/// espeak marks foreign words as in "(en)wɜːd(pt)"; the marks are not phonemes.
fn without_language_flags(ipa: &str) -> String {
    let mut inside = false;
    ipa.chars()
        .filter(|c| match c {
            '(' => {
                inside = true;
                false
            }
            ')' => {
                inside = false;
                false
            }
            _ => !inside,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn punctuation_and_spacing_survive_the_split() {
        assert_eq!(
            split_punctuation("Oi, tudo bem?"),
            [
                Piece::Words("Oi".to_owned()),
                Piece::Mark(','),
                Piece::Words(" tudo bem".to_owned()),
                Piece::Mark('?'),
            ]
        );
    }

    #[test]
    fn lone_accented_vowels_are_read_as_words() {
        let protect = |phrase| protect_vowels(phrase, Accent::Brazilian);
        assert_eq!(protect("Ô Daemon"), "ôh Daemon");
        assert_eq!(protect("É"), "éh");
        assert_eq!(protect("isto é bom"), "isto é bom");
    }

    #[test]
    fn notation_follows_misaki() {
        assert_eq!(to_kokoro("t^ʃˈa^ʊ", Accent::Brazilian), "ʧˈW");
        assert_eq!(to_kokoro("sɐ̃^ʊ̃", Accent::Brazilian), "sɐ̃ʊ̃");
        assert_eq!(to_kokoro("(en)wˈɜːd(pt-br)", Accent::Brazilian), "wˈɜːd");
        assert_eq!(to_kokoro("ɡˈo^ʊ", Accent::American), "ɡˈO");
    }

    #[test]
    fn the_voice_name_defines_the_accent() {
        assert_eq!(Accent::of_voice("pm_alex"), Some(Accent::Brazilian));
        assert_eq!(Accent::of_voice("zf_x"), None);
    }
}
