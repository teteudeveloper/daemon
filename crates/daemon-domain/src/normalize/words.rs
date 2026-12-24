use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::pattern;
use crate::text::strip_accent;

/// Replaces links and long paths with something short enough to listen to.
pub(super) fn shorten_links_and_paths(text: &str) -> String {
    static URL: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?i)(\blink\s+)?(?:https?://|www\.)[^\s)>\]]*[^\s)>\].,;:!?]"));
    static PATH: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r#"(^|[\s("'“])(?:~|\.{1,2})?(?:/[\p{L}\d_.@+-]+)*/([\p{L}\d_.@+-]*[\p{L}\d_@+-])/?"#,
        )
    });

    let text = URL.replace_all(text, |c: &Captures<'_>| {
        if c.get(1).is_some() {
            "link"
        } else {
            "um link"
        }
    });
    PATH.replace_all(&text, "$1$2").into_owned()
}

/// Expands abbreviations, file names, acronyms and symbols.
pub(super) fn expand(text: &str) -> String {
    let text = expand_abbreviations(text);
    let text = expand_dots(&text);
    let text = expand_acronyms(&text);
    expand_symbols(&text)
}

fn expand_abbreviations(text: &str) -> String {
    const ABBREVIATIONS: &[(&str, &str)] = &[
        ("p. ex.", "por exemplo"),
        ("sra.", "senhora"),
        ("sr.", "senhor"),
        ("dra.", "doutora"),
        ("dr.", "doutor"),
        ("prof.", "professor"),
        ("av.", "avenida"),
        ("pág.", "página"),
        ("obs.", "observação"),
        ("aprox.", "aproximadamente"),
        ("vs.", "versus"),
        ("nº", "número"),
        ("n.º", "número"),
        // The final mark stays, because "etc." usually ends the sentence.
        ("etc.", "etcétera."),
    ];
    static ABBREVIATION: LazyLock<Regex> = LazyLock::new(|| {
        let known: Vec<String> = ABBREVIATIONS
            .iter()
            .map(|(short, _)| regex::escape(short))
            .collect();
        pattern(&format!(r"(?i)\b(?:{})", known.join("|")))
    });
    ABBREVIATION
        .replace_all(text, |c: &Captures<'_>| {
            let found = c[0].to_lowercase();
            ABBREVIATIONS
                .iter()
                .find(|(short, _)| *short == found)
                .map_or_else(|| c[0].to_owned(), |(_, long)| (*long).to_owned())
        })
        .into_owned()
}

/// Reads the dot in names such as "nota.pdf" and "google.com".
fn expand_dots(text: &str) -> String {
    static DOTTED_NAME: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"[\p{L}\d_-]+(?:\.[a-z][a-z\d]*)+\b"));
    DOTTED_NAME
        .replace_all(text, |c: &Captures<'_>| {
            let mut parts = c[0].split('.');
            let name = parts.next().unwrap_or_default().to_owned();
            parts.fold(name, |spoken, part| {
                let part = if part.chars().any(is_vowel) {
                    part.to_owned()
                } else {
                    part.to_uppercase()
                };
                format!("{spoken} ponto {part}")
            })
        })
        .into_owned()
}

fn expand_acronyms(text: &str) -> String {
    static ACRONYM: LazyLock<Regex> = LazyLock::new(|| pattern(r"\b(\p{Lu}{2,})(s?)\b"));
    static LONE_CONSONANT: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"\b[B-DF-HJ-NP-TV-Zb-df-hj-np-tv-z]\b"));

    let text = ACRONYM.replace_all(text, |c: &Captures<'_>| {
        if is_read_as_word(&c[1]) {
            c[0].to_lowercase()
        } else {
            spell(&c[1]) + &c[2]
        }
    });
    LONE_CONSONANT
        .replace_all(&text, |c: &Captures<'_>| spell(&c[0]))
        .into_owned()
}

/// Short acronyms are spelled; longer ones are read when they look like a word.
fn is_read_as_word(acronym: &str) -> bool {
    const SHORT_WORDS: &[&str] = &[
        "RAM", "ROM", "PIX", "SUS", "PIN", "LED", "SIM", "OK", "EU", "DE", "DO", "DA", "EM", "NO",
        "NA", "OU", "UM", "UMA", "QUE", "COM", "POR", "SEM", "SE", "OS", "AS", "AO", "ELE", "ELA",
        "MAS", "VAI", "TEM", "FIM",
    ];
    if SHORT_WORDS.contains(&acronym) || !acronym.is_ascii() {
        return true;
    }
    let mut consonants = 0;
    let longest_cluster = acronym.chars().fold(0, |longest, c| {
        consonants = if is_vowel(c) { 0 } else { consonants + 1 };
        longest.max(consonants)
    });
    acronym.len() >= 4 && longest_cluster <= 2
}

fn is_vowel(c: char) -> bool {
    c.to_lowercase()
        .any(|c| matches!(strip_accent(c), 'a' | 'e' | 'i' | 'o' | 'u'))
}

fn spell(letters: &str) -> String {
    letters
        .chars()
        .filter_map(letter_name)
        .collect::<Vec<_>>()
        .join(" ")
}

fn letter_name(letter: char) -> Option<&'static str> {
    Some(match letter.to_ascii_lowercase() {
        'a' => "a",
        'b' => "bê",
        'c' => "cê",
        'd' => "dê",
        'e' => "é",
        'f' => "éfe",
        'g' => "gê",
        'h' => "agá",
        'i' => "i",
        'j' => "jota",
        'k' => "cá",
        'l' => "éle",
        'm' => "eme",
        'n' => "ene",
        'o' => "ó",
        'p' => "pê",
        'q' => "quê",
        'r' => "érre",
        's' => "ésse",
        't' => "tê",
        'u' => "u",
        'v' => "vê",
        'w' => "dáblio",
        'x' => "xis",
        'y' => "ípsilon",
        'z' => "zê",
        _ => return None,
    })
}

fn expand_symbols(text: &str) -> String {
    static SLASH: LazyLock<Regex> = LazyLock::new(|| pattern(r"(\p{L})/(\p{L})"));
    static SPACED_DASH: LazyLock<Regex> = LazyLock::new(|| pattern(r"\s+[-–—]+\s+"));

    let text = text.replace("e/ou", "e ou");
    let text = SLASH.replace_all(&text, "$1 barra $2");
    let text = SPACED_DASH.replace_all(&text, ", ");
    text.chars().fold(String::new(), |mut spoken, c| {
        match c {
            '&' => spoken.push_str(" e "),
            '+' => spoken.push_str(" mais "),
            '=' => spoken.push_str(" igual a "),
            '@' => spoken.push_str(" arroba "),
            '<' => spoken.push_str(" menor que "),
            '>' => spoken.push_str(" maior que "),
            '%' => spoken.push_str(" por cento "),
            '|' => spoken.push_str(", "),
            _ => spoken.push(c),
        }
        spoken
    })
}
