//! The instructions that give the model its personality.

const TEMPLATE: &str = include_str!("../../../config/prompts/system.md");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Context<'a> {
    pub name: &'a str,
    pub user: &'a str,
    pub language: &'a str,
    /// Without the time: any change makes the model read everything again, and
    /// the exact time comes from a tool.
    pub date: &'a str,
    pub background: &'a Background,
}

/// What the assistant knows from the start, and does not change while it runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Background {
    /// In the user's own words.
    pub profile: String,
    pub computer: String,
    pub programs: Vec<String>,
}

/// The model has little room, and the conversation needs most of it.
const MAX_PROFILE: usize = 3_000;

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
    let programs = background.programs.join(", ");
    for (field, value) in [
        ("{{nome}}", context.name),
        ("{{tratamento}}", context.user),
        ("{{idioma_resposta}}", context.language),
        ("{{data}}", context.date),
        ("{{computador}}", or_unknown(background.computer.trim())),
        ("{{programas}}", or_unknown(&programs)),
        // Last, so that nothing written there is taken for a field.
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
            language: "português do Brasil",
            date: "Hoje é sexta-feira",
            background: &Background {
                profile: "Médica, usa {{nome}}.".to_owned(),
                computer: "- Modelo: X".to_owned(),
                programs: vec!["Spotify".to_owned(), "Steam".to_owned()],
            },
        });
        assert!(text.contains("Jarvis") && text.contains("senhora Ana"));
        assert!(text.contains("Spotify, Steam") && text.contains("- Modelo: X"));
        // The profile is kept as written.
        assert_eq!(text.matches("{{").count(), 1, "{text}");
    }
}
