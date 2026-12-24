#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Gender {
    Masculine,
    Feminine,
}

const UNITS: [&str; 20] = [
    "zero",
    "um",
    "dois",
    "três",
    "quatro",
    "cinco",
    "seis",
    "sete",
    "oito",
    "nove",
    "dez",
    "onze",
    "doze",
    "treze",
    "catorze",
    "quinze",
    "dezesseis",
    "dezessete",
    "dezoito",
    "dezenove",
];
const TENS: [&str; 10] = [
    "",
    "dez",
    "vinte",
    "trinta",
    "quarenta",
    "cinquenta",
    "sessenta",
    "setenta",
    "oitenta",
    "noventa",
];
const HUNDREDS: [&str; 10] = [
    "",
    "cento",
    "duzentos",
    "trezentos",
    "quatrocentos",
    "quinhentos",
    "seiscentos",
    "setecentos",
    "oitocentos",
    "novecentos",
];
/// Singular and plural of each group of three digits, from the thousands up.
const SCALES: [(&str, &str); 4] = [
    ("mil", "mil"),
    ("milhão", "milhões"),
    ("bilhão", "bilhões"),
    ("trilhão", "trilhões"),
];
/// The scales above cover up to fifteen digits.
const MAX_DIGITS: usize = 15;

const ORDINAL_UNITS: [&str; 10] = [
    "", "primeiro", "segundo", "terceiro", "quarto", "quinto", "sexto", "sétimo", "oitavo", "nono",
];
const ORDINAL_TENS: [&str; 10] = [
    "",
    "décimo",
    "vigésimo",
    "trigésimo",
    "quadragésimo",
    "quinquagésimo",
    "sexagésimo",
    "septuagésimo",
    "octogésimo",
    "nonagésimo",
];

/// One number as written: `1.234,5` has the integer part `1234` and the fraction `5`.
pub(super) struct Written {
    pub integer: String,
    pub fraction: Option<String>,
    /// How the decimal mark is read: "vírgula" or "ponto".
    mark: &'static str,
}

/// Matches a number the way it is written in Portuguese, or with a decimal point.
pub(super) const NUMBER: &str = r"\d{1,3}(?:\.\d{3})+(?:,\d+)?|\d+(?:[.,]\d+)?";

impl Written {
    pub fn parse(text: &str) -> Self {
        let (integer, fraction, mark) = if let Some((integer, fraction)) = text.split_once(',') {
            (integer, Some(fraction), "vírgula")
        } else {
            match text.split_once('.') {
                // Three digits after a point are a thousands group.
                Some((integer, fraction)) if fraction.len() != 3 && !fraction.contains('.') => {
                    (integer, Some(fraction), "ponto")
                }
                _ => (text, None, "vírgula"),
            }
        };
        Self {
            integer: integer.replace('.', ""),
            fraction: fraction.map(str::to_owned),
            mark,
        }
    }

    pub fn is_one(&self) -> bool {
        self.integer == "1" && self.fraction.is_none()
    }

    pub fn spell(&self, gender: Gender) -> String {
        let integer = integer(&self.integer, gender);
        match &self.fraction {
            Some(fraction) => {
                let mark = self.mark;
                format!("{integer} {mark} {}", self::fraction(fraction))
            }
            None => integer,
        }
    }
}

/// Codes such as "007" and very long sequences are read digit by digit.
pub(super) fn integer(digits: &str, gender: Gender) -> String {
    let is_code = digits.len() > 1 && digits.starts_with('0');
    match digits.parse() {
        Ok(number) if !is_code && digits.len() <= MAX_DIGITS => cardinal(number, gender),
        _ => digit_by_digit(digits),
    }
}

/// Reads up to three decimal digits as a number, keeping the leading zeros.
fn fraction(digits: &str) -> String {
    let significant = digits.trim_start_matches('0');
    if significant.is_empty() || significant.len() > 3 {
        return digit_by_digit(digits);
    }
    let zeros = "zero ".repeat(digits.len() - significant.len());
    format!("{zeros}{}", integer(significant, Gender::Masculine))
}

pub(super) fn digit_by_digit(text: &str) -> String {
    text.chars()
        .filter_map(|c| c.to_digit(10))
        .map(|digit| UNITS[digit as usize])
        .collect::<Vec<_>>()
        .join(" ")
}

/// Spells numbers below one quadrillion; callers send longer ones digit by digit.
pub(super) fn cardinal(number: u64, gender: Gender) -> String {
    if number == 0 {
        return UNITS[0].to_owned();
    }
    let mut groups = Vec::new();
    let mut rest = number;
    while rest > 0 {
        groups.push(rest % 1000);
        rest /= 1000;
    }
    let mut text = String::new();
    for (index, &group) in groups.iter().enumerate().rev() {
        if group == 0 {
            continue;
        }
        if !text.is_empty() {
            let is_last = groups[..index].iter().all(|lower| *lower == 0);
            let is_short = group < 100 || group % 100 == 0;
            text.push_str(if is_last && is_short { " e " } else { " " });
        }
        text.push_str(&scaled_group(group, index, gender));
    }
    text
}

fn scaled_group(group: u64, index: usize, gender: Gender) -> String {
    match index.checked_sub(1).and_then(|scale| SCALES.get(scale)) {
        None => below_thousand(group, gender),
        Some((name, _)) if index == 1 && group == 1 => (*name).to_owned(),
        // Thousands agree with the noun; millions are nouns themselves.
        Some((name, _)) if index == 1 => format!("{} {name}", below_thousand(group, gender)),
        Some((singular, plural)) => {
            let name = if group == 1 { singular } else { plural };
            format!("{} {name}", below_thousand(group, Gender::Masculine))
        }
    }
}

fn below_thousand(number: u64, gender: Gender) -> String {
    if number == 100 {
        return "cem".to_owned();
    }
    let mut parts = Vec::new();
    let (hundreds, rest) = (number / 100, number % 100);
    if hundreds > 0 {
        let name = HUNDREDS[hundreds as usize];
        parts.push(match gender {
            Gender::Feminine if hundreds > 1 => name.replace("os", "as"),
            _ => name.to_owned(),
        });
    }
    if rest >= 20 {
        parts.push(TENS[(rest / 10) as usize].to_owned());
        if rest % 10 > 0 {
            parts.push(unit(rest % 10, gender));
        }
    } else if rest > 0 {
        parts.push(unit(rest, gender));
    }
    parts.join(" e ")
}

fn unit(number: u64, gender: Gender) -> String {
    match (number, gender) {
        (1, Gender::Feminine) => "uma".to_owned(),
        (2, Gender::Feminine) => "duas".to_owned(),
        _ => UNITS[number as usize].to_owned(),
    }
}

/// Ordinals above ninety-nine are rarely spoken, so they fall back to cardinals.
pub(super) fn ordinal(number: u64, gender: Gender) -> String {
    if !(1..100).contains(&number) {
        return cardinal(number, gender);
    }
    [
        ORDINAL_TENS[(number / 10) as usize],
        ORDINAL_UNITS[(number % 10) as usize],
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .map(|part| match (gender, part.strip_suffix('o')) {
        (Gender::Feminine, Some(stem)) => format!("{stem}a"),
        _ => part.to_owned(),
    })
    .collect::<Vec<_>>()
    .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cardinals_follow_portuguese_conjunctions() {
        for (number, expected) in [
            (0, "zero"),
            (21, "vinte e um"),
            (100, "cem"),
            (101, "cento e um"),
            (1000, "mil"),
            (1100, "mil e cem"),
            (1234, "mil duzentos e trinta e quatro"),
            (2026, "dois mil e vinte e seis"),
            (1_000_000, "um milhão"),
            (2_000_001, "dois milhões e um"),
            (3_200_500, "três milhões duzentos mil e quinhentos"),
        ] {
            assert_eq!(cardinal(number, Gender::Masculine), expected);
        }
        assert_eq!(cardinal(2202, Gender::Feminine), "duas mil duzentas e duas");
        assert_eq!(cardinal(2_000_000, Gender::Feminine), "dois milhões");
    }

    #[test]
    fn largest_supported_number_does_not_panic() {
        assert!(integer(&"9".repeat(MAX_DIGITS), Gender::Masculine).contains("trilhões"));
        assert!(integer(&"9".repeat(MAX_DIGITS + 1), Gender::Masculine).starts_with("nove nove"));
    }
}
