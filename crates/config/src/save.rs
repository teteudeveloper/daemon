use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use toml_edit::{DocumentMut, Item, Table, value};

use daemon_domain::normalize::Pronunciations;

use crate::{Config, ConfigError, parse_pronunciations, pronunciation::SECTION, read_file};

/// Changes the assistant's name in the user's file, keeping everything else,
/// comments included. The old spelling variations no longer apply and are cleared.
pub fn save_assistant_name(path: &Path, name: &str) -> Result<Config, ConfigError> {
    let mut document = open(path)?;
    let assistant = document
        .entry("assistant")
        .or_insert_with(|| Item::Table(Table::new()));
    assistant["name"] = value(name);
    assistant["aliases"] = value(toml_edit::Array::new());

    let text = document.to_string();
    // Never replaces a working file with one that would be refused later.
    let config = Config::parse(&text)?;
    write(path, &text)?;
    Ok(config)
}

/// Adds or replaces a term in the user's dictionary, and returns it complete.
pub fn save_pronunciation(
    path: &Path,
    term: &str,
    spoken: &str,
) -> Result<Pronunciations, ConfigError> {
    let mut document = open(path)?;
    let section = document
        .entry(SECTION)
        .or_insert_with(|| Item::Table(Table::new()));
    if let Some(terms) = section.as_table_like_mut() {
        // Terms ignore the case, so another spelling would compete with this one.
        let same: Vec<String> = terms
            .iter()
            .map(|(known, _)| known.to_owned())
            .filter(|known| known.to_lowercase() == term.to_lowercase())
            .collect();
        for known in same {
            terms.remove(&known);
        }
        terms.insert(term, value(spoken));
    }
    let text = document.to_string();
    let pronunciations = parse_pronunciations(&text)?;
    write(path, &text)?;
    Ok(pronunciations)
}

fn open(path: &Path) -> Result<DocumentMut, ConfigError> {
    let text = if path.exists() {
        read_file(path)?
    } else {
        String::new()
    };
    text.parse()
        .map_err(|error: toml_edit::TomlError| ConfigError::Syntax(error.to_string()))
}

fn write(path: &Path, text: &str) -> Result<(), ConfigError> {
    write_atomically(path, text).map_err(|source| ConfigError::Write {
        path: path.to_owned(),
        source,
    })
}

/// Writes to a neighbour file first, so a crash cannot leave half a file behind.
fn write_atomically(path: &Path, text: &str) -> io::Result<()> {
    // The file may be a link into a dotfiles repository; the link must survive.
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    if let Some(directory) = target.parent() {
        fs::create_dir_all(directory)?;
    }
    let temporary = target.with_extension("toml.new");
    let mut file = fs::File::create(&temporary)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()?;
    fs::rename(&temporary, &target)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn temporary_file(name: &str) -> PathBuf {
        let directory = std::env::temp_dir().join(format!("daemon-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        directory.join("daemon.toml")
    }

    #[test]
    fn the_name_is_changed_and_the_rest_is_kept() {
        let file = temporary_file("rename");
        save_assistant_name(&file, "Jarvis").unwrap();
        assert_eq!(Config::load(&file).unwrap().assistant.name, "Jarvis");

        let original = "# meu arquivo\n[tts]\nspeed = 1.2 # rápido\n[assistant]\nname = \"A B\"\n";
        fs::write(&file, original).unwrap();
        let config = save_assistant_name(&file, "Íris").unwrap();
        assert_eq!(config.assistant.name, "Íris");
        assert!(config.assistant.aliases.is_empty());
        let saved = fs::read_to_string(&file).unwrap();
        assert!(saved.contains("# meu arquivo") && saved.contains("speed = 1.2 # rápido"));

        assert!(save_assistant_name(&file, "1").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), saved);
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }

    #[test]
    fn corrected_pronunciations_replace_the_previous_ones() {
        let file = temporary_file("dictionary");
        save_pronunciation(&file, "Steam", "istim").unwrap();
        save_pronunciation(&file, "steam", "istím").unwrap();
        let saved = fs::read_to_string(&file).unwrap();
        assert!(
            saved.contains("istím") && !saved.contains("istim"),
            "{saved}"
        );
        assert!(save_pronunciation(&file, "Steam", "1").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), saved);
        fs::remove_dir_all(file.parent().unwrap()).unwrap();
    }
}
