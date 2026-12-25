//! Cleans what comes from the web.

use std::sync::LazyLock;

use regex::{Captures, Regex};

pub(super) fn pattern(text: &str) -> Regex {
    // They are constants, checked by the tests.
    #[allow(clippy::expect_used)]
    Regex::new(text).expect("valid pattern")
}

/// Text without tags nor entities, in one line.
pub(super) fn plain(html: &str) -> String {
    static TAG: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?s)<[^>]*>"));
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"&(?:#(\d{1,7})|#[xX]([0-9a-fA-F]{1,6})|(\w{2,12}));"));
    let text = TAG.replace_all(html, "");
    let text = ENTITY.replace_all(&text, |entity: &Captures<'_>| {
        let code = match (entity.get(1), entity.get(2)) {
            (Some(decimal), _) => decimal.as_str().parse().ok(),
            (_, Some(hexadecimal)) => u32::from_str_radix(hexadecimal.as_str(), 16).ok(),
            _ => None,
        };
        match code {
            Some(code) => char::from_u32(code).unwrap_or(' ').to_string(),
            None => named(&entity[3]).to_owned(),
        }
    });
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn named(entity: &str) -> &'static str {
    match entity {
        "amp" => "&",
        "lt" => "<",
        "gt" => ">",
        "quot" => "\"",
        "apos" => "'",
        "aacute" => "á",
        "eacute" => "é",
        "iacute" => "í",
        "oacute" => "ó",
        "uacute" => "ú",
        "atilde" => "ã",
        "otilde" => "õ",
        "acirc" => "â",
        "ecirc" => "ê",
        "ocirc" => "ô",
        "agrave" => "à",
        "ccedil" => "ç",
        "ordm" | "deg" => "°",
        "ndash" | "mdash" => "-",
        _ => " ",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_cleaned() {
        assert_eq!(
            plain("<p>Ol&aacute;,\n <b>mundo</b> &#233; &#x2F; &amp; &desconhecida;fim</p>"),
            "Olá, mundo é / & fim"
        );
    }
}
