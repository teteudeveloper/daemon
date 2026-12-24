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
}

pub fn system(context: &Context<'_>) -> String {
    let mut text = TEMPLATE.trim().to_owned();
    for (field, value) in [
        ("{{nome}}", context.name),
        ("{{tratamento}}", context.user),
        ("{{idioma_resposta}}", context.language),
        ("{{data}}", context.date),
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
        });
        assert!(text.contains("Jarvis") && text.contains("senhora Ana"));
        assert!(!text.contains("{{"), "{text}");
    }
}
