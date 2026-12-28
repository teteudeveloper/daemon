use std::sync::LazyLock;

use daemon_domain::{text::fold, tool_names};
use regex::Regex;

use crate::pattern;

struct Kind {
    tools: &'static [&'static str],
    first_person: Regex,
    passive: Regex,
}

fn kind(
    tools: &'static [&'static str],
    infinitives: &str,
    gerunds: &str,
    past: &str,
    participles: &str,
) -> Kind {
    Kind {
        tools,
        first_person: pattern(&format!(
            r"\b(?:(?:vou|irei) (?:\w+ )?(?:{infinitives})|estou (?:{gerunds})|(?:{past}))\b|^(?:{gerunds})\b"
        )),
        passive: pattern(&format!(
            r"\b(?:foi|foram|esta|estao|ja esta|sera) (?:{participles})(?:a|o|as|os)\b"
        )),
    }
}

static KINDS: LazyLock<Vec<Kind>> = LazyLock::new(|| {
    vec![
        kind(
            &[
                tool_names::OPEN_FILE,
                tool_names::OPEN_APPLICATION,
                tool_names::OPEN_WEBSITE,
            ],
            "abrir|iniciar",
            "abrindo|iniciando",
            "abri|iniciei",
            "abert|iniciad",
        ),
        kind(
            &[tool_names::CLOSE_APPLICATION, tool_names::FORCE_CLOSE],
            "fechar|encerrar",
            "fechando|encerrando",
            "fechei|encerrei",
            "fechad|encerrad",
        ),
        kind(
            &[tool_names::TRASH_FILE],
            "apagar|excluir|deletar",
            "apagando|excluindo|deletando",
            "apaguei|exclui|deletei",
            "apagad|excluid|deletad",
        ),
        kind(
            &[tool_names::MOVE_FILE, tool_names::TRASH_FILE],
            "mover",
            "movendo",
            "movi",
            "movid",
        ),
        kind(
            &[tool_names::RENAME_FILE],
            "renomear",
            "renomeando",
            "renomeei",
            "renomead",
        ),
        kind(
            &[tool_names::VOLUME, tool_names::MEDIA],
            "aumentar|abaixar|diminuir|reduzir|ajustar|silenciar|pausar|tocar|pular",
            "aumentando|abaixando|diminuindo|reduzindo|ajustando|silenciando|pausando|tocando",
            "aumentei|abaixei|diminui|reduzi|ajustei|silenciei|pausei|pulei",
            "aumentad|abaixad|diminuid|reduzid|ajustad|silenciad|pausad",
        ),
        kind(
            &[tool_names::POWER],
            "desligar|reiniciar|suspender|bloquear",
            "desligando|reiniciando|suspendendo|bloqueando",
            "desliguei|reiniciei|suspendi|bloqueei",
            "desligad|reiniciad|suspens|bloquead",
        ),
        kind(
            &[
                tool_names::FIND_FILE,
                tool_names::SYSTEM_INFO,
                tool_names::WEB_SEARCH,
                tool_names::WEATHER,
            ],
            "pesquisar|verificar|procurar|buscar|checar|consultar|localizar",
            "pesquisando|verificando|procurando|buscando|checando|consultando|localizando",
            "pesquisei|procurei|busquei|chequei|consultei",
            "verificad|consultad",
        ),
        kind(
            &[tool_names::INSTALL_PACKAGE],
            "instalar",
            "instalando",
            "instalei",
            "instalad",
        ),
        kind(
            &[
                tool_names::RUN_COMMAND,
                tool_names::RUN_FILE,
                tool_names::RUN_SHELL,
            ],
            "baixar|enviar|criar|executar|salvar",
            "baixando|enviando|criando|executando|salvando",
            "baixei|enviei|criei|executei|salvei",
            "baixad|enviad|executad|salv",
        ),
        kind(&[], "agendar", "agendando", "agendei", "agendad"),
    ]
});

pub fn is_unfounded(sentence: &str, performed: &[String], ordered: bool) -> bool {
    let text = fold(sentence);
    if text.split(' ').any(|word| word == "nao") {
        return false;
    }
    if ordered && performed.is_empty() && pretends(&text) {
        return true;
    }
    if sentence.trim_end().ends_with('?') {
        return false;
    }
    KINDS.iter().any(|kind| {
        let claimed =
            kind.first_person.is_match(&text) || (ordered && kind.passive.is_match(&text));
        let done = performed
            .iter()
            .any(|tool| kind.tools.contains(&tool.as_str()));
        claimed && !done
    })
}

fn pretends(text: &str) -> bool {
    static PRETENCE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:poe|ponho|abre|abro|fecha|fecho|aumenta|aumento|abaixa|abaixo|diminui|diminuo|coloca|coloco|pronto|prontinho|feito)\b|\b(?:ja (?:ta|esta)|ta feito|esta feito|deixei|botei|coloquei)\b",
        )
    });
    PRETENCE.is_match(text)
}

pub fn admits_failure(sentence: &str) -> bool {
    static FAILURE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:nao|nenhum|nenhuma|nada|falh\w+|erros?|problemas?|infelizmente|impossivel|sem sucesso)\b",
        )
    });
    sentence.trim_end().ends_with('?') || FAILURE.is_match(&fold(sentence))
}

pub fn pretends_abroad(sentence: &str) -> bool {
    static CLAIM: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?x)^(?:done|all\ set|sure|listo|hecho|fatto)\b
            | \bi\ (?:have\ |ve\ |just\ |ll\ |will\ |am\ |m\ )*(?:open|clos|delet|mov|renam|paus|play|turn|set|lock|install|creat|sent|mut|increas|lower|rais|r[au]n)\w*
            | ^(?:opening|closing|deleting|moving|pausing|playing|turning|setting|locking|installing|creating|running)\b
            | \b(?:is|are)\ now\ (?:open|closed|playing|paused|muted|set)
            | \b(?:he|ya|estoy)\ \w+(?:ado|ido|ando|iendo|to)\b
            | ^(?:abri|cerre|borre|movi|puse|subi|baje|abriendo|cerrando)\b
            | \b(?:ho|sto)\ \w+(?:ato|uto|ito|so|to|ando|endo)\b",
        )
    });
    let text = fold(sentence);
    !admits_failure_abroad(sentence) && CLAIM.is_match(&text)
}

pub fn admits_failure_abroad(sentence: &str) -> bool {
    static FAILURE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:not|no|non|nothing|nada|niente|t|cannot|unable|fail\w*|fall\w*|error\w*|sorry|siento|unfortunately|purtroppo)\b",
        )
    });
    sentence.trim_end().ends_with('?') || FAILURE.is_match(&fold(sentence))
}

pub fn is_order(request: &str) -> bool {
    static ORDER: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:abr[aei]|abrir|abrisse|fech[ae]|fechar|fechasse|encerr[ae]|apagu?[ae]|apagar|exclu[ai]|delet[ae]|mov[ae]|mover|renomei[ae]|aument[ae]|abaix[ae]|diminu[ai]|reduz|pausa|pause|toc[ae]|toque|deslig[ae]|desligue|reinici[ae]|suspend[ae]|bloquei[ae]|instal[ae]|baix[ae]|envi[ae]|mand[ae]|cri[ae]|agend[ae]|execut[ae]|salv[ae]|coloc[ae]|coloque|deix[ae]|bot[ae]|poe|inici[ae])\b",
        )
    });
    static QUESTION: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:como|qual|quais|quando|quem|por que|porque|o que|(?:me )?(?:explica|explique|ensina|ensine))\b",
        )
    });
    let text = fold(request);
    ORDER.is_match(&text) && !QUESTION.is_match(&text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claims_are_noticed_in_other_languages() {
        for sentence in [
            "I've opened Firefox for you.",
            "Opening Firefox.",
            "Done!",
            "He abierto Firefox.",
            "Ho aperto Firefox.",
            "Sto aprendo Firefox.",
        ] {
            assert!(pretends_abroad(sentence), "{sentence}");
        }
        for sentence in [
            "I couldn't open Firefox.",
            "Which program do you mean?",
            "No he abierto nada.",
            "Firefox is a browser.",
        ] {
            assert!(!pretends_abroad(sentence), "{sentence}");
        }
        assert!(admits_failure_abroad("I couldn't find that file."));
        assert!(!admits_failure_abroad("I found the file."));
    }

    #[test]
    fn promises_need_a_tool() {
        let opened = ["open_file".to_owned()];
        for sentence in [
            "Vou abrir para o senhor Carlos.",
            "Abri o contrato, senhor Carlos.",
            "Estou abrindo o arquivo.",
            "Abrindo o contrato.",
            "O arquivo foi aberto.",
        ] {
            assert!(is_unfounded(sentence, &[], true), "{sentence}");
            assert!(!is_unfounded(sentence, &opened, true), "{sentence}");
        }
        for sentence in [
            "Põe o Firefox aberto pra você, já tá.",
            "Põe o som pra baixo um pouco, tá bom?",
            "Prontinho!",
        ] {
            assert!(is_unfounded(sentence, &[], true), "{sentence}");
        }
        assert!(!is_unfounded("Pronto.", &opened, true));
        assert!(!is_unfounded("Abre o menu e escolha Salvar.", &[], false));
        assert!(is_unfounded("Aumentei o volume.", &opened, true));
        assert!(is_unfounded("Instalei o programa.", &opened, true));
    }

    #[test]
    fn ordinary_answers_pass() {
        for sentence in [
            "O Canal do Panamá foi aberto em 1914.",
            "Vou explicar de um jeito simples.",
            "Não abri o arquivo, porque não o encontrei.",
            "Quer que eu abra o contrato?",
            "Ainda não sei instalar programas.",
            "Encontrei o contrato em Documentos.",
        ] {
            assert!(!is_unfounded(sentence, &[], false), "{sentence}");
        }
    }

    #[test]
    fn orders_are_told_from_questions() {
        assert!(is_order("acha o PDF mais recente e abre"));
        assert!(is_order("Apague o rascunho"));
        assert!(!is_order("como abrir um arquivo zip?"));
        assert!(!is_order("quando o canal do Panamá foi aberto?"));
    }
}
