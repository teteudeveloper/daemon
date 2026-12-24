use std::collections::HashMap;

use regex::{Captures, Regex, RegexBuilder};

/// How to say proper names and foreign terms.
#[derive(Debug, Clone, Default)]
pub struct Pronunciations {
    by_term: HashMap<String, String>,
    /// Absent when there are no terms, since an empty pattern matches everywhere.
    pattern: Option<Regex>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum InvalidPronunciation {
    #[error("há um termo vazio")]
    EmptyTerm,
    #[error("a pronúncia de \"{0}\" só pode ter letras, espaços e hífens")]
    NotReadable(String),
    #[error("o dicionário é grande demais")]
    TooLarge,
}

impl Pronunciations {
    pub fn new(
        entries: impl IntoIterator<Item = (String, String)>,
    ) -> Result<Self, InvalidPronunciation> {
        let mut by_term = HashMap::new();
        for (term, spoken) in entries {
            if term.trim().is_empty() {
                return Err(InvalidPronunciation::EmptyTerm);
            }
            let readable = spoken.chars().any(char::is_alphabetic)
                && spoken
                    .chars()
                    .all(|c| c.is_alphabetic() || matches!(c, ' ' | '-' | '\''));
            if !readable {
                return Err(InvalidPronunciation::NotReadable(term));
            }
            by_term.insert(term.trim().to_lowercase(), spoken);
        }
        let pattern = compile(by_term.keys())?;
        Ok(Self { by_term, pattern })
    }

    pub(super) fn apply(&self, text: &str) -> String {
        let Some(pattern) = &self.pattern else {
            return text.to_owned();
        };
        pattern
            .replace_all(text, |found: &Captures<'_>| {
                self.by_term
                    .get(&found[0].to_lowercase())
                    .cloned()
                    .unwrap_or_else(|| found[0].to_owned())
            })
            .into_owned()
    }
}

fn compile<'a>(
    terms: impl Iterator<Item = &'a String>,
) -> Result<Option<Regex>, InvalidPronunciation> {
    let mut terms: Vec<&String> = terms.collect();
    if terms.is_empty() {
        return Ok(None);
    }
    // Longer terms first, so that "GitHub" wins over "Git".
    terms.sort_by_key(|term| std::cmp::Reverse(term.len()));
    let alternatives: Vec<String> = terms.iter().map(|term| whole_word(term)).collect();
    RegexBuilder::new(&alternatives.join("|"))
        .case_insensitive(true)
        .build()
        .map(Some)
        .map_err(|_| InvalidPronunciation::TooLarge)
}

/// A word boundary only makes sense next to a letter or digit; "C++" has none at the end.
fn whole_word(term: &str) -> String {
    let edge = |c: Option<char>| {
        if c.is_some_and(char::is_alphanumeric) {
            r"\b"
        } else {
            ""
        }
    };
    format!(
        "{}{}{}",
        edge(term.chars().next()),
        regex::escape(term),
        edge(term.chars().next_back())
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreadable_entries_are_refused() {
        for (term, spoken) in [("", "a"), ("x", ""), ("x", "a1"), ("x", "**")] {
            assert!(Pronunciations::new([(term.to_owned(), spoken.to_owned())]).is_err());
        }
    }

    #[test]
    fn terms_with_symbols_are_matched() {
        let terms = [("C++".to_owned(), "cê mais mais".to_owned())];
        let pronunciations = Pronunciations::new(terms).unwrap();
        assert_eq!(pronunciations.apply("em C++, sim"), "em cê mais mais, sim");
    }
}
