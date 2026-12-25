//! Tells a request from what is left when nobody asked for anything.

use daemon_domain::text::fold;

/// The transcriber learned from subtitles, and writes these over noises.
const INVENTED: &[&str] = &[
    "amara org",
    "legendas pela comunidade",
    "legendado por",
    "legenda adriana zanotto",
    "inscreva se no canal",
    "se inscreva no canal",
    "deixe seu like",
    "obrigado por assistir",
    "obrigada por assistir",
    "o nome do assistente e",
];
/// Sounds of someone thinking or reacting.
const SOUNDS: &[&str] = &[
    "a", "ah", "aham", "ahn", "ai", "e", "eh", "ha", "han", "hein", "hm", "hmm", "hum", "ih", "ne",
    "o", "oh", "opa", "ta", "tsc", "uai", "ue", "uh", "uhum", "um", "musica", "risos", "aplausos",
];
/// An answer in a conversation, but not the beginning of one.
const REACTIONS: &[&str] = &[
    "beleza", "bom", "certo", "claro", "entendi", "isso", "legal", "nao", "obrigada", "obrigado",
    "ok", "sim", "tchau", "valeu", "tudo", "bem",
];

/// `talking` is whether the assistant has just said something, which makes a
/// single "sim" meaningful.
pub fn is_noise(text: &str, talking: bool) -> bool {
    let text = fold(text);
    if INVENTED.iter().any(|invented| text.contains(invented)) {
        return true;
    }
    let mut words = text.split_whitespace().peekable();
    // "Tudo bem?" by itself is a greeting.
    if words.peek().is_none() {
        return true;
    }
    words.all(|word| SOUNDS.contains(&word) || (!talking && REACTIONS.contains(&word)))
        && !(text == "tudo bem" || text == "e ai" || text == "opa")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn noises_are_not_requests() {
        for text in [
            "",
            "...",
            "Hum.",
            "É, né?",
            "Legendas pela comunidade Amara.org",
            "[Música]",
            "Obrigado.",
            "Tá bom.",
        ] {
            assert!(is_noise(text, false), "{text}");
        }
    }

    #[test]
    fn requests_and_answers_are_kept() {
        for text in [
            "oi",
            "e aí?",
            "Tudo bem?",
            "que horas são",
            "para",
            "abre o Spotify",
        ] {
            assert!(!is_noise(text, false), "{text}");
        }
        for text in ["sim", "Não.", "obrigado"] {
            assert!(!is_noise(text, true), "{text}");
        }
    }
}
