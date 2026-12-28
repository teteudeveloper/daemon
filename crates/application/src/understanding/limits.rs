use std::sync::LazyLock;

use daemon_domain::text::fold;
use regex::Regex;

use super::commands::without_courtesy;
use crate::pattern;

pub fn recognize(request: &str) -> Option<&'static str> {
    static LIMITS: LazyLock<Vec<(Regex, &str)>> = LazyLock::new(|| {
        [
            (
                r"^(?:desbloque\w+|destranc\w+) (?:a |o |minha |meu )?(?:tela|computador|pc|notebook|sessao)$",
                "Desbloquear a tela eu não consigo, porque precisa da sua senha no computador.",
            ),
            (
                r"^(?:deslig\w+|reinici\w+|suspend\w+) (?:o )?(?:computador|pc|notebook|sistema) (?:daqui|em \w+ (?:hora|minuto)|as \w+|a meia|ao meio|depois de|quando)\b",
                "Ainda não sei agendar isso. Posso fazer agora, se você pedir sem o horário.",
            ),
            (
                r"^(?:deslig\w+|apag\w+) (?:a |o )?(?:tela|monitor)$",
                "Ainda não sei apagar só a tela, mas posso bloquear.",
            ),
            (
                r"^(?:fech\w+|encerr\w+) (?:a |as |essa |esta |todas as )?(?:aba|abas|guia|guias)\b",
                "Ainda não sei fechar só uma aba, mas posso fechar o navegador inteiro.",
            ),
            (
                r"^(?:fech\w+|encerr\w+) (?:tudo|todos os (?:programas|aplicativos)|todas as janelas)$",
                "Ainda não sei fechar tudo de uma vez. Me diz qual programa eu fecho.",
            ),
            (
                r"\btela cheia\b",
                "Ainda não sei mexer na tela cheia.",
            ),
        ]
        .into_iter()
        .map(|(rule, answer)| (pattern(rule), answer))
        .collect()
    });
    let folded = fold(request);
    let text = without_courtesy(&folded);
    LIMITS
        .iter()
        .find_map(|(rule, answer)| rule.is_match(text).then_some(*answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_done_is_said() {
        for (request, part) in [
            ("Desbloqueia a tela.", "senha"),
            ("desliga o computador daqui a uma hora", "agendar"),
            ("desliga o pc às 23 horas", "agendar"),
            ("desliga a tela", "bloquear"),
            ("fecha a aba do YouTube", "navegador"),
            ("fecha tudo", "qual programa"),
            ("coloca o vídeo em tela cheia", "tela cheia"),
        ] {
            let answer = recognize(request).unwrap_or_else(|| panic!("{request}"));
            assert!(answer.contains(part), "{request}: {answer}");
        }
        for request in [
            "bloqueia a tela",
            "desliga o computador",
            "desliga o computador agora",
            "fecha o Chrome",
            "fecha todas as janelas do Firefox",
            "abre o YouTube",
        ] {
            assert_eq!(recognize(request), None, "{request}");
        }
    }
}
