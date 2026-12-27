use std::{fmt, time::Duration};

use crate::text::fold;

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

    pub fn spoken_by(self, speaks: impl Fn(&Self) -> bool) -> Self {
        if speaks(&self) {
            self
        } else {
            Self::Portuguese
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

const PORTUGUESE: &[&str] = &[
    "o", "os", "um", "uma", "nao", "voce", "qual", "meu", "minha", "abre", "abra", "abrir",
    "fecha", "feche", "fechar", "que", "sao", "em", "pra", "pro", "com", "hoje", "amanha", "ta",
    "eu", "coloca", "toca", "pausa", "para", "de", "da", "por", "favor", "quem", "tem", "como",
    "esta", "confirmo", "cancela", "desliga", "aumenta", "diminui", "acha", "procura", "lembra",
    "isso", "quando", "onde", "quanto", "e",
];
const ENGLISH: &[&str] = &[
    "the", "what", "whats", "is", "are", "open", "close", "my", "you", "your", "please", "how",
    "turn", "set", "remind", "remember", "it", "tell", "where", "who", "when", "why", "can", "and",
    "of", "to", "find", "shut", "search", "this", "that", "i", "hello", "thanks", "raise", "lower",
    "lock",
];
const SPANISH: &[&str] = &[
    "el",
    "los",
    "las",
    "y",
    "es",
    "cierra",
    "abre",
    "abrir",
    "que",
    "cual",
    "como",
    "donde",
    "hoy",
    "manana",
    "muy",
    "puedes",
    "dime",
    "hay",
    "del",
    "al",
    "tengo",
    "eres",
    "quien",
    "pon",
    "sube",
    "baja",
    "recuerdame",
    "recuerda",
    "hora",
    "mi",
    "una",
    "un",
    "la",
    "de",
    "por",
    "favor",
    "volumen",
    "ordenador",
    "apaga",
    "busca",
    "cuanto",
    "en",
    "con",
    "esta",
    "para",
    "hola",
    "gracias",
    "quiero",
];
const ITALIAN: &[&str] = &[
    "il",
    "che",
    "di",
    "apri",
    "chiudi",
    "sono",
    "ore",
    "della",
    "per",
    "favore",
    "ho",
    "mio",
    "mia",
    "come",
    "cosa",
    "oggi",
    "domani",
    "ricordami",
    "ricorda",
    "alza",
    "abbassa",
    "dove",
    "puoi",
    "non",
    "gli",
    "sei",
    "metti",
    "spegni",
    "riavvia",
    "cerca",
    "trova",
    "un",
    "una",
    "la",
    "e",
    "chi",
    "quanto",
    "mi",
    "quale",
    "ciao",
    "grazie",
    "lo",
    "si",
    "del",
];

pub fn language_of(text: &str) -> Option<Language> {
    let folded = fold(text);
    let count = |list: &[&str]| folded.split(' ').filter(|word| list.contains(word)).count();
    let portuguese = count(PORTUGUESE);
    if portuguese == 0 && count(ENGLISH) > 0 {
        return Some(Language::English);
    }
    let (spanish, italian) = (count(SPANISH), count(ITALIAN));
    if spanish.max(italian) > portuguese && spanish != italian {
        return Some(if spanish > italian {
            Language::Spanish
        } else {
            Language::Italian
        });
    }
    if count(ENGLISH) >= 2 && count(ENGLISH) > portuguese + 2 {
        return Some(Language::English);
    }
    (portuguese > 0).then_some(Language::Portuguese)
}

pub fn language_heard(text: &str, detected: Language) -> Language {
    let written = language_of(text);
    if detected == Language::Portuguese {
        return written
            .filter(|language| *language == Language::English)
            .unwrap_or(detected);
    }
    let is_name = written.is_none() && fold(text).split(' ').count() < 2;
    if is_name || written == Some(Language::Portuguese) {
        Language::Portuguese
    } else {
        detected
    }
}

fn is_short(speech: Duration) -> bool {
    const MIN_SPEECH: Duration = Duration::from_secs(2);
    speech < MIN_SPEECH
}

pub fn choose_language(
    detected: Language,
    confidence: f32,
    speech: Duration,
    default: &Language,
) -> Language {
    const ENOUGH: f32 = 0.7;
    const ENOUGH_WHEN_SHORT: f32 = 0.85;

    let enough = if is_short(speech) {
        ENOUGH_WHEN_SHORT
    } else {
        ENOUGH
    };
    if confidence >= enough {
        detected
    } else {
        default.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn written_requests_reveal_their_language() {
        for (text, language) in [
            ("open Spotify", Language::English),
            ("what time is it?", Language::English),
            ("remind me to call Ana at 3", Language::English),
            ("abre el navegador", Language::Spanish),
            ("¿qué hora es?", Language::Spanish),
            ("sube el volumen", Language::Spanish),
            ("apri il browser", Language::Italian),
            ("che ore sono?", Language::Italian),
            ("abre o Spotify", Language::Portuguese),
            ("abre o The Last of Us", Language::Portuguese),
            ("que horas são?", Language::Portuguese),
            ("me lembra de ligar para a Ana às 15h", Language::Portuguese),
            ("desliga o computador", Language::Portuguese),
            ("qual é a previsão do tempo?", Language::Portuguese),
            ("abre a pasta de downloads", Language::Portuguese),
            ("quanto está o dólar hoje?", Language::Portuguese),
        ] {
            assert_eq!(language_of(text), Some(language), "{text}");
        }
        assert_eq!(language_of("Spotify"), None);
    }

    #[test]
    fn names_and_accents_do_not_change_the_language() {
        let heard = language_heard;
        assert_eq!(heard("YouTube.", Language::English), Language::Portuguese);
        assert_eq!(
            heard("abre o Spotify", Language::Italian),
            Language::Portuguese
        );
        assert_eq!(
            heard("How are you?", Language::Portuguese),
            Language::English
        );
        assert_eq!(heard("Che ore sono?", Language::Italian), Language::Italian);
        assert_eq!(heard("Hello!", Language::English), Language::English);
        for text in ["pause a música", "time do Flamengo", "show", "stop"] {
            assert_eq!(
                heard(text, Language::Portuguese),
                Language::Portuguese,
                "{text}"
            );
        }
    }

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
        assert_eq!(choose(0.8, 1), Language::Portuguese);
        assert_eq!(choose(0.9, 1), Language::English);
    }

    #[test]
    fn regional_tags_map_to_the_primary_language() {
        assert_eq!(Language::from_tag("pt-BR"), Language::Portuguese);
        assert_eq!(Language::from_tag("EN_us"), Language::English);
        assert!(!Language::from_tag("fr").has_voice());
    }
}
