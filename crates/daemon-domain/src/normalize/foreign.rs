use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::{markdown, pattern, tidy_with};
use crate::language::Language;

/// How each language says what the synthesizer cannot read by itself.
struct Words {
    link: &'static str,
    decimal: &'static str,
    /// Whether "1,500" is a thousand and a half, rather than one and a half.
    comma_groups: bool,
    symbols: &'static [(&'static str, &'static str)],
}

const ENGLISH: Words = Words {
    link: "a link",
    decimal: "point",
    comma_groups: true,
    symbols: &[
        ("%", " percent"),
        ("°C", " degrees Celsius"),
        ("°F", " degrees Fahrenheit"),
        ("&", " and "),
        ("+", " plus "),
        ("=", " equals "),
    ],
};
const SPANISH: Words = Words {
    link: "un enlace",
    decimal: "coma",
    comma_groups: false,
    symbols: &[
        ("%", " por ciento"),
        ("°C", " grados Celsius"),
        ("°F", " grados Fahrenheit"),
        ("&", " y "),
        ("+", " más "),
        ("=", " es igual a "),
    ],
};
const ITALIAN: Words = Words {
    link: "un link",
    decimal: "virgola",
    comma_groups: false,
    symbols: &[
        ("%", " per cento"),
        ("°C", " gradi Celsius"),
        ("°F", " gradi Fahrenheit"),
        ("&", " e "),
        ("+", " più "),
        ("=", " uguale a "),
    ],
};

/// The synthesizer already spells plain numbers in these languages, so they are
/// kept, and only what surrounds them is written out. `None` for the others.
pub(super) fn normalize(raw: &str, language: &Language) -> Option<String> {
    static URL: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?:https?://|www\.)\S*[^\s.,;:!?)]"));
    static TIME: LazyLock<Regex> = LazyLock::new(|| pattern(r"\b(\d{1,2}):(\d{2})\b"));
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| pattern(r"\d+(?:[.,]\d+)+"));
    static MONEY: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r"(US\$|R\$|[$€£])\s?(\d+(?: (?:point|coma|virgola) \d+(?: \d)*)?)")
    });
    static MONEY_AFTER: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(\d(?: (?:point|coma|virgola) \d+(?: \d)*)?)\s?([€$£])"));
    static UNIT: LazyLock<Regex> = LazyLock::new(|| pattern(r"(\d) ?(KB|MB|GB|TB|km|kg)\b"));

    let words = match language {
        Language::English => &ENGLISH,
        Language::Spanish => &SPANISH,
        Language::Italian => &ITALIAN,
        Language::Portuguese | Language::Other(_) => return None,
    };
    let text = markdown::strip(raw);
    let text = URL.replace_all(&text, words.link);
    let text = TIME.replace_all(&text, |c: &Captures<'_>| match &c[2] {
        "00" => c[1].to_owned(),
        minutes => format!("{} {minutes}", &c[1]),
    });
    let text = NUMBER.replace_all(&text, |c: &Captures<'_>| number(&c[0], words));
    let text = MONEY.replace_all(&text, |c: &Captures<'_>| {
        format!("{} {}", &c[2], currency(&c[1], language))
    });
    let text = MONEY_AFTER.replace_all(&text, |c: &Captures<'_>| {
        format!("{} {}", &c[1], currency(&c[2], language))
    });
    let text = UNIT.replace_all(&text, |c: &Captures<'_>| {
        format!("{} {}", &c[1], unit(&c[2], language))
    });
    let mut text = text.into_owned();
    for (symbol, word) in words.symbols {
        text = text.replace(symbol, word);
    }
    Some(tidy_with(&text, |c| c.is_ascii_digit()))
}

fn number(text: &str, words: &Words) -> String {
    let parts: Vec<&str> = text.split(['.', ',']).collect();
    let separator = text.chars().find(|c| !c.is_ascii_digit());
    let grouping = if words.comma_groups { ',' } else { '.' };
    let grouped = separator == Some(grouping) && parts[1..].iter().all(|part| part.len() == 3);
    if grouped {
        return parts.concat();
    }
    match parts.as_slice() {
        // Digit by digit, as decimals are read.
        [whole @ .., decimals]
            if whole.len() == 1 || whole[1..].iter().all(|part| part.len() == 3) =>
        {
            let decimals: Vec<String> = decimals.chars().map(String::from).collect();
            format!(
                "{} {} {}",
                whole.concat(),
                words.decimal,
                decimals.join(" ")
            )
        }
        // Versions and addresses.
        _ => parts.join(" "),
    }
}

fn currency(symbol: &str, language: &Language) -> &'static str {
    match (symbol, language) {
        ("R$", Language::English) => "reais",
        ("R$", Language::Spanish) => "reales",
        ("R$", _) => "real",
        ("€", Language::Italian) => "euro",
        ("€", _) => "euros",
        ("£", Language::English) => "pounds",
        ("£", Language::Spanish) => "libras",
        ("£", _) => "sterline",
        (_, Language::English) => "dollars",
        (_, Language::Spanish) => "dólares",
        _ => "dollari",
    }
}

fn unit(short: &str, language: &Language) -> &'static str {
    let italian = *language == Language::Italian;
    match (short, language) {
        ("KB", _) if italian => "kilobyte",
        ("MB", _) if italian => "megabyte",
        ("GB", _) if italian => "gigabyte",
        ("TB", _) if italian => "terabyte",
        ("KB", _) => "kilobytes",
        ("MB", _) => "megabytes",
        ("GB", _) => "gigabytes",
        ("TB", _) => "terabytes",
        ("km", Language::English) => "kilometers",
        ("km", Language::Spanish) => "kilómetros",
        ("km", _) => "chilometri",
        (_, Language::English) => "kilograms",
        (_, Language::Spanish) => "kilogramos",
        _ => "chilogrammi",
    }
}
