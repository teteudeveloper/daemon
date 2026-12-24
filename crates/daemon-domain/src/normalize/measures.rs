use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::{
    numbers::{Gender, NUMBER, Written, digit_by_digit, integer, ordinal},
    pattern,
};

/// Symbol, singular and plural. All of them are masculine; hours are handled as time.
const UNITS: &[(&str, &str, &str)] = &[
    ("GB", "gigabyte", "gigabytes"),
    ("gb", "gigabyte", "gigabytes"),
    ("GiB", "gibibyte", "gibibytes"),
    ("MB", "megabyte", "megabytes"),
    ("mb", "megabyte", "megabytes"),
    ("MiB", "mebibyte", "mebibytes"),
    ("KB", "quilobyte", "quilobytes"),
    ("kB", "quilobyte", "quilobytes"),
    ("kb", "quilobyte", "quilobytes"),
    ("TB", "terabyte", "terabytes"),
    ("tb", "terabyte", "terabytes"),
    ("Gbps", "gigabit por segundo", "gigabits por segundo"),
    ("Mbps", "megabit por segundo", "megabits por segundo"),
    ("GHz", "gigahertz", "gigahertz"),
    ("MHz", "megahertz", "megahertz"),
    ("kHz", "quilohertz", "quilohertz"),
    ("Hz", "hertz", "hertz"),
    ("fps", "quadro por segundo", "quadros por segundo"),
    ("FPS", "quadro por segundo", "quadros por segundo"),
    ("px", "pixel", "pixels"),
    ("km", "quilômetro", "quilômetros"),
    ("m", "metro", "metros"),
    ("cm", "centímetro", "centímetros"),
    ("mm", "milímetro", "milímetros"),
    ("kg", "quilo", "quilos"),
    ("g", "grama", "gramas"),
    ("mg", "miligrama", "miligramas"),
    ("L", "litro", "litros"),
    ("l", "litro", "litros"),
    ("ml", "mililitro", "mililitros"),
    ("mL", "mililitro", "mililitros"),
    ("min", "minuto", "minutos"),
    ("s", "segundo", "segundos"),
    ("ms", "milissegundo", "milissegundos"),
    ("W", "watt", "watts"),
    ("kW", "quilowatt", "quilowatts"),
    ("kWh", "quilowatt-hora", "quilowatts-hora"),
    ("V", "volt", "volts"),
    ("mAh", "miliampere-hora", "miliamperes-hora"),
];

/// Spells money, percentages, units and every remaining number.
pub(super) fn expand(text: &str) -> String {
    let text = expand_phones_and_signs(text);
    let text = expand_money(&text);
    let text = expand_units(&text);
    expand_numbers(&text)
}

fn expand_phones_and_signs(text: &str) -> String {
    static PHONE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"(?:\(?\b\d{2}\)?\s?)?\b\d{4,5}-\d{4}\b"));
    static SIZE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(\d)\s?[x×]\s?(\d)"));
    static RANGE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(\d)\s?[-–]\s?(\d)"));
    static NEGATIVE: LazyLock<Regex> = LazyLock::new(|| pattern(r"(^|[\s(])[-−](\d)"));
    static TIMES: LazyLock<Regex> = LazyLock::new(|| pattern(r"(\d)x\b"));

    let text = PHONE.replace_all(text, |c: &Captures<'_>| digit_by_digit(&c[0]));
    let text = SIZE.replace_all(&text, "$1 por $2");
    let text = RANGE.replace_all(&text, "$1 a $2");
    let text = NEGATIVE.replace_all(&text, "${1}menos $2");
    TIMES.replace_all(&text, "$1 vezes").into_owned()
}

fn expand_money(text: &str) -> String {
    static MONEY: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"(R\$|US\$|\$|€|£)\s?({NUMBER})(?:\s+(mil|milhão|milhões|bilhão|bilhões)\b)?"
        ))
    });
    MONEY
        .replace_all(text, |c: &Captures<'_>| {
            money(&c[1], &Written::parse(&c[2]), c.get(3).map(|s| s.as_str()))
        })
        .into_owned()
}

fn money(symbol: &str, amount: &Written, scale: Option<&str>) -> String {
    let (singular, plural, gender) = match symbol {
        "R$" => ("real", "reais", Gender::Masculine),
        "€" => ("euro", "euros", Gender::Masculine),
        "£" => ("libra", "libras", Gender::Feminine),
        _ => ("dólar", "dólares", Gender::Masculine),
    };
    if let Some(scale) = scale {
        let link = if scale == "mil" { "" } else { " de" };
        let amount = amount.spell(Gender::Masculine);
        return format!("{amount} {scale}{link} {plural}");
    }
    let cents = match amount.fraction.as_deref() {
        // "2,5" means fifty cents, not five.
        Some(tenths) if tenths.len() == 1 => format!("{tenths}0"),
        Some(cents) if cents.len() == 2 => cents.trim_start_matches('0').to_owned(),
        Some(_) => return format!("{} {plural}", amount.spell(gender)),
        None => String::new(),
    };
    let cents = match cents.as_str() {
        "" | "00" => None,
        "1" => Some("um centavo".to_owned()),
        cents => Some(format!("{} centavos", integer(cents, Gender::Masculine))),
    };
    let is_round_million = amount.integer.len() > 6 && amount.integer.ends_with("000000");
    let whole = match amount.integer.as_str() {
        "0" if cents.is_some() => None,
        "1" => Some(format!("{} {singular}", integer("1", gender))),
        digits => {
            let link = if is_round_million { " de" } else { "" };
            Some(format!("{}{link} {plural}", integer(digits, gender)))
        }
    };
    [whole, cents]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" e ")
}

fn expand_units(text: &str) -> String {
    static PERCENT: LazyLock<Regex> = LazyLock::new(|| pattern(&format!(r"\b({NUMBER})\s?%")));
    static DEGREES: LazyLock<Regex> =
        LazyLock::new(|| pattern(&format!(r"\b({NUMBER})\s?(?:[°º]\s?([CF])\b|°)")));
    static AREA: LazyLock<Regex> =
        LazyLock::new(|| pattern(&format!(r"\b({NUMBER})\s?(km|cm|mm|m)([²³])")));
    static UNIT: LazyLock<Regex> = LazyLock::new(|| {
        let mut symbols: Vec<&str> = UNITS.iter().map(|(symbol, ..)| *symbol).collect();
        symbols.sort_by_key(|symbol| std::cmp::Reverse(symbol.len()));
        let symbols = symbols.join("|");
        pattern(&format!(r"\b({NUMBER})\s?({symbols})(?:/(h|s|min))?\b"))
    });

    let text = PERCENT.replace_all(text, |c: &Captures<'_>| {
        format!(
            "{} por cento",
            Written::parse(&c[1]).spell(Gender::Masculine)
        )
    });
    let text = DEGREES.replace_all(&text, |c: &Captures<'_>| {
        let amount = Written::parse(&c[1]);
        let name = if amount.is_one() { "grau" } else { "graus" };
        let scale = match c.get(2).map(|scale| scale.as_str()) {
            Some("C") => " Celsius",
            Some(_) => " Fahrenheit",
            None => "",
        };
        format!("{} {name}{scale}", amount.spell(Gender::Masculine))
    });
    let text = AREA.replace_all(&text, |c: &Captures<'_>| {
        let power = if &c[3] == "²" { "quadrado" } else { "cúbico" };
        let plural = if Written::parse(&c[1]).is_one() {
            ""
        } else {
            "s"
        };
        format!("{} {power}{plural}", quantity(&c[1], &c[2]))
    });
    UNIT.replace_all(&text, |c: &Captures<'_>| {
        let per = match c.get(3).map(|per| per.as_str()) {
            Some("h") => " por hora",
            Some("s") => " por segundo",
            Some(_) => " por minuto",
            None => "",
        };
        format!("{}{per}", quantity(&c[1], &c[2]))
    })
    .into_owned()
}

fn quantity(amount: &str, symbol: &str) -> String {
    let amount = Written::parse(amount);
    let name = UNITS.iter().find(|(known, ..)| *known == symbol).map_or(
        symbol,
        |(_, singular, plural)| {
            if amount.is_one() { singular } else { plural }
        },
    );
    format!("{} {name}", amount.spell(Gender::Masculine))
}

fn expand_numbers(text: &str) -> String {
    static ORDINAL: LazyLock<Regex> = LazyLock::new(|| pattern(r"\b(\d{1,4})\s?([ºª])"));
    static DOTTED: LazyLock<Regex> = LazyLock::new(|| pattern(r"\b\d+(?:\.\d+){2,}\b"));
    static GLUED: LazyLock<Regex> = LazyLock::new(|| pattern(r"(\p{L})_?(\d)"));
    static TRAILING: LazyLock<Regex> = LazyLock::new(|| pattern(r"(\d)_?(\p{L})"));
    static PLAIN: LazyLock<Regex> =
        LazyLock::new(|| pattern(&format!(r"({NUMBER})(?:(\s+)(\p{{L}}+))?")));

    let text = ORDINAL.replace_all(text, |c: &Captures<'_>| {
        let gender = if &c[2] == "ª" {
            Gender::Feminine
        } else {
            Gender::Masculine
        };
        ordinal(c[1].parse().unwrap_or_default(), gender)
    });
    let text = DOTTED.replace_all(&text, |c: &Captures<'_>| {
        let mut parts = c[0].split('.');
        let first = parts.next().unwrap_or_default();
        if first.len() <= 3 && parts.clone().all(|part| part.len() == 3) {
            return c[0].to_owned();
        }
        std::iter::once(first)
            .chain(parts)
            .map(|part| integer(part, Gender::Masculine))
            .collect::<Vec<_>>()
            .join(" ponto ")
    });
    let text = GLUED.replace_all(&text, "$1 $2");
    let text = TRAILING.replace_all(&text, "$1 $2");
    PLAIN
        .replace_all(&text, |c: &Captures<'_>| {
            let number = Written::parse(&c[1]);
            let noun = c.get(3).map_or("", |noun| noun.as_str());
            let spelled = number.spell(gender_of(noun, number.is_one()));
            let space = c.get(2).map_or("", |space| space.as_str());
            // Consecutive numbers would otherwise be glued together.
            format!("{spelled}{space}{noun}")
        })
        .into_owned()
}

/// Guesses the gender of the counted noun by its ending, which covers common nouns.
fn gender_of(noun: &str, singular: bool) -> Gender {
    const MASCULINE: &[&str] = &[
        "dia", "programa", "problema", "sistema", "tema", "mapa", "grama", "cinema", "idioma",
        "para", "da", "na", "pela", "cada", "agora", "ainda", "a", "mas", "das", "nas", "apenas",
        "as", "pelas",
    ];
    const FEMININE_ENDINGS: &[&str] = &["ções", "sões", "dades", "gens", "vezes"];
    const FEMININE_SINGULAR_ENDINGS: &[&str] = &["a", "ção", "são", "dade", "gem", "vez"];

    const FEMININE: &[&str] = &[
        "foto", "moto", "mão", "noite", "parte", "chave", "senha", "rede",
    ];

    let noun = noun.to_lowercase();
    let stem = noun.strip_suffix('s').unwrap_or(&noun);
    if MASCULINE.contains(&noun.as_str()) || MASCULINE.contains(&stem) {
        return Gender::Masculine;
    }
    if FEMININE.contains(&stem) {
        return Gender::Feminine;
    }
    let feminine = if singular {
        FEMININE_SINGULAR_ENDINGS
            .iter()
            .any(|end| noun.ends_with(end))
    } else {
        noun.ends_with("as") || FEMININE_ENDINGS.iter().any(|end| noun.ends_with(end))
    };
    if feminine {
        Gender::Feminine
    } else {
        Gender::Masculine
    }
}
