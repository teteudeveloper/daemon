//! Finds requests that depend on something recent, which no model knows.
//! Small models answer them from memory, with confidence and wrong.

use std::sync::LazyLock;

use daemon_domain::text::fold;
use regex::Regex;

use crate::pattern;

/// What to search for, if the request clearly needs it. The others are left for
/// the model to decide.
pub fn query(request: &str) -> Option<String> {
    static ASKED: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:pesquis\w+|(?:procur|busc|olh|v|consult)\w* (?:\w+ ){0,3}(?:na|no) (?:internet|web|google))\b",
        )
    });
    static RECENT: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:noticias?|novidades|manchetes?|cotacao|cotacoes|dolar|euro|bitcoin|ethereum|ibovespa|selic|placar|campeonato|brasileirao|quem (?:ganhou|venceu|lidera)|quanto (?:foi|ficou|esta|ta) o jogo|(?:proximo|ultimo) jogo|quem e o (?:atual )?(?:presidente|governador|prefeito|tecnico|ceo)|(?:ultima|nova|atual) versao|versao (?:mais (?:nova|recente)|atual)|mais recentes?|foi lancad\w+|(?:ja )?lancou|lancamentos?|quando (?:sai|lanca|estreia|vai sair)|(?:que|o que) (?:esta |ta )?(?:acontec\w+|rolando)|quanto (?:custa|ta custando|esta custando)|qual o preco|preco d[aeo])\b",
        )
    });
    // These are about the computer, or have a tool of their own.
    static ELSEWHERE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:arquivos?|pastas?|pdfs?|documentos?|fotos?|downloads?|bateria|memoria|disco|volume|musica|instal\w+|lembr\w+|conversa|previsao do tempo|clima|temperatura|chov\w+|chuva|codigo|commit)\b",
        )
    });
    let folded = fold(request);
    let asked = ASKED.is_match(&folded);
    if !asked && (!RECENT.is_match(&folded) || ELSEWHERE.is_match(&folded)) {
        return None;
    }
    let query = without_order(request);
    // "Pesquisa isso" refers to something the model has to find out.
    let words = fold(&query);
    let vague = words.split_whitespace().all(|word| {
        matches!(
            word,
            "isso" | "ai" | "pra" | "mim" | "sobre" | "ele" | "ela" | "por" | "favor"
        )
    });
    (!vague).then_some(query)
}

/// "Pesquisa aí na internet quem ganhou o jogo" searches for who won.
fn without_order(request: &str) -> String {
    static ORDER: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)^(?:(?:você |voce )?(?:pode |consegue )?(?:pesquis\w+|procur\w+|busc\w+)(?: (?:aí|ai|pra mim|para mim))*(?: (?:na|no) (?:internet|web|google))?(?: (?:pra mim|para mim))?(?: (?:sobre|por))?)[ ,:]+",
        )
    });
    ORDER
        .replace(request.trim(), "")
        .trim_end_matches(['.', '!', '?', ' '])
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_things_are_searched() {
        for (request, expected) in [
            ("Quanto tá o dólar hoje?", "Quanto tá o dólar hoje"),
            (
                "Pesquisa aí na internet quem ganhou o Oscar.",
                "quem ganhou o Oscar",
            ),
            ("E o euro?", "E o euro"),
            ("Pesquisa sobre buracos negros", "buracos negros"),
            (
                "Quais são as notícias de hoje?",
                "Quais são as notícias de hoje",
            ),
            (
                "Qual a versão mais recente do Laravel?",
                "Qual a versão mais recente do Laravel",
            ),
        ] {
            assert_eq!(query(request).as_deref(), Some(expected), "{request}");
        }
    }

    #[test]
    fn the_rest_is_left_for_the_model() {
        for request in [
            "Acha o PDF mais recente e abre",
            "Qual é a capital da Austrália?",
            "Vai chover hoje?",
            "Como está a bateria?",
            "Pesquisa isso",
            "Me conta uma piada",
        ] {
            assert_eq!(query(request), None, "{request}");
        }
    }
}
