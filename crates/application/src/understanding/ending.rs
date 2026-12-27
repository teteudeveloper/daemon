use std::{sync::LazyLock, time::Duration};

use daemon_domain::text::fold;

use super::{commands, controls, noise::is_noise, reminders};

const COMPLETE: Duration = Duration::from_millis(450);
const UNSURE: Duration = Duration::from_millis(900);
const TELLING: Duration = Duration::from_millis(1_500);
const LONG: usize = 20;

static DANGLING: LazyLock<Vec<&str>> = LazyLock::new(|| {
    "a o as os um uma uns umas e ou mas que de do da dos das em no na nos nas com sem para pra pro \
     por pelo pela se porque pois quando onde como qual quais quem entao tipo ate sobre entre ao aos \
     meu minha meus minhas seu sua seus suas esse essa este esta aquele aquela num numa eu ele ela \
     tambem assim ai hum ahn eh uhm the and or but of to with i my"
        .split_whitespace()
        .collect()
});
const ANSWERS: &[&str] = &[
    "sim", "nao", "pode", "isso", "claro", "quero", "cancela", "confirmo", "obrigado", "obrigada",
    "valeu", "oi", "ola",
];

pub fn patience(text: &str) -> Option<Duration> {
    let trimmed = text.trim_end();
    let folded = fold(text);
    let words: Vec<&str> = folded.split_whitespace().collect();
    let last = words.last()?;
    if ANSWERS.contains(&folded.trim())
        || controls::recognize(text).is_some()
        || reminders::recognize(text)
            .is_some_and(|request| request != reminders::ReminderRequest::WithoutTime)
    {
        return Some(COMPLETE);
    }
    if is_noise(text, false) || trimmed.ends_with("...") || trimmed.ends_with(['…', ',', '-', ':'])
    {
        return None;
    }
    let is_question = trimmed.ends_with('?');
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
