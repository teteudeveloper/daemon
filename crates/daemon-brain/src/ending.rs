//! Guesses, from the words, whether a person has finished talking.

use std::{sync::LazyLock, time::Duration};

use daemon_domain::text::fold;

use crate::{commands, controls, noise::is_noise};

/// A complete request does not need more than a breath.
const COMPLETE: Duration = Duration::from_millis(450);
/// It could end here, or go on.
const UNSURE: Duration = Duration::from_millis(900);
/// Whoever tells something long stops to think now and then.
const TELLING: Duration = Duration::from_millis(1_500);
/// In words, what makes it long.
const LONG: usize = 20;

/// Nobody ends a sentence with these.
static DANGLING: LazyLock<Vec<&str>> = LazyLock::new(|| {
    "a o as os um uma uns umas e ou mas que de do da dos das em no na nos nas com sem para pra pro \
     por pelo pela se porque pois quando onde como qual quais quem entao tipo ate sobre entre ao aos \
     meu minha meus minhas seu sua seus suas esse essa este esta aquele aquela num numa eu ele ela \
     tambem assim ai hum ahn eh uhm the and or but of to with i my"
        .split_whitespace()
        .collect()
});
/// Whole answers by themselves.
const ANSWERS: &[&str] = &[
    "sim", "nao", "pode", "isso", "claro", "quero", "cancela", "confirmo", "obrigado", "obrigada",
    "valeu", "oi", "ola",
];

/// How much silence is enough after these words. Nothing means that something
/// is clearly missing, and that it is worth waiting as long as allowed.
pub fn patience(text: &str) -> Option<Duration> {
    let trimmed = text.trim_end();
    let folded = fold(text);
    let words: Vec<&str> = folded.split_whitespace().collect();
    let last = words.last()?;
    // "Para" alone is an order, and not the beginning of something.
    if ANSWERS.contains(&folded.trim()) || controls::recognize(text).is_some() {
        return Some(COMPLETE);
    }
    if is_noise(text, false) || trimmed.ends_with("...") || trimmed.ends_with(['…', ',', '-', ':'])
    {
        return None;
    }
    let is_question = trimmed.ends_with('?');
    // "Como?" and "por quê?" are questions, and "abre o?" is not.
    if DANGLING.contains(last)
        && !(is_question && matches!(*last, "que" | "como" | "onde" | "quem" | "qual" | "quando"))
    {
        return None;
    }
    Some(if is_question || commands::recognize(text).is_some() {
        COMPLETE
    } else if words.len() > LONG {
        TELLING
    } else {
        UNSURE
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complete_requests_are_answered_at_once() {
        for text in [
            "Que horas são?",
            "Aumenta o volume.",
            "Abre o Spotify.",
            "para",
            "Sim.",
            "Por quê?",
            "Qual é a capital da Austrália?",
        ] {
            assert_eq!(patience(text), Some(COMPLETE), "{text}");
        }
    }

    #[test]
    fn unfinished_sentences_are_waited_for() {
        for text in [
            "",
            "Hum.",
            "Abre o.",
            "Eu queria saber se.",
            "Eu fui no mercado e aí...",
            "Então, eu tava pensando,",
            "Me explica como funciona o",
        ] {
            assert_eq!(patience(text), None, "{text}");
        }
    }

    #[test]
    fn what_could_go_on_waits_a_little() {
        assert_eq!(patience("Eu gosto muito de café."), Some(UNSURE));
        let story = "Ontem eu fui na casa do meu primo ".repeat(4) + "conversar.";
        assert_eq!(patience(&story), Some(TELLING));
    }
}
