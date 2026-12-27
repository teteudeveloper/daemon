use std::sync::LazyLock;

use daemon_domain::text::fold;
use regex::Regex;

use crate::pattern;

pub fn query(request: &str, private_terms: &[String]) -> Option<String> {
    static ASKED: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:pesquis\w+|(?:procur|busc|olh|v|consult)\w* (?:\w+ ){0,3}(?:na|no) (?:internet|web|google))\b",
        )
    });
    static RECENT: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:noticias?|novidades|manchetes?|cotacao|cotacoes|dolar|euro|bitcoin|ethereum|ibovespa|selic|placar|campeonato|brasileirao|quem (?:ganhou|venceu|lidera)|quanto (?:foi|ficou|esta|ta) o jogo|(?:proximo|ultimo) jogo|(?:ultimo|ultima|atual) (?:\w+ )?(?:presidente|governador|prefeito|campeao|campea|vencedor|vencedora|eleicao|eleicoes|copa)|quem e o (?:atual )?(?:presidente|governador|prefeito|tecnico|ceo)|(?:ultima|nova|atual) versao|versao (?:mais (?:nova|recente)|atual)|mais recentes?|foi lancad\w+|(?:ja )?lancou|lancamentos?|quando (?:sai|lanca|estreia|vai sair)|(?:que|o que) (?:esta |ta )?(?:acontec\w+|rolando)|quanto (?:custa|ta custando|esta custando)|qual o preco|preco d[aeo])\b",
        )
    });
    static FACTS: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:quem (?:foi|era)|onde fica|(?:a|qual a) historia d[aeo]s?|(?:fal\w+|cont\w+|sab\w+|diz\w*|explic\w+) (?:\w+ ){0,3}sobre)\b",
        )
    });
    static PERSONAL: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r"\b(?:sobre voce|eu|mim|meus?|minhas?|nosso|nossa|isso|ele|ela|computador)\b")
    });
    static ELSEWHERE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:arquivos?|pastas?|pdfs?|documentos?|fotos?|downloads?|bateria|memoria|disco|volume|musica|instal\w+|lembr\w+|conversa|previsao do tempo|clima|temperatura|chov\w+|chuva|codigo|commit)\b",
        )
    });
    let folded = fold(request);
    let asked = ASKED.is_match(&folded);
    let is_private = private_terms
        .iter()
        .map(|term| fold(term))
        .any(|term| !term.is_empty() && format!(" {folded} ").contains(&format!(" {term} ")));
    let is_fact = FACTS.is_match(&folded) && !PERSONAL.is_match(&folded) && !is_private;
    if !asked && (!(RECENT.is_match(&folded) || is_fact) || ELSEWHERE.is_match(&folded)) {
        return None;
    }
    let query = without_order(request);
    let words = fold(&query);
    let vague = words.split_whitespace().all(|word| {
        matches!(
            word,
            "isso" | "ai" | "pra" | "mim" | "sobre" | "ele" | "ela" | "por" | "favor"
        )
    });
    (!vague).then_some(query)
}

pub fn forecast_city(request: &str) -> Option<String> {
    static WEATHER: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:previsao do tempo|vai (?:chover|fazer (?:sol|frio|calor))|(?:esta|ta) (?:chovendo|frio|calor)|como (?:e que )?(?:esta|ta|vai estar|fica) o (?:tempo|clima)|(?:qual (?:e )?)?a (?:temperatura|chance de chuva))\b",
        )
    });
    static WHEN: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)[ ,]+(?:hoje|agora|amanhã|amanha|depois de amanhã|depois de amanha|por favor|(?:essa|esta) (?:semana|noite|tarde))\b",
        )
    });
    static CITY: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r"(?i)^.+? (?:em|no|na|para|pra)(?: o| a)? (?P<city>\S+(?: \S+){0,4})$")
    });
    static NOT_A_CITY: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:casa|aqui|dia|semana|mes|mim|computador|cpu|gpu|processador|placa|notebook|pc|lugar|cidade|minha|meu|que|e|segunda|terca|quarta|quinta|sexta|sabado|domingo)\b",
        )
    });
    if !WEATHER.is_match(&fold(request)) {
        return None;
    }
    let text = WHEN.replace_all(request.trim_end_matches(['.', '!', '?', ' ']), "");
    let city = &CITY.captures(&text)?["city"];
    (!NOT_A_CITY.is_match(&fold(city))).then(|| city.to_owned())
}

fn without_order(request: &str) -> String {
    static ORDER: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?i)^(?:(?:você |voce )?(?:pode |consegue )?(?:pesquis\w+|procur\w+|busc\w+)(?: (?:aí|ai|pra mim|para mim))*(?: (?:na|no) (?:internet|web|google))?(?: (?:pra mim|para mim))?(?: (?:sobre|por))?|(?:(?:você|voce|me|pode|o que) )*(?:fal|cont|sab|diz|explic)\w*(?: \w+){0,3}? sobre)[ ,:]+",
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
    fn the_city_of_a_forecast_is_found() {
        for (request, city) in [
            ("Vai chover amanhã em Curitiba?", Some("Curitiba")),
            ("vai chover em São Paulo amanhã?", Some("São Paulo")),
            ("Qual a previsão do tempo para o Rio?", Some("Rio")),
            (
                "Como está o tempo no Rio de Janeiro hoje?",
                Some("Rio de Janeiro"),
            ),
            ("Vai chover amanhã?", None),
            ("Vai chover no fim de semana?", None),
            ("Qual a temperatura da placa de vídeo no computador?", None),
            ("Abre o Firefox em Curitiba", None),
        ] {
            assert_eq!(forecast_city(request).as_deref(), city, "{request}");
        }
    }

    #[test]
    fn recent_things_are_searched() {
        for (request, expected) in [
            ("Quanto tá o dólar hoje?", "Quanto tá o dólar hoje"),
            (
                "Pesquisa aí na internet quem ganhou o Oscar.",
                "quem ganhou o Oscar",
            ),
            ("E o euro?", "E o euro"),
            ("Me fala um pouco sobre o Pelourinho.", "o Pelourinho"),
            ("O que você sabe sobre buracos negros?", "buracos negros"),
            ("Quem foi Santos Dumont?", "Quem foi Santos Dumont"),
            ("Onde fica Gramado?", "Onde fica Gramado"),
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
            assert_eq!(query(request, &[]).as_deref(), Some(expected), "{request}");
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
            "O que você sabe sobre mim?",
            "Me conta uma história sobre o meu dia",
            "Quem é você?",
        ] {
            assert_eq!(query(request, &[]), None, "{request}");
        }
    }

    #[test]
    fn private_subjects_are_not_searched() {
        let request = "O que você sabe sobre o Projeto Aurora?";
        assert!(query(request, &[]).is_some());
        assert_eq!(query(request, &["projeto aurora".to_owned()]), None);
    }
}
