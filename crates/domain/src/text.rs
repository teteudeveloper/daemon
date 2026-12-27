//! Text comparison that ignores how a phrase happened to be transcribed.

/// Lowercases, strips accents and punctuation, and collapses whitespace.
pub fn fold(text: &str) -> String {
    let mapped: String = text
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !is_combining_mark(*c))
        .map(strip_accent)
        .map(|c| if c.is_alphanumeric() { c } else { ' ' })
        .collect();
    collapse_whitespace(&mapped)
}

pub(crate) fn is_combining_mark(c: char) -> bool {
    ('\u{0300}'..='\u{036F}').contains(&c)
}

pub(crate) fn strip_accent(c: char) -> char {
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

pub(crate) fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// 1.0 for equal words, 0.0 for entirely different ones.
pub fn similarity(a: &str, b: &str) -> f64 {
    let longest = a.chars().count().max(b.chars().count());
    if longest == 0 {
        return 0.0;
    }
    1.0 - edit_distance(a, b) as f64 / longest as f64
}

fn edit_distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, from) in a.chars().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, to) in b.iter().enumerate() {
            let substitution = diagonal + usize::from(from != *to);
            diagonal = row[j + 1];
            row[j + 1] = substitution.min(row[j] + 1).min(diagonal + 1);
        }
    }
    row[b.len()]
}

/// Too common to tell what a text is about.
const COMMON: &[&str] = &[
    "a", "ao", "as", "com", "como", "da", "das", "de", "do", "dos", "e", "ela", "ele", "em", "era",
    "essa", "esse", "esta", "eu", "foi", "isso", "isto", "ja", "la", "mais", "mas", "me", "meu",
    "meus", "minha", "minhas", "muito", "na", "nao", "nas", "no", "nos", "o", "os", "ou", "para",
    "pela", "pelo", "por", "pra", "qual", "quando", "que", "quem", "se", "ser", "seu", "sobre",
    "sua", "tem", "um", "uma", "voce",
];

fn words(text: &str) -> Vec<String> {
    fold(text)
        .split(' ')
        .filter(|word| word.len() > 1 && !COMMON.contains(word))
        .map(str::to_owned)
        .collect()
}

/// How many of the words of `query` are in `text`, from 0 to 1.
pub fn relevance(query: &str, text: &str) -> f64 {
    let (query, text) = (words(query), words(text));
    if query.is_empty() {
        return 0.0;
    }
    let found = query
        .iter()
        .filter(|word| text.iter().any(|other| same_root(word, other)))
        .count();
    found as f64 / query.len() as f64
}

/// "Viagem" and "viagens", "trabalho" and "trabalha".
fn same_root(a: &str, b: &str) -> bool {
    let common = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    let longest = a.chars().count().max(b.chars().count());
    a == b || (common >= 4 && longest - common <= 3)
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
    fn only_meaningful_words_count() {
        assert_eq!(
            relevance("a viagem para Recife", "Viagens: Recife em maio"),
            1.0
        );
        assert_eq!(
            relevance("qual é o meu time", "meu aniversário é em maio"),
            0.0
        );
        assert_eq!(relevance("o que é isso", "isso é o que foi dito"), 0.0);
    }
}
