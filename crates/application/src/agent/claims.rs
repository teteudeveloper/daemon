//! Finds answers that promise or report an action. Small models sometimes say
//! "abri o arquivo" without calling any tool, and that must not be spoken.

use std::sync::LazyLock;

use daemon_domain::text::fold;
use regex::Regex;

use crate::pattern;

/// Each kind of action: the tools that perform it, how it is promised or
/// reported, and how its result is described.
struct Kind {
    tools: &'static [&'static str],
    /// "vou abrir", "abri"
    first_person: Regex,
    /// "foi aberto"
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
            &["open_file", "open_application"],
            "abrir|iniciar",
            "abrindo|iniciando",
            "abri|iniciei",
            "abert|iniciad",
        ),
        kind(
            &["close_application", "force_close"],
            "fechar|encerrar",
            "fechando|encerrando",
            "fechei|encerrei",
            "fechad|encerrad",
        ),
        kind(
            &["trash_file"],
            "apagar|excluir|deletar",
            "apagando|excluindo|deletando",
            "apaguei|exclui|deletei",
            "apagad|excluid|deletad",
        ),
        kind(
            &["move_file", "trash_file"],
            "mover",
            "movendo",
            "movi",
            "movid",
        ),
        kind(
            &["rename_file"],
            "renomear",
            "renomeando",
            "renomeei",
            "renomead",
        ),
        kind(
            &["volume", "media"],
            "aumentar|abaixar|diminuir|reduzir|ajustar|silenciar|pausar|tocar|pular",
            "aumentando|abaixando|diminuindo|reduzindo|ajustando|silenciando|pausando|tocando",
            "aumentei|abaixei|diminui|reduzi|ajustei|silenciei|pausei|pulei",
            "aumentad|abaixad|diminuid|reduzid|ajustad|silenciad|pausad",
        ),
        kind(
            &["power"],
            "desligar|reiniciar|suspender|bloquear",
            "desligando|reiniciando|suspendendo|bloqueando",
            "desliguei|reiniciei|suspendi|bloqueei",
            "desligad|reiniciad|suspens|bloquead",
        ),
        kind(
            &["find_file", "system_info", "web_search", "weather"],
            "pesquisar|verificar|procurar|buscar|checar|consultar|localizar",
            "pesquisando|verificando|procurando|buscando|checando|consultando|localizando",
            "pesquisei|procurei|busquei|chequei|consultei",
            "verificad|consultad",
        ),
        // Nothing does these yet.
        kind(
            &[],
            "instalar|baixar|enviar|criar|agendar|executar|salvar",
            "instalando|baixando|enviando|criando|agendando|executando|salvando",
            "instalei|baixei|enviei|criei|agendei|executei|salvei",
            "instalad|baixad|enviad|agendad|executad|salv",
        ),
    ]
});

/// Whether a sentence speaks of an action that no tool performed.
///
/// `ordered` tells that the user asked for an action. Otherwise "o canal foi
/// aberto em 1914" is just an answer.
pub fn is_unfounded(sentence: &str, performed: &[String], ordered: bool) -> bool {
    let text = fold(sentence);
    // "Não abri", "quer que eu abra?" and the like promise nothing.
    if sentence.trim_end().ends_with('?') || text.split(' ').any(|word| word == "nao") {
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

/// Whether a sentence tells that something did not work.
pub fn admits_failure(sentence: &str) -> bool {
    static FAILURE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:nao|nenhum|nenhuma|nada|falh\w+|erros?|problemas?|infelizmente|impossivel|sem sucesso)\b",
        )
    });
    // A question is the other honest way out.
    sentence.trim_end().ends_with('?') || FAILURE.is_match(&fold(sentence))
}

/// Whether a request asks for something to be done.
pub fn is_order(request: &str) -> bool {
    static ORDER: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:abr[aei]|abrir|fech[ae]|fechar|encerr[ae]|apagu?[ae]|apagar|exclu[ai]|delet[ae]|mov[ae]|mover|renomei[ae]|aument[ae]|abaix[ae]|diminu[ai]|reduz|pausa|pause|toc[ae]|toque|deslig[ae]|desligue|reinici[ae]|suspend[ae]|bloquei[ae]|instal[ae]|baix[ae]|envi[ae]|mand[ae]|cri[ae]|agend[ae]|execut[ae]|salv[ae]|coloc[ae]|coloque|deix[ae]|bot[ae]|poe|inici[ae])\b",
        )
    });
    ORDER.is_match(&fold(request))
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert!(!is_order("quando o canal do Panamá foi aberto?"));
    }
}
