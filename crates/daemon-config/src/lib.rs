//! Configuration: the user's file is layered over the built-in defaults, and
//! every problem is reported at once, by field name.

mod merge;
mod paths;
mod pronunciation;
mod save;
mod schema;
mod validate;

use std::{
    fmt, fs, io,
    path::{Path, PathBuf},
};

pub use paths::{HomeNotFound, XdgPaths};
pub use pronunciation::{load_pronunciations, parse_pronunciations, valid_pronunciation};
pub use save::{save_assistant_name, save_pronunciation};
pub use schema::{Assistant, Config, Llm, Memory, Security, Stt, Tts, Wake};

/// The documented file shipped with the project is the single source of defaults.
const DEFAULT_CONFIG: &str = include_str!("../../../config/daemon.toml");

/// One invalid field, identified by its full path, such as `wake.max_word_position`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    pub field: String,
    pub message: String,
}

impl Problem {
    fn new(field: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            field: field.into(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.field, self.message)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("não foi possível ler {}: {source}", path.display())]
    Read { path: PathBuf, source: io::Error },
    #[error("não foi possível gravar {}: {source}", path.display())]
    Write { path: PathBuf, source: io::Error },
    #[error("o arquivo não é um TOML válido:\n{0}")]
    Syntax(String),
    #[error("a configuração tem problemas:{}", list(.0))]
    Invalid(Vec<Problem>),
}

fn list(problems: &[Problem]) -> String {
    problems
        .iter()
        .map(|problem| format!("\n  - {problem}"))
        .collect()
}

impl Config {
    /// Reads and validates a file.
    pub fn load(path: &Path) -> Result<Self, ConfigError> {
        Self::parse(&read_file(path)?)
    }

    /// Validates `text` layered over the defaults. Empty text yields the defaults.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let defaults = parse_table(DEFAULT_CONFIG)?;
        let user = parse_table(text)?;
        let merged = merge::layer(defaults, user).map_err(ConfigError::Invalid)?;
        let config: Self = merged
            .try_into()
            .map_err(|error: toml::de::Error| ConfigError::Syntax(error.to_string()))?;
        let problems = validate::check(&config);
        if problems.is_empty() {
            Ok(config)
        } else {
            Err(ConfigError::Invalid(problems))
        }
    }
}

fn read_file(path: &Path) -> Result<String, ConfigError> {
    fs::read_to_string(path).map_err(|source| ConfigError::Read {
        path: path.to_owned(),
        source,
    })
}

fn parse_table(text: &str) -> Result<toml::Table, ConfigError> {
    text.parse()
        .map_err(|error: toml::de::Error| ConfigError::Syntax(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fields(text: &str) -> Vec<String> {
        match Config::parse(text) {
            Err(ConfigError::Invalid(problems)) => {
                problems.into_iter().map(|problem| problem.field).collect()
            }
            other => panic!("expected invalid fields for {text:?}, got {other:?}"),
        }
    }

    #[test]
    fn defaults_are_valid() {
        let config = Config::parse("").unwrap();
        assert_eq!(config.assistant.name, "Daemon");
        assert_eq!(config.llm.model, "qwen3:4b-instruct");
    }

    #[test]
    fn user_values_override_only_what_they_mention() {
        let config = Config::parse(
            "[assistant]\nname = \"Jarvis\"\n[tts]\nspeed = 1\n[tts.voices]\npt-BR = \"pm_santa\"",
        )
        .unwrap();
        assert_eq!(config.assistant.name, "Jarvis");
        assert_eq!(config.assistant.follow_up_seconds, 8);
        assert_eq!(config.assistant.answer_after_seconds, 3.0);
        let slower = Config::parse("[assistant]\nanswer_after_seconds = 4").unwrap();
        assert_eq!(slower.assistant.answer_after_seconds, 4.0);
        assert_eq!(config.tts.voices["pt-BR"], "pm_santa");
        // Set for one language, and the others follow it.
        assert_eq!(config.tts.matching_voices()["en"], "am_michael");
        assert!(!config.tts.is_supertonic() && !config.tts.is_feminine());
    }

    #[test]
    fn each_invalid_value_names_its_field() {
        for (text, field) in [
            ("[wake]\nlimiar = 1", "wake.limiar"),
            ("[outra]\nx = 1", "outra"),
            ("wake = 3", "wake"),
            (
                "[wake]\nsimilarity_threshold = \"alto\"",
                "wake.similarity_threshold",
            ),
            (
                "[wake]\nsimilarity_threshold = 1.5",
                "wake.similarity_threshold",
            ),
            (
                "[wake]\nsimilarity_threshold = 0.0",
                "wake.similarity_threshold",
            ),
            (
                "[wake]\nsimilarity_threshold = nan",
                "wake.similarity_threshold",
            ),
            ("[wake]\nmax_word_position = 0", "wake.max_word_position"),
            ("[assistant]\nname = \" \"", "assistant.name"),
            ("[assistant]\naliases = [\"ok\", 3]", "assistant.aliases"),
            (
                "[assistant]\ndefault_language = \"fr\"",
                "assistant.default_language",
            ),
            (
                "[assistant]\nanswer_after_seconds = 0",
                "assistant.answer_after_seconds",
            ),
            (
                "[assistant]\nfollow_up_seconds = -1",
                "assistant.follow_up_seconds",
            ),
            ("[stt]\nmain_model = \"small.en\"", "stt.main_model"),
            ("[stt]\nwake_model = \"../x\"", "stt.wake_model"),
            ("[tts]\nspeed = 9.0", "tts.speed"),
            ("[tts.voices]\nfr = \"ff_siwis\"", "tts.voices.fr"),
            ("[tts.voices]\nen = \"pm_alex\"", "tts.voices.en"),
            ("[llm]\nmodel = \"\"", "llm.model"),
            ("[llm]\nmax_tool_calls = 7", "llm.max_tool_calls"),
            (
                "[security]\nconfirmation_seconds = 0",
                "security.confirmation_seconds",
            ),
            (
                "[security]\nconfirmation_words = [\"sim\"]",
                "security.confirmation_words",
            ),
            (
                "[security]\nconfirmation_words = []",
                "security.confirmation_words",
            ),
            (
                "[security]\nallowed_directories = [\"docs\"]",
                "security.allowed_directories",
            ),
            (
                "[security]\nexcluded_directories = [\"~/../x\"]",
                "security.excluded_directories",
            ),
            ("[indicator]\ncorner = \"middle\"", "indicator.corner"),
            ("[wake]\nname_required = \"sim\"", "wake.name_required"),
            (
                "[memory]\nconversation_idle_minutes = 0",
                "memory.conversation_idle_minutes",
            ),
        ] {
            assert_eq!(fields(text), [field], "{text}");
        }
    }

    #[test]
    fn the_model_endpoint_must_be_local() {
        for endpoint in [
            "https://api.example.com",
            "http://192.168.0.10:11434",
            "http://127.0.0.1.example.com",
            "http://localhost@example.com",
            "file:///tmp/x",
            "nada",
        ] {
            let text = format!("[llm]\nendpoint = \"{endpoint}\"");
            assert_eq!(fields(&text), ["llm.endpoint"], "{endpoint}");
        }
        for endpoint in ["http://localhost:11434", "http://[::1]:11434"] {
            let text = format!("[llm]\nendpoint = \"{endpoint}\"");
            assert!(Config::parse(&text).is_ok(), "{endpoint}");
        }
    }

    #[test]
    fn all_problems_are_reported_together() {
        let text = "[wake]\nmax_word_position = 0\n[tts]\nspeed = 0.0";
        assert_eq!(fields(text), ["wake.max_word_position", "tts.speed"]);
    }

    #[test]
    fn broken_syntax_is_reported_as_such() {
        assert!(matches!(
            Config::parse("[wake"),
            Err(ConfigError::Syntax(_))
        ));
    }
}
