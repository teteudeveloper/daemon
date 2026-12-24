use std::sync::LazyLock;

use regex::{Captures, Regex};

use super::{
    numbers::{Gender, cardinal},
    pattern,
};

const MONTHS: [&str; 12] = [
    "janeiro",
    "fevereiro",
    "março",
    "abril",
    "maio",
    "junho",
    "julho",
    "agosto",
    "setembro",
    "outubro",
    "novembro",
    "dezembro",
];

/// Spells dates and times out.
pub(super) fn expand(text: &str) -> String {
    static ISO_DATE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"\b(\d{4})-(\d{2})-(\d{2})(?:T|\b)"));
    static DATE: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"\b(\d{1,2})/(\d{2})(?:/(\d{4}|\d{2}))?\b"));
    static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r"(?i)(?:\b(às|as|são|das)\s+)?\b(\d{1,2}):(\d{2})(?::(\d{2}))?(?:\s?h\b)?\b")
    });
    static HOURS: LazyLock<Regex> = LazyLock::new(|| {
        pattern(r"(?i)(?:\b(às|as|são|das)\s+)?\b(\d{1,2})\s?h(?:(\d{2})(?:min)?)?\b")
    });

    let text = ISO_DATE.replace_all(text, |c: &Captures<'_>| {
        date(&c[3], &c[2], Some(&c[1])).map_or_else(|| c[0].to_owned(), |date| date + " ")
    });
    let text = DATE.replace_all(&text, |c: &Captures<'_>| {
        date(&c[1], &c[2], c.get(3).map(|year| year.as_str())).unwrap_or_else(|| c[0].to_owned())
    });
    let text = CLOCK.replace_all(&text, |c: &Captures<'_>| {
        let preposition = c.get(1).map(|found| found.as_str());
        time_of_day(preposition, number(&c[2]), number(&c[3]))
            .map(|time| match c.get(4).map(|found| number(found.as_str())) {
                Some(seconds @ 1..) => format!("{time} e {}", seconds_text(seconds)),
                _ => time,
            })
            .unwrap_or_else(|| c[0].to_owned())
    });
    HOURS
        .replace_all(&text, |c: &Captures<'_>| {
            let (hour, minute) = (number(&c[2]), c.get(3).map_or(0, |m| number(m.as_str())));
            // "às 8h" is a time of day; "dura 8h" is an amount of time.
            match c.get(1) {
                Some(preposition) => time_of_day(Some(preposition.as_str()), hour, minute)
                    .unwrap_or_else(|| c[0].to_owned()),
                None => duration(hour, minute),
            }
        })
        .into_owned()
}

/// Patterns only capture a few digits, so parsing cannot fail in practice.
fn number(digits: &str) -> u64 {
    digits.parse().unwrap_or_default()
}

fn date(day: &str, month: &str, year: Option<&str>) -> Option<String> {
    let day = number(day);
    let month = usize::try_from(number(month)).ok()?.checked_sub(1)?;
    let month = MONTHS.get(month)?;
    let day = match day {
        1 => "primeiro".to_owned(),
        2..=31 => cardinal(day, Gender::Masculine),
        _ => return None,
    };
    let year = match year {
        Some(short) if short.len() == 2 => format!(" de {}", 2000 + number(short)),
        Some(year) => format!(" de {year}"),
        None => String::new(),
    };
    // The year is left in digits for the number rules to spell.
    Some(format!("{day} de {month}{year}"))
}

fn time_of_day(preposition: Option<&str>, hour: u64, minute: u64) -> Option<String> {
    if hour > 23 || minute > 59 {
        return None;
    }
    let (name, period) = match hour {
        0 => ("meia-noite".to_owned(), ""),
        12 => ("meio-dia".to_owned(), ""),
        _ => (
            cardinal(hour % 12, Gender::Feminine),
            match hour {
                1..=5 => " da madrugada",
                6..=11 => " da manhã",
                13..=17 => " da tarde",
                _ => " da noite",
            },
        ),
    };
    let minutes = match minute {
        0 => String::new(),
        30 => " e meia".to_owned(),
        _ => format!(" e {}", cardinal(minute, Gender::Masculine)),
    };
    let lead = preposition.map_or_else(String::new, |word| agree(word, hour) + " ");
    Some(format!("{lead}{name}{minutes}{period}"))
}

/// One o'clock, noon and midnight are singular, and noon is masculine.
fn agree(preposition: &str, hour: u64) -> String {
    let lower = preposition.to_lowercase();
    let agreed = match (lower.as_str(), hour) {
        ("são", 0 | 1 | 12 | 13) => "é",
        ("são", _) => "são",
        ("das", 12) => "do",
        ("das", 0 | 1 | 13) => "da",
        ("das", _) => "das",
        (_, 12) => "ao",
        (_, 0 | 1 | 13) => "à",
        _ => "às",
    };
    if preposition.starts_with(char::is_uppercase) {
        let mut chars = agreed.chars();
        chars.next().map_or_else(String::new, |first| {
            first.to_uppercase().chain(chars).collect()
        })
    } else {
        agreed.to_owned()
    }
}

fn duration(hours: u64, minutes: u64) -> String {
    let unit = if hours == 1 { "hora" } else { "horas" };
    let hours = format!("{} {unit}", cardinal(hours, Gender::Feminine));
    match minutes {
        0 => hours,
        1 => format!("{hours} e um minuto"),
        _ => format!("{hours} e {} minutos", cardinal(minutes, Gender::Masculine)),
    }
}

fn seconds_text(seconds: u64) -> String {
    let unit = if seconds == 1 { "segundo" } else { "segundos" };
    format!("{} {unit}", cardinal(seconds, Gender::Masculine))
}
