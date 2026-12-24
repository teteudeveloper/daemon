use std::fmt;

/// Languages the assistant can answer in, plus any other one it may only understand.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Language {
    Portuguese,
    English,
    Spanish,
    Italian,
    /// Understood by the transcriber, but without a voice of its own.
    Other(String),
}

impl Language {
    /// Accepts tags such as `pt-BR`, `pt_BR` or `pt`; only the primary subtag matters.
    pub fn from_tag(tag: &str) -> Self {
        let primary = tag
            .split(['-', '_'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        match primary.as_str() {
            "pt" => Self::Portuguese,
            "en" => Self::English,
            "es" => Self::Spanish,
            "it" => Self::Italian,
            _ => Self::Other(primary),
        }
    }

    pub fn code(&self) -> &str {
        match self {
            Self::Portuguese => "pt",
            Self::English => "en",
            Self::Spanish => "es",
            Self::Italian => "it",
            Self::Other(code) => code,
        }
    }

    pub fn has_voice(&self) -> bool {
        !matches!(self, Self::Other(_))
    }
}

impl fmt::Display for Language {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn regional_tags_map_to_the_primary_language() {
        assert_eq!(Language::from_tag("pt-BR"), Language::Portuguese);
        assert_eq!(Language::from_tag("EN_us"), Language::English);
        assert!(!Language::from_tag("fr").has_voice());
    }
}
