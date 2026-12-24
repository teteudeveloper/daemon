use crate::vocabulary::token;

/// Kokoro accepts 512 tokens, two of which mark the start and the end.
pub(crate) const MAX_TOKENS: usize = 510;

/// Drops phonemes the model does not know and splits what exceeds its limit,
/// preferring the pauses a person would make.
pub(crate) fn split(phonemes: &str) -> Vec<String> {
    let known: Vec<char> = phonemes.chars().filter(|c| token(*c).is_some()).collect();
    let mut chunks = Vec::new();
    let mut rest = known.as_slice();
    while !rest.is_empty() {
        let (chunk, remaining) = rest.split_at(cut_point(rest));
        let chunk: String = chunk.iter().collect();
        let chunk = chunk.trim();
        if chunk.chars().any(char::is_alphabetic) {
            chunks.push(chunk.to_owned());
        }
        rest = remaining;
    }
    chunks
}

fn cut_point(phonemes: &[char]) -> usize {
    if phonemes.len() <= MAX_TOKENS {
        return phonemes.len();
    }
    let window = &phonemes[..MAX_TOKENS];
    [".!?…;:—", ",", " "]
        .into_iter()
        .find_map(|marks| window.iter().rposition(|c| marks.contains(*c)))
        .map_or(MAX_TOKENS, |position| position + 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn short_input_is_kept_whole() {
        assert_eq!(split("olˈa, mˈundʊ."), ["olˈa, mˈundʊ."]);
        assert!(split(" ,. ").is_empty());
    }

    #[test]
    fn long_input_is_cut_at_the_best_pause() {
        let text = format!(
            "{}, {} {}",
            "a".repeat(300),
            "b".repeat(150),
            "d".repeat(400)
        );
        let chunks = split(&text);
        assert_eq!(chunks[0], format!("{},", "a".repeat(300)));
        assert!(
            chunks
                .iter()
                .all(|chunk| chunk.chars().count() <= MAX_TOKENS)
        );
        assert_eq!(split(&"a".repeat(1100)).len(), 3);
    }
}
