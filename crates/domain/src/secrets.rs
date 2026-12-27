use std::sync::LazyLock;

use regex::Regex;

#[expect(clippy::expect_used)]
fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("fixed pattern must be valid")
}

static SECRET: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?ix)
        (?: senha | password | passwd | token | secret | segredo | api[_-]?key | chave )
            \s* (?: [:=] | \s é \s | \s is \s ) \s* \S+
        | \b (?: sk | pk | ghp | gho | github_pat | glpat | xox[abp] ) [-_] [\w-]{8,}
        | \b AKIA [A-Z0-9]{12,}
        | \b eyJ [\w-]+ \. [\w.-]+
        | -----BEGIN [\s\S]*
        | \b [0-9a-f]{32,} \b
        ",
    )
});

pub fn mask(text: &str) -> String {
    SECRET.replace_all(text, "[oculto]").into_owned()
}

pub fn reveals_secret(text: &str) -> bool {
    static SPOKEN: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?ix)
            \b (?: senhas? | password | contraseña | passwords? | pin | cvv | cvc | tokens? | segredos?
               | c[óo]digo\s de\s (?:seguran[çc]a|acesso|verifica[çc][ãa]o)
               | chaves?\s (?:de\s|da\s)? (?:acesso|api|pix|criptografia|privada)
               | (?:n[úu]mero\s d[oe]\s (?:meu\s)? )? cart[ãa]o\s (?:de\s)? (?:cr[ée]dito|d[ée]bito)
            ) \b .{0,60}? (?: [:=] | \b (?:é|e|eh|são|is|es) \b | \d{3,} )",
        )
    });
    SECRET.is_match(text) || SPOKEN.is_match(text) || has_card_number(text)
}

fn has_card_number(text: &str) -> bool {
    static DIGITS: LazyLock<Regex> = LazyLock::new(|| pattern(r"\d(?:[ .-]?\d){12,18}"));
    DIGITS.find_iter(text).any(|found| {
        let digits: Vec<u32> = found
            .as_str()
            .chars()
            .filter_map(|c| c.to_digit(10))
            .collect();
        let sum: u32 = digits
            .iter()
            .rev()
            .enumerate()
            .map(|(index, digit)| match (index % 2, digit * 2) {
                (0, _) => *digit,
                (_, double) if double > 9 => double - 9,
                (_, double) => double,
            })
            .sum();
        sum.is_multiple_of(10)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_recognized() {
        for text in [
            "minha senha é batata123",
            "a senha do banco é batata",
            "a senha do wifi: casa azul",
            "o PIN do celular é 4321",
            "o número do meu cartão de crédito é 4111 1111 1111 1111",
            "anota 4111-1111-1111-1111",
            "o código de segurança é 123",
            "token: abc",
            "ghp_abcdefghijklmnop",
            "minha chave pix é meu telefone",
        ] {
            assert!(reveals_secret(text), "{text}");
        }
    }

    #[test]
    fn ordinary_facts_are_not_secrets() {
        for text in [
            "meu aniversário é dia 5 de maio",
            "prefiro respostas curtas",
            "meu telefone é 11 98765-4321",
            "o pedido 1234 5678 9012 3456 chegou",
            "preciso trocar a senha do banco",
            "o pino da mesa quebrou",
        ] {
            assert!(!reveals_secret(text), "{text}");
        }
    }
}
