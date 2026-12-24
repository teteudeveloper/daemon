use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use toml_edit::{DocumentMut, Item, Table, value};

use crate::{Config, ConfigError, read_file};

/// Changes the assistant's name in the user's file, keeping everything else,
/// comments included. The old spelling variations no longer apply and are cleared.
pub fn save_assistant_name(path: &Path, name: &str) -> Result<Config, ConfigError> {
    let text = if path.exists() {
        read_file(path)?
    } else {
        String::new()
    };
    let mut document: DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| ConfigError::Syntax(error.to_string()))?;
    let assistant = document
        .entry("assistant")
        .or_insert_with(|| Item::Table(Table::new()));
    assistant["name"] = value(name);
    assistant["aliases"] = value(toml_edit::Array::new());

    let text = document.to_string();
    // Never replaces a working file with one that would be refused later.
    let config = Config::parse(&text)?;
    write_atomically(path, &text).map_err(|source| ConfigError::Write {
        path: path.to_owned(),
        source,
    })?;
    Ok(config)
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
}
