use std::path::Path;

use daemon_domain::normalize::Pronunciations;
use toml::{Table, Value};

use crate::{ConfigError, Problem, parse_table, read_file};

const DEFAULT_PRONUNCIATIONS: &str = include_str!("../../../config/pronunciation.toml");

/// Text is only normalized in Portuguese for now, so this is the only section.
pub(crate) const SECTION: &str = "pt-BR";

/// Reads the user's dictionary over the built-in one. A missing file is fine.
pub fn load_pronunciations(path: &Path) -> Result<Pronunciations, ConfigError> {
    if path.exists() {
        parse_pronunciations(&read_file(path)?)
    } else {
        parse_pronunciations("")
    }
}

pub fn parse_pronunciations(text: &str) -> Result<Pronunciations, ConfigError> {
    let mut problems = Vec::new();
    let mut entries = section(parse_table(DEFAULT_PRONUNCIATIONS)?, &mut problems);
    entries.extend(section(parse_table(text)?, &mut problems));
    if !problems.is_empty() {
        return Err(ConfigError::Invalid(problems));
    }
    Pronunciations::new(entries)
        .map_err(|error| ConfigError::Invalid(vec![Problem::new(SECTION, error.to_string())]))
}

/// Whether the voice would be able to say it.
pub fn valid_pronunciation(term: &str, spoken: &str) -> bool {
    Pronunciations::new([(term.to_owned(), spoken.to_owned())]).is_ok()
}

fn section(table: Table, problems: &mut Vec<Problem>) -> Vec<(String, String)> {
    let mut entries = Vec::new();
    for (name, value) in table {
        let Value::Table(terms) = value else {
            problems.push(Problem::new(name, "deveria ser uma seção"));
            continue;
        };
        if name != SECTION {
            problems.push(Problem::new(name, "só a seção \"pt-BR\" é aceita"));
            continue;
        }
        for (term, spoken) in terms {
            match spoken {
                Value::String(spoken) => entries.push((term, spoken)),
                _ => problems.push(Problem::new(
                    format!("{SECTION}.{term}"),
                    "deveria ser um texto",
                )),
            }
        }
    }
    entries
}

#[cfg(test)]
mod tests {
    use daemon_domain::normalize::Normalizer;

    use super::*;

    #[test]
    fn user_terms_override_the_built_in_ones() {
        let pronunciations =
            parse_pronunciations("[\"pt-BR\"]\nLinux = \"línuquis\"\nNova = \"nôva\"").unwrap();
        let text = Normalizer::new(pronunciations)
            .normalize("Linux, Nova, Carlos")
            .unwrap();
        assert_eq!(text.as_str(), "línuquis, nôva, Carlos");
    }

    #[test]
    fn expanded_units_use_the_dictionary() {
        let text = Normalizer::new(parse_pronunciations("").unwrap())
            .normalize("8GB no e-mail")
            .unwrap();
        assert_eq!(text.as_str(), "oito guigabáites no iméil");
    }

    #[test]
    fn invalid_dictionaries_are_refused() {
        for text in [
            "x = 1",
            "[fr]\na = \"b\"",
            "[\"pt-BR\"]\na = 1",
            "[\"pt-BR\"]\na = \"9\"",
        ] {
            assert!(
                matches!(parse_pronunciations(text), Err(ConfigError::Invalid(_))),
                "{text}"
            );
        }
    }
}
