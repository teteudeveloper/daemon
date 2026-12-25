//! Turns written text into text that can be read aloud. This is the only gate through which text may reach the synthesizer.

mod foreign;
mod markdown;
mod measures;
mod numbers;
mod pronunciations;
mod time;
mod words;

use std::sync::LazyLock;

use regex::Regex;

pub use pronunciations::{InvalidPronunciation, Pronunciations};

use crate::{
    language::Language,
    text::{collapse_whitespace, is_combining_mark},
};

/// Text that is safe to synthesize. The field is private and [`Normalizer`] is the
/// only source, so the compiler keeps raw text away from the voice.
///
/// ```compile_fail
/// let raw = daemon_domain::normalize::SpeakableText("14:30".to_owned());
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpeakableText(String);

impl SpeakableText {
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Splits into sentences, so speech can start before the whole text is ready.
    pub fn sentences(&self) -> Vec<Self> {
        static SENTENCE: LazyLock<Regex> =
            LazyLock::new(|| pattern(r#"[^.!?…]+(?:[.!?…]+["”)]*|$)"#));
        SENTENCE
            .find_iter(&self.0)
            .map(|sentence| sentence.as_str().trim())
            .filter(|sentence| sentence.chars().any(char::is_alphanumeric))
            .map(|sentence| Self(sentence.to_owned()))
            .collect()
    }

    /// Joins sentences that fit together. Read as a whole, they sound like
    /// someone talking, and not like a list.
    pub fn flowing(sentences: Vec<Self>) -> Vec<Self> {
        const LONGEST: usize = 180;
        let mut joined: Vec<Self> = Vec::new();
        for sentence in sentences {
            match joined.last_mut() {
                Some(last) if last.0.chars().count() + sentence.0.chars().count() < LONGEST => {
                    last.0.push(' ');
                    last.0.push_str(&sentence.0);
                }
                _ => joined.push(sentence),
            }
        }
        joined
    }

    /// Splits a long sentence at its first natural pause, so that its beginning
    /// can be heard while the rest is prepared.
    pub fn opening(self) -> Vec<Self> {
        const LONG: usize = 60;
        const SHORTEST: usize = 15;
        const LONGEST: usize = 60;
        if self.0.chars().count() <= LONG {
            return vec![self];
        }
        let pause = self.0.match_indices([',', ';', ':']).find(|(at, _)| {
            (SHORTEST..=LONGEST).contains(&self.0[..*at].chars().count())
                && self.0[at + 1..].starts_with(' ')
        });
        match pause {
            Some((at, _)) => {
                let (start, rest) = self.0.split_at(at + 1);
                vec![Self(start.to_owned()), Self(rest.trim().to_owned())]
            }
            None => vec![self],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("não há nada para falar")]
pub struct NothingToSay;

#[derive(Debug, Clone, Default)]
pub struct Normalizer {
    pronunciations: Pronunciations,
}

impl Normalizer {
    pub fn new(pronunciations: Pronunciations) -> Self {
        Self { pronunciations }
    }

    /// The order matters: each step relies on symbols the next ones consume.
    pub fn normalize(&self, raw: &str) -> Result<SpeakableText, NothingToSay> {
        let text = markdown::strip(raw);
        let text = words::shorten_links_and_paths(&text);
        let text = self.pronunciations.apply(&text);
        let text = time::expand(&text);
        let text = measures::expand(&text);
        let text = words::expand(&text);
        // Again, for words that only exist after expansion, such as "gigabytes".
        let text = self.pronunciations.apply(&text);
        let text = tidy(&text);
        if text.chars().any(char::is_alphabetic) {
            Ok(SpeakableText(text))
        } else {
            Err(NothingToSay)
        }
    }

    /// Like [`Normalizer::normalize`], for an answer in another language. The
    /// user's pronunciations are for the Portuguese voice, so they are left out.
    pub fn normalize_in(
        &self,
        raw: &str,
        language: &Language,
    ) -> Result<SpeakableText, NothingToSay> {
        match foreign::normalize(raw, language) {
            Some(text) if text.chars().any(char::is_alphanumeric) => Ok(SpeakableText(text)),
            Some(_) => Err(NothingToSay),
            None => self.normalize(raw),
        }
    }
}

/// Drops whatever still cannot be read, such as emojis, and fixes the spacing.
fn tidy(text: &str) -> String {
    tidy_with(text, |_| false)
}

/// `keep` lets through what a language reads without help.
fn tidy_with(text: &str, keep: impl Fn(char) -> bool) -> String {
    static BEFORE_MARK: LazyLock<Regex> = LazyLock::new(|| pattern(r"\s+([,.;:!?…)])"));
    static REPEATED: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"[,;:](?:\s*[,;:])*\s*([,;:.!?])"));
    static LEADING: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[\s,.;:!?)]+"));

    let kept: String = text
        .chars()
        .map(|c| {
            if is_pronounceable(c) || keep(c) {
                c
            } else {
                ' '
            }
        })
        .collect();
    let text = collapse_whitespace(&kept);
    let text = BEFORE_MARK.replace_all(&text, "$1");
    let text = REPEATED.replace_all(&text, "$1");
    LEADING.replace(&text, "").into_owned()
}

fn is_pronounceable(c: char) -> bool {
    // Ordinal marks and letter-like symbols count as alphabetic in Unicode.
    let symbol = matches!(c, 'ª' | 'º' | '\u{2100}'..='\u{214F}' | '\u{2460}'..='\u{24FF}');
    (c.is_alphabetic() && !symbol)
        || c.is_whitespace()
        || is_combining_mark(c)
        || ".,;:!?¿¡'’\"“”-–—…()".contains(c)
}

/// Compiles one of the fixed patterns of this module.
///
/// Invariant: every pattern is a literal exercised by the tests below, so a
/// failure here is a programming error that cannot depend on user input.
#[expect(clippy::expect_used)]
fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("fixed pattern must be valid")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn say(raw: &str) -> String {
        Normalizer::default()
            .normalize(raw)
            .unwrap_or_else(|error| panic!("{raw:?}: {error}"))
            .as_str()
            .to_owned()
    }

    #[track_caller]
    fn check(cases: &[(&str, &str)]) {
        for (raw, expected) in cases {
            assert_eq!(say(raw), *expected, "{raw}");
        }
    }

    #[test]
    fn plain_sentences_are_untouched() {
        check(&[
            ("Pronto,\n  senhor Carlos.", "Pronto, senhor Carlos."),
            ("Bem-vindo! Tudo certo?", "Bem-vindo! Tudo certo?"),
        ]);
    }

    #[test]
    fn times() {
        check(&[
            ("14:30", "duas e meia da tarde"),
            ("São 14:30.", "São duas e meia da tarde."),
            ("São 13:00", "É uma da tarde"),
            ("às 13h", "à uma da tarde"),
            ("às 12:00", "ao meio-dia"),
            ("às 00:15", "à meia-noite e quinze"),
            (
                "das 8h às 18h30",
                "das oito da manhã às seis e meia da noite",
            ),
            ("são 3:05", "são três e cinco da madrugada"),
            ("dura 2h30", "dura duas horas e trinta minutos"),
            ("dura 1h", "dura uma hora"),
        ]);
    }

    #[test]
    fn dates() {
        check(&[
            (
                "24/12/2026",
                "vinte e quatro de dezembro de dois mil e vinte e seis",
            ),
            (
                "2026-01-01",
                "primeiro de janeiro de dois mil e vinte e seis",
            ),
            ("dia 05/03", "dia cinco de março"),
        ]);
    }

    #[test]
    fn money_and_percentages() {
        check(&[
            (
                "R$ 1.234,56",
                "mil duzentos e trinta e quatro reais e cinquenta e seis centavos",
            ),
            ("R$ 1,00", "um real"),
            ("R$ 0,50", "cinquenta centavos"),
            ("US$ 2,5 milhões", "dois vírgula cinco milhões de dólares"),
            ("R$ 1.000.000", "um milhão de reais"),
            ("Custa R$ 10.", "Custa dez reais."),
            ("£ 2", "duas libras"),
            ("12,5%", "doze vírgula cinco por cento"),
        ]);
    }

    #[test]
    fn units() {
        check(&[
            ("8GB", "oito gigabytes"),
            ("1 TB", "um terabyte"),
            ("100 km/h", "cem quilômetros por hora"),
            ("-3 °C", "menos três graus Celsius"),
            ("25°C", "vinte e cinco graus Celsius"),
            ("3,2 GHz", "três vírgula dois gigahertz"),
            ("60 m²", "sessenta metros quadrados"),
            ("50 MB/s", "cinquenta megabytes por segundo"),
        ]);
    }

    #[test]
    fn plain_numbers() {
        check(&[
            ("2 janelas e 2 arquivos", "duas janelas e dois arquivos"),
            ("1 pasta", "uma pasta"),
            ("1 programa", "um programa"),
            ("200 configurações", "duzentas configurações"),
            ("1.500 fotos", "mil e quinhentas fotos"),
            ("0,05", "zero vírgula zero cinco"),
            ("versão 1.92.0", "versão um ponto noventa e dois ponto zero"),
            (
                "127.0.0.1",
                "cento e vinte e sete ponto zero ponto zero ponto um",
            ),
            ("código 007", "código zero zero sete"),
            ("1º lugar, 21ª vez", "primeiro lugar, vigésima primeira vez"),
            ("de 10-20", "de dez a vinte"),
            ("1920x1080", "mil novecentos e vinte por mil e oitenta"),
            ("Falta 3x mais", "Falta três vezes mais"),
        ]);
    }

    #[test]
    fn acronyms_and_abbreviations() {
        check(&[
            ("a CPU e a GPU", "a cê pê u e a gê pê u"),
            ("memória RAM", "memória ram"),
            ("3 PDFs", "três pê dê éfes"),
            ("O Dr. Silva", "O doutor Silva"),
            ("RTX 3050", "érre tê xis três mil e cinquenta"),
            ("MP3", "eme pê três"),
            ("NÃO pode", "não pode"),
        ]);
    }

    #[test]
    fn markdown_emojis_and_code_are_removed() {
        check(&[
            ("**Pronto** 👍🏽, `ls` rodou", "Pronto, ls rodou"),
            ("# Título\n- um\n- dois", "Título. um. dois."),
            ("Veja:\n```rust\nlet x = 1;\n```\nfim", "Veja: fim"),
            ("nome_do_arquivo", "nome do arquivo"),
        ]);
    }

    #[test]
    fn links_and_paths_become_short() {
        check(&[
            ("Abra https://exemplo.com/a?b=1.", "Abra um link."),
            ("o link https://x.io/y", "o link"),
            ("[a página](https://x.io)", "a página"),
            (
                "Salvei em /home/x/docs/nota.pdf.",
                "Salvei em nota ponto pê dê éfe.",
            ),
            ("em ~/Downloads", "em Downloads"),
            ("google.com", "google ponto com"),
        ]);
    }

    #[test]
    fn nothing_unreadable_survives() {
        for raw in [
            "½ ① ² ℹ️ 日 x=1 & y<2 #3 @a 5% $ € 1e10 0x1F 99999999999999999999",
            "a/b\\c|d ^ ~ {z} [w] 10:99 32/13/2026 1..2 3,,4 -- 5-",
        ] {
            let text = say(raw);
            assert!(text.chars().all(is_pronounceable), "{text}");
            assert!(!text.chars().any(char::is_numeric), "{text}");
        }
    }

    #[test]
    fn empty_results_are_refused() {
        for raw in ["", " ... ", "🎉", "```\ncode\n```"] {
            assert_eq!(
                Normalizer::default().normalize(raw),
                Err(NothingToSay),
                "{raw}"
            );
        }
    }

    #[test]
    fn the_dictionary_applies_to_whole_words_only() {
        let normalizer = Normalizer::new(
            Pronunciations::new([
                ("Git".to_owned(), "guít".to_owned()),
                ("GitHub".to_owned(), "guít râb".to_owned()),
            ])
            .unwrap(),
        );
        let text = normalizer.normalize("O git, o GITHUB e o digito").unwrap();
        assert_eq!(text.as_str(), "O guít, o guít râb e o digito");
    }

    #[test]
    fn other_languages_keep_numbers_but_not_symbols() {
        for (language, raw, expected) in [
            (
                Language::English,
                "**It is 14:30**, 25% of 3.5 GB. That costs $1,500 at https://a.com/b.",
                "It is 14 30, 25 percent of 3 point 5 gigabytes. That costs 1500 dollars at a link.",
            ),
            (
                Language::Spanish,
                "Son 1.500 € y 21,5 °C 🙂",
                "Son 1500 euros y 21 coma 5 grados Celsius",
            ),
            (
                Language::Italian,
                "3,14 + 1 km",
                "3 virgola 1 4 più 1 chilometri",
            ),
        ] {
            let text = Normalizer::default().normalize_in(raw, &language).unwrap();
            assert_eq!(text.as_str(), expected);
        }
        let text = Normalizer::default()
            .normalize_in("São 14:30.", &Language::Portuguese)
            .unwrap();
        assert_eq!(text.as_str(), "São duas e meia da tarde.");
    }

    #[test]
    fn long_sentences_open_at_their_first_pause() {
        let open = |text: &str| -> Vec<String> {
            let text = Normalizer::default().normalize(text).unwrap();
            text.opening().into_iter().map(|part| part.0).collect()
        };
        assert_eq!(
            open("Bom, o clima de Gramado em julho é frio e seco, com noites perto de zero."),
            [
                "Bom, o clima de Gramado em julho é frio e seco,",
                "com noites perto de zero."
            ]
        );
        assert_eq!(open("São três da tarde, senhor.").len(), 1);
        assert_eq!(open(&"palavra ".repeat(12)).len(), 1);
    }

    #[test]
    fn short_sentences_flow_together() {
        let text = Normalizer::default()
            .normalize("Tudo certo. Pode falar.")
            .unwrap();
        assert_eq!(SpeakableText::flowing(text.sentences()), [text]);
    }

    #[test]
    fn sentences_are_split_at_final_marks() {
        let text = Normalizer::default()
            .normalize("São 14:30. Tudo certo? \"Sim!\" Abrindo o arquivo a.txt")
            .unwrap();
        let sentences: Vec<_> = text.sentences().iter().map(|s| s.0.clone()).collect();
        assert_eq!(
            sentences,
            [
                "São duas e meia da tarde.",
                "Tudo certo?",
                "\"Sim!\"",
                "Abrindo o arquivo a ponto tê xis tê",
            ]
        );
    }
}
