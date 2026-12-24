/// Reads a percentage already folded, in digits or in words.
pub fn percent(text: &str) -> Option<u32> {
    let text = text.trim_end_matches("por cento").trim();
    if let Ok(number) = text.parse() {
        return Some(number);
    }
    match text {
        "maximo" | "cem" => return Some(100),
        "minimo" => return Some(0),
        "metade" => return Some(50),
        _ => {}
    }
    const WORDS: [&str; 20] = [
        "zero",
        "um",
        "dois",
        "tres",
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
        "quatorze",
        "quinze",
        "dezesseis",
        "dezessete",
        "dezoito",
        "dezenove",
    ];
    const TENS: [&str; 8] = [
        "vinte",
        "trinta",
        "quarenta",
        "cinquenta",
        "sessenta",
        "setenta",
        "oitenta",
        "noventa",
    ];
    let small = |word: &str| WORDS.iter().position(|known| *known == word);
    let ten = |word: &str| TENS.iter().position(|known| *known == word);
    let number = match text.split_once(" e ") {
        Some((tens, units)) => {
            let units = small(units).filter(|units| (1..10).contains(units))?;
            (ten(tens)? + 2) * 10 + units
        }
        None => small(text).or_else(|| ten(text).map(|index| (index + 2) * 10))?,
    };
    u32::try_from(number).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentages_are_read_in_digits_and_words() {
        for (text, number) in [
            ("50", 50),
            ("30 por cento", 30),
            ("setenta e cinco", 75),
            ("vinte por cento", 20),
            ("quinze", 15),
            ("maximo", 100),
        ] {
            assert_eq!(percent(text), Some(number), "{text}");
        }
        for text in ["", "muito", "vinte e vinte", "cinco e dois", "-1"] {
            assert_eq!(percent(text), None, "{text}");
        }
    }
}
