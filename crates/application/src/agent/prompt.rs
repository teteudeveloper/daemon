use daemon_domain::text::fold;

const TEMPLATE: &str = include_str!("../../../../config/prompts/system.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Context<'a> {
    pub name: &'a str,
    pub user: &'a str,
    pub is_feminine: bool,
    pub language: &'a str,
    pub date: &'a str,
    pub online: bool,
    pub background: &'a Background,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Background {
    pub profile: String,
    pub computer: String,
    pub programs: Vec<String>,
}

const MAX_PROFILE: usize = 3_000;

const ONLINE: &str = "- Para o que é recente ou muda (notícias, preços, cotações, esportes, versões, lançamentos, cargos) e para fatos de que você não tem certeza, use web_search antes de responder. Para o tempo, use weather. Nunca responda essas coisas de memória.
- Com os resultados, responda direto o que ele perguntou, com o número, o nome ou a data. Prefira o mais recente. Se eles não responderem, diga que não encontrou.
- Na pesquisa, escreva só o assunto: nunca o nome dele nem dados pessoais.";
const OFFLINE: &str = "- Você não acessa a internet: não ofereça pesquisar.";

pub fn introduction(user: &str, is_feminine: bool) -> String {
    let the = if is_feminine { "a" } else { "o" };
    if user.trim().is_empty() {
        return format!("Sou {the} assistente pessoal deste computador.");
    }
    let folded = fold(user);
    let first = folded.split(' ').next().unwrap_or_default();
    let of = if ["senhora", "dona", "doutora"].contains(&first) {
        "da"
    } else {
        "do"
    };
    format!("Sou {the} assistente pessoal {of} {user}.")
}

fn or_unknown(text: &str) -> &str {
    if text.is_empty() {
        "(nada informado)"
    } else {
        text
    }
}

pub fn system(context: &Context<'_>) -> String {
    let mut text = TEMPLATE.trim().to_owned();
    let background = context.background;
    let profile: String = background
        .profile
        .trim()
        .chars()
        .take(MAX_PROFILE)
        .collect();
    let introduction = introduction(context.user, context.is_feminine);
    let form_of_address = if context.user.trim().is_empty() {
        "Você não sabe o nome dele: não invente um nem use tratamentos.".to_owned()
    } else {
        format!(
            "Chame-o de \"{}\" só de vez em quando, nunca em toda resposta.",
            context.user
        )
    };
    let programs = background.programs.join(", ");
    for (field, value) in [
        ("{{nome}}", context.name),
        ("{{artigo}}", if context.is_feminine { "a" } else { "o" }),
        (
            "{{genero}}",
            if context.is_feminine {
                "feminino"
            } else {
                "masculino"
            },
        ),
        ("{{apresentacao}}", &introduction),
        ("{{tratamento}}", &form_of_address),
        ("{{idioma_resposta}}", context.language),
        (
            "{{internet}}",
            if context.online { ONLINE } else { OFFLINE },
        ),
        ("{{data}}", context.date),
        ("{{computador}}", or_unknown(background.computer.trim())),
        ("{{programas}}", or_unknown(&programs)),
        ("{{perfil}}", or_unknown(&profile)),
    ] {
        text = text.replace(field, value);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_is_filled() {
        let text = system(&Context {
            name: "Jarvis",
            user: "senhora Ana",
            is_feminine: true,
            language: "português do Brasil",
            date: "Hoje é sexta-feira",
            online: true,
            background: &Background {
                profile: "Médica, usa {{nome}}.".to_owned(),
                computer: "- Modelo: X".to_owned(),
                programs: vec!["Spotify".to_owned(), "Steam".to_owned()],
            },
        });
        assert!(text.contains("Jarvis") && text.contains("senhora Ana"));
        assert!(text.contains("Spotify, Steam") && text.contains("- Modelo: X"));
        assert!(text.contains("web_search"));
        assert_eq!(text.matches("{{").count(), 1, "{text}");
    }

    #[test]
    fn the_introduction_follows_the_title() {
        for (user, is_feminine, expected) in [
            (
                "senhora Ana",
                true,
                "Sou a assistente pessoal da senhora Ana.",
            ),
            (
                "senhor Carlos",
                false,
                "Sou o assistente pessoal do senhor Carlos.",
            ),
            ("", true, "Sou a assistente pessoal deste computador."),
        ] {
            assert_eq!(introduction(user, is_feminine), expected);
        }
    }
}
