use std::{collections::BTreeMap, path::PathBuf};

use serde::Deserialize;

use crate::paths::{XdgPaths, expand_home};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
#[non_exhaustive]
pub struct Config {
    pub assistant: Assistant,
    pub wake: Wake,
    pub stt: Stt,
    pub tts: Tts,
    pub llm: Llm,
    pub remote: Remote,
    pub web: Web,
    pub security: Security,
    pub indicator: Indicator,
    pub memory: Memory,
    pub routines: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Assistant {
    pub name: String,
    pub aliases: Vec<String>,
    pub address_user_as: String,
    pub default_language: String,
    pub answer_after_seconds: f64,
    pub follow_up_seconds: u64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Wake {
    pub name_required: bool,
    pub similarity_threshold: f64,
    pub max_word_position: u64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stt {
    pub wake_model: String,
    pub main_model: String,
    pub vocabulary: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tts {
    pub speed: f64,
    pub pitch: f64,
    pub steps: u64,
    pub voices: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Llm {
    pub endpoint: String,
    pub model: String,
    pub max_tool_calls: u64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Remote {
    pub enabled: bool,
    pub port: u64,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Web {
    pub enabled: bool,
    pub private_terms: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Security {
    pub confirmation_seconds: u64,
    pub confirmation_words: Vec<String>,
    allowed_directories: Vec<String>,
    excluded_directories: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Indicator {
    pub enabled: bool,
    pub corner: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Memory {
    pub conversation_idle_minutes: u64,
}

const ALWAYS_EXCLUDED: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".password-store",
    ".aws",
    ".azure",
    ".kube",
    ".docker",
    ".netrc",
    ".npmrc",
    ".pypirc",
    ".git-credentials",
    ".cargo/credentials.toml",
    ".mozilla",
    ".thunderbird",
    ".var/app",
    ".config/mozilla",
    ".config/google-chrome",
    ".config/chromium",
    ".config/BraveSoftware",
    ".config/microsoft-edge",
    ".config/vivaldi",
    ".config/opera",
    ".config/gh",
    ".config/gcloud",
    ".config/git/credentials",
    ".config/rclone",
    ".config/Bitwarden",
    ".config/1Password",
    ".config/keepassxc",
    ".local/share/keyrings",
    ".local/share/kwalletd",
];

impl Assistant {
    pub fn vocative(&self) -> String {
        match self.address_user_as.trim() {
            "" => String::new(),
            title => format!(", {title}"),
        }
    }
}

impl Tts {
    pub fn is_feminine(&self) -> bool {
        self.voices.get("pt-BR").is_some_and(|voice| {
            voice == POCKET || voice.starts_with('F') || voice.chars().nth(1) == Some('f')
        })
    }

    pub fn is_pocket(&self) -> bool {
        self.voices
            .get("pt-BR")
            .is_some_and(|voice| voice == POCKET)
    }

    pub fn is_supertonic(&self) -> bool {
        self.voices
            .get("pt-BR")
            .is_some_and(|voice| is_supertonic(voice))
    }

    pub fn matching_voices(&self) -> BTreeMap<String, String> {
        let main = self.voices.get("pt-BR").cloned().unwrap_or_default();
        if self.is_pocket() {
            let fitting = |voice: &String| {
                if voice == POCKET || is_supertonic(voice) {
                    voice.clone()
                } else {
                    "F2".to_owned()
                }
            };
            return self
                .voices
                .iter()
                .map(|(tag, voice)| (tag.clone(), fitting(voice)))
                .collect();
        }
        let gender = if self.is_feminine() { "f" } else { "m" };
        self.voices
            .iter()
            .map(|(tag, voice)| {
                let matching = if is_supertonic(voice) == self.is_supertonic() {
                    voice.clone()
                } else if self.is_supertonic() {
                    main.clone()
                } else {
                    match (tag.as_str(), gender) {
                        ("en", "f") => "af_heart",
                        ("en", _) => "am_michael",
                        ("es", "f") => "ef_dora",
                        ("es", _) => "em_alex",
                        ("it", "f") => "if_sara",
                        ("it", _) => "im_nicola",
                        _ => return (tag.clone(), voice.clone()),
                    }
                    .to_owned()
                };
                (tag.clone(), matching)
            })
            .collect()
    }
}

pub(crate) const POCKET: &str = "erinome";

pub(crate) fn is_supertonic(voice: &str) -> bool {
    matches!(voice.as_bytes(), [b'F' | b'M', b'1'..=b'5'])
}

impl Security {
    pub(crate) fn allowed_entries(&self) -> &[String] {
        &self.allowed_directories
    }

    pub(crate) fn excluded_entries(&self) -> &[String] {
        &self.excluded_directories
    }

    pub fn allowed_directories(&self, paths: &XdgPaths) -> Vec<PathBuf> {
        self.allowed_directories
            .iter()
            .map(|entry| expand_home(entry, paths.home()))
            .collect()
    }

    pub fn excluded_directories(&self, paths: &XdgPaths) -> Vec<PathBuf> {
        let mut excluded: Vec<PathBuf> = self
            .excluded_directories
            .iter()
            .map(|entry| expand_home(entry, paths.home()))
            .chain(ALWAYS_EXCLUDED.iter().map(|entry| paths.home().join(entry)))
            .chain([paths.config_dir().to_owned(), paths.data_dir().to_owned()])
            .collect();
        excluded.sort();
        excluded.dedup();
        excluded
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credentials_stay_excluded_even_if_the_user_clears_the_list() {
        let config = Config::parse("[security]\nexcluded_directories = []").unwrap();
        let paths = XdgPaths::resolve(|name| (name == "HOME").then(|| "/home/x".into())).unwrap();
        let excluded = config.security.excluded_directories(&paths);
        for path in [
            "/home/x/.ssh",
            "/home/x/.local/share/keyrings",
            "/home/x/.config/daemon",
            "/home/x/.local/share/daemon",
        ] {
            assert!(excluded.contains(&PathBuf::from(path)), "{path}");
        }
    }
}
