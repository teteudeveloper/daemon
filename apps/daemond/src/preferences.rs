use std::path::PathBuf;

use daemon_config::{Config, save_settings};
use daemon_web::{Preferences, Values};
use serde_json::{Value, json};

use crate::session;

#[derive(Debug)]
pub struct Settings {
    pub file: PathBuf,
}

const NAME: &str = "assistant.name";

fn values(config: &Config) -> Values {
    let assistant = &config.assistant;
    [
        (NAME, json!(assistant.name)),
        (
            "assistant.address_user_as",
            json!(assistant.address_user_as),
        ),
        (
            "assistant.answer_after_seconds",
            json!(assistant.answer_after_seconds),
        ),
        ("wake.name_required", json!(config.wake.name_required)),
        ("tts.voices.pt-BR", json!(config.tts.voices.get("pt-BR"))),
        ("tts.pitch", json!(config.tts.pitch)),
        ("web.enabled", json!(config.web.enabled)),
        ("indicator.enabled", json!(config.indicator.enabled)),
        ("indicator.corner", json!(config.indicator.corner)),
    ]
    .into_iter()
    .map(|(key, value)| (key.to_owned(), value))
    .collect()
}

impl Settings {
    fn config(&self) -> Result<Config, String> {
        let config = if self.file.exists() {
            Config::load(&self.file)
        } else {
            Config::parse("")
        };
        config.map_err(|error| error.to_string())
    }
}

impl Preferences for Settings {
    fn current(&self) -> Result<Values, String> {
        self.config().map(|config| values(&config))
    }

    fn change(&self, asked: &Values) -> Result<(), String> {
        let known = self.current()?;
        let mut changes = Vec::new();
        for (key, value) in asked {
            let current = known
                .get(key)
                .ok_or_else(|| format!("\"{key}\" não pode ser mudada por aqui"))?;
            if current == value {
                continue;
            }
            let text = match value {
                Value::String(text) => text.trim().to_owned(),
                value => value.to_string(),
            };
            changes.push((key.clone(), text));
            if key == NAME {
                changes.push(("assistant.aliases".to_owned(), "[]".to_owned()));
            }
        }
        if changes.is_empty() {
            return Ok(());
        }
        save_settings(&self.file, &changes)
            .map(drop)
            .map_err(|error| error.to_string())
    }

    fn apply(&self) {
        session::restart();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_harmless_options_can_be_changed() {
        let directory =
            std::env::temp_dir().join(format!("daemon-settings-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let settings = Settings {
            file: directory.join("daemon.toml"),
        };
        let change =
            |key: &str, value: Value| settings.change(&Values::from([(key.to_owned(), value)]));
        change(NAME, json!("Luna")).unwrap();
        change("tts.voices.pt-BR", json!("F1")).unwrap();
        change("wake.name_required", json!(true)).unwrap();
        let config = settings.config().unwrap();
        assert_eq!(config.assistant.name, "Luna");
        assert!(config.assistant.aliases.is_empty() && config.wake.name_required);
        assert_eq!(config.tts.voices["pt-BR"], "F1");

        assert!(change("security.allowed_directories", json!(["/"])).is_err());
        assert!(change("llm.endpoint", json!("http://10.0.0.1")).is_err());
        assert!(change("tts.pitch", json!(9)).is_err());
        assert_eq!(settings.config().unwrap(), config);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
