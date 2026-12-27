use std::{fmt, time::Duration};

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Language {
    Portuguese,
    English,
    Spanish,
    Italian,
    Other(String),
}

impl Language {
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

pub fn is_short(speech: Duration) -> bool {
    const MIN_SPEECH: Duration = Duration::from_secs(2);
    speech < MIN_SPEECH
}

pub fn choose_language(
    detected: Language,
    confidence: f32,
    speech: Duration,
    default: &Language,
) -> Language {
    const MIN_CONFIDENCE: f32 = 0.7;

    if confidence >= MIN_CONFIDENCE && !is_short(speech) {
        detected
    } else {
        default.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreliable_detections_fall_back_to_the_default() {
        let choose = |confidence, seconds| {
            choose_language(
                Language::English,
                confidence,
                Duration::from_secs(seconds),
                &Language::Portuguese,
            )
        };
        assert_eq!(choose(0.9, 3), Language::English);
        assert_eq!(choose(0.5, 3), Language::Portuguese);
        assert_eq!(choose(0.9, 1), Language::Portuguese);
    }

    #[test]
    fn regional_tags_map_to_the_primary_language() {
        assert_eq!(Language::from_tag("pt-BR"), Language::Portuguese);
        assert_eq!(Language::from_tag("EN_us"), Language::English);
        assert!(!Language::from_tag("fr").has_voice());
    }
}
