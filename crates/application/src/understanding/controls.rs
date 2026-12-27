use std::sync::LazyLock;

use daemon_domain::text::fold;
use regex::Regex;

use crate::pattern;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Control {
    Rename { name: String },
    Pronounce { term: String, spoken: String },
    StopListening,
    Quit,
    Introduce,
    Stop,
    LearnVoice,
    ForgetVoice,
    Remember { what: String },
    ForgetLast,
    ForgetAbout { what: String },
    ForgetEverything,
    TellMemories,
    NewConversation,
    ResumeConversation { about: String },
}

pub fn recognize(request: &str) -> Option<Control> {
    static RENAME: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?ix)^
            (?: (?:e\s+|a\s+partir\s+de\s+)? agora ,?\s+ )?
            (?: (?:o\s+)? seu\s+ (?:novo\s+)? nome\s+ (?:agora\s+)? (?:é|e|será|vai\s+ser|passa\s+a\s+ser)
              | (?:muda|mude|troca|troque|altera|altere)\s+ (?:o\s+)? (?:seu\s+)? nome\s+ (?:para|pra|por)
              | (?:você\s+)? (?:agora\s+)? (?:se\s+chama|vai\s+se\s+chamar)
              | (?:eu\s+)? (?:vou|quero)\s+ (?:te|lhe)\s+ chamar\s+ de
            )\s+ (?:agora\s+)?
            (?P<name>.+)$",
        )
    });
    static STOP_LISTENING: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(por favor )?(para|pare|parar) de (me )?(ouvir|escutar)( por favor| agora)?$|^(desliga|desligue|muta|mute|silencia|silencie|corta|fecha|feche) (o )?(seu |meu )?(microfone|mic)$|^(se muta|fica mudo|fique mudo)$",
        )
    });

    if STOP_LISTENING.is_match(&fold(request)) {
        return Some(Control::StopListening);
    }
    static QUIT: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:(?:pode )?(?:fecha|feche|encerra|encerre|desliga|desligue|fechar|encerrar|desligar)(?: o assistente| voce)|pode (?:se )?(?:fechar|encerrar|desligar)|se (?:fecha|feche|encerra|encerre|desliga|desligue))$",
        )
    });
    if QUIT.is_match(&fold(request)) {
        return Some(Control::Quit);
    }
    static INTRODUCE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:(?:mas |e |me (?:diz|diga|fala) )?(?:afinal )?quem (?:e|eh) (?:voce|tu)|voce e quem|(?:se apresenta|se apresente|apresente se)(?: para (?:ele|ela|eles|elas|todos|o pessoal|a galera))?|o que (?:e )?voce (?:e|eh))$",
        )
    });
    if INTRODUCE.is_match(&fold(request)) {
        return Some(Control::Introduce);
    }
    static STOP: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:(?:ja |ok |ta bom |esta bom |ta |esta |por favor |pode )*(?:para|pare|parar|chega|basta|silencio|quieto|stop|stop it|be quiet|enough|callate|basta ya|fermati|zitto|(?:nao )?cancela(?:r)?(?: isso)?|deixa|deixa pra la|deixa para la|ta bom|esta bom|fica quieto|fique quieto|cala a boca|cale a boca)(?: de (?:falar|ler)| com isso| ai| agora| por favor| ja)*)$",
        )
    });
    if STOP.is_match(&fold(request)) {
        return Some(Control::Stop);
    }
    static LEARN: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:(?:pode |quero que voce )?(?:aprend\w+|reconhec\w+|grav\w+|cadastr\w+|memoriz\w+|conhec\w+) (?:a )?minha voz|(?:a partir de agora )?so (?:me )?(?:obedec\w+|atend\w+|respond\w+|escut\w+|ouc\w+|ouv\w+) (?:a |so a )?(?:mim|minha voz|eu))$",
        )
    });
    static UNLEARN: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:(?:esquec\w+|apag\w+) (?:a )?minha voz|(?:pode |volta a |volte a )?(?:obedec\w+|atend\w+|respond\w+|ouv\w+|ouca) (?:a )?(?:todo mundo|todos|qualquer um|qualquer pessoa))$",
        )
    });
    if LEARN.is_match(&fold(request)) {
        return Some(Control::LearnVoice);
    }
    if UNLEARN.is_match(&fold(request)) {
        return Some(Control::ForgetVoice);
    }
    if let Some(control) = memory(request) {
        return Some(control);
    }
    let request = request.trim_start_matches([',', '.', '!', '?', ' ']);
    if let Some(control) = pronunciation(request) {
        return Some(control);
    }
    let name = clean_name(RENAME.captures(request)?.name("name")?.as_str())?;
    Some(Control::Rename { name })
}

pub fn closes_who_was_named(request: &str) -> bool {
    static CLOSE: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:pode )?(?:fecha|feche|fechar|encerra|encerre|encerrar|desliga|desligue|desligar)(?: o| a)?$",
        )
    });
    CLOSE.is_match(&fold(request))
}

fn memory(request: &str) -> Option<Control> {
    static REMEMBER: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?ix)^[\s,.]* (?:por\sfavor,?\s)? (?:se\s)?
            (?: lembr[ae] | memoriz[ae] | guard[ae] | anot[ae] | grav[ae] | n[ãa]o\s(?:se\s)?esque[çc][ae] )
            (?:-se)? (?:\s(?:a[íi]|isso|bem|na\smem[óo]ria))? (?:\sde)? (?:\s?[:,]\s?|\s)
            que\s+ (?P<what>.+)$",
        )
    });
    static FORGET_ALL: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:apaga|apague|esquece|esqueca|limpa|limpe|exclui|exclua) (?:tudo|(?:todas as |as )(?:suas |minhas )?memorias|(?:toda )?(?:a )?(?:sua )?memoria toda|toda (?:a )?(?:sua )?memoria|tudo (?:o )?que (?:voce )?(?:sabe|lembra|guardou)(?: (?:sobre|de) mim)?|tudo sobre mim)$",
        )
    });
    static FORGET_LAST: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:esquece|esqueca) (?:isso|isto|o que eu (?:acabei de )?(?:disse|falei|dizer|falar))(?: que eu (?:te )?(?:disse|falei))?$",
        )
    });
    static FORGET_ABOUT: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:(?:esquece|esqueca)|(?:apaga|apague) da (?:sua )?memoria) (?:(?:o )?que (?:eu (?:te )?(?:disse|falei) (?:sobre|que) )?|sobre )?(?:o |a |os |as )?(?P<what>.+)$",
        )
    });
    static TELL: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:me (?:diz|diga|fala|conta) )?(?:o )?que (?:e que )?(?:voce )?(?:sabe|lembra|guardou|conhece)(?: voce)? (?:sobre|de|a respeito de) mim$|^quais (?:sao )?(?:as )?(?:suas )?memorias(?: voce tem)?(?: sobre mim)?$",
        )
    });
    static NEW: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:(?:vamos )?(?:comecar|comeca|comece|inicia|inicie|iniciar|abre|abrir) )?(?:uma )?(?:nova conversa|conversa nova)$|^(?:vamos )?(?:muda|mude|mudar) de assunto$",
        )
    });
    static RESUME: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:vamos )?(?:continua|continue|continuar|retoma|retome|retomar|volta|volte|voltar)(?: para| pra)?(?: a| aquela| naquela| na)? conversa (?:sobre|de|do|da) (?:o |a |os |as )?(?P<about>.+)$",
        )
    });

    let text = fold(request);
    if FORGET_ALL.is_match(&text) {
        Some(Control::ForgetEverything)
    } else if FORGET_LAST.is_match(&text) {
        Some(Control::ForgetLast)
    } else if TELL.is_match(&text) {
        Some(Control::TellMemories)
    } else if NEW.is_match(&text) {
        Some(Control::NewConversation)
    } else if let Some(found) = RESUME.captures(&text) {
        Some(Control::ResumeConversation {
            about: found["about"].to_owned(),
        })
    } else if let Some(found) = REMEMBER.captures(request) {
        let what = found["what"].trim_end_matches(['.', '!', ' ']).to_owned();
        (!what.ends_with('?')).then_some(Control::Remember { what })
    } else {
        FORGET_ABOUT
            .captures(&text)
            .map(|found| Control::ForgetAbout {
                what: found["what"].to_owned(),
            })
    }
}

fn pronunciation(request: &str) -> Option<Control> {
    static CORRECTION: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"(?ix)^
            (?: (?:o\s+(?:certo|correto)\s+é\s+)?
                (?:(?:a\s+)? pron[úu]ncia\s+ (?:correta\s+)? d[eoa]\s+ (?P<a>.+?)\s+ é
                  | pronuncia\s+ (?P<b>.+?)\s+ como
                  | (?P<c>.+?)\s+ (?:se\s+)? (?:pronuncia(?:-se)?|se\s+(?:fala|lê|diz)) )
            )\s+ (?:assim\s*[,:]?\s+)? (?P<spoken>.+)$",
        )
    });
    static QUESTION: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"^(?:como|o que|qual|quando|quem|por que|voce sabe)\b"));
    if QUESTION.is_match(&fold(request)) {
        return None;
    }
    let found = CORRECTION.captures(request)?;
    let term = ["a", "b", "c"].iter().find_map(|name| found.name(name))?;
    let clean = |text: &str| {
        let text = text.trim_matches(|c: char| !c.is_alphanumeric()).to_owned();
        let words = text.split_whitespace().count();
        (1..=4).contains(&words).then_some(text)
    };
    Some(Control::Pronounce {
        term: clean(term.as_str())?,
        spoken: clean(&found["spoken"])?,
    })
}

fn clean_name(spoken: &str) -> Option<String> {
    let words: Vec<String> = spoken
        .split([',', '.', '!', '?', ';'])
        .next()?
        .split_whitespace()
        .map(|word| word.trim_matches(|c: char| !c.is_alphabetic()))
        .filter(|word| !word.is_empty())
        .map(capitalize)
        .collect();
    let readable = words
        .iter()
        .flat_map(|word| word.chars())
        .all(|c| c.is_alphabetic() || c == '-');
    let letters: usize = words.iter().map(|word| word.chars().count()).sum();
    ((1..=3).contains(&words.len()) && readable && letters >= 2).then(|| words.join(" "))
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learning_and_forgetting_the_voice_are_recognized() {
        for text in [
            "Aprende a minha voz.",
            "Só obedece a mim",
            "Reconheça a minha voz",
        ] {
            assert_eq!(recognize(text), Some(Control::LearnVoice), "{text}");
        }
        for text in ["Esquece a minha voz.", "Pode atender todo mundo"] {
            assert_eq!(recognize(text), Some(Control::ForgetVoice), "{text}");
        }
        assert_eq!(recognize("Grava a minha voz cantando"), None);
    }

    #[test]
    fn being_told_to_be_quiet() {
        for request in [
            "para",
            "Pare!",
            "pode parar",
            "chega",
            "para de falar",
            "já chega",
            "silêncio.",
            "tá bom, para",
            "stop",
        ] {
            assert_eq!(recognize(request), Some(Control::Stop), "{request}");
        }
        for request in [
            "para a música",
            "para onde vai o rio",
            "deixa o volume em 30",
        ] {
            assert_eq!(recognize(request), None, "{request}");
        }
        assert_eq!(recognize("para de ouvir"), Some(Control::StopListening));
    }

    #[test]
    fn the_assistant_is_muted_closed_and_introduced() {
        for (request, control) in [
            ("muta o microfone", Control::StopListening),
            ("desliga o seu microfone", Control::StopListening),
            ("pode encerrar", Control::Quit),
            ("Encerra o assistente.", Control::Quit),
            ("Quem é você?", Control::Introduce),
            ("se apresenta para eles", Control::Introduce),
        ] {
            assert_eq!(recognize(request), Some(control), "{request}");
        }
        for request in [
            "fecha",
            "fecha o",
            "fecha o Discord",
            "desliga o computador",
            "quem é ele",
        ] {
            assert_eq!(recognize(request), None, "{request}");
        }
    }

    #[test]
    fn renames_are_recognized() {
        for (request, name) in [
            ("agora seu nome é Jarvis.", "Jarvis"),
            ("Agora, o seu nome é jarvis", "Jarvis"),
            ("seu nome agora é Sexta-feira!", "Sexta-feira"),
            ("muda seu nome para Zé Maria, por favor", "Zé Maria"),
            ("a partir de agora você se chama Íris", "Íris"),
            (", quero te chamar de Atlas", "Atlas"),
        ] {
            let expected = Control::Rename {
                name: name.to_owned(),
            };
            assert_eq!(recognize(request), Some(expected), "{request}");
        }
    }

    #[test]
    fn pronunciation_corrections_are_recognized() {
        for (request, term, spoken) in [
            ("Spotify se pronuncia ispótifai.", "Spotify", "ispótifai"),
            ("a pronúncia de Discord é discórdi", "Discord", "discórdi"),
            ("pronuncia Steam como istím", "Steam", "istím"),
            ("Wi-Fi se fala assim: uái fái", "Wi-Fi", "uái fái"),
        ] {
            let expected = Control::Pronounce {
                term: term.to_owned(),
                spoken: spoken.to_owned(),
            };
            assert_eq!(recognize(request), Some(expected), "{request}");
        }
        for request in [
            "como se pronuncia",
            "como se diz obrigado em inglês?",
            "como se fala bom dia em japonês",
            "pronuncia Steam",
            "ele me disse ontem que isso se pronuncia de outro jeito mesmo",
        ] {
            assert_eq!(recognize(request), None, "{request}");
        }
    }

    #[test]
    fn stop_listening_is_recognized() {
        for request in ["para de ouvir.", "Pare de me escutar, por favor"] {
            assert_eq!(
                recognize(request),
                Some(Control::StopListening),
                "{request}"
            );
        }
    }

    #[test]
    fn other_requests_are_left_alone() {
        for request in [
            "",
            "qual é o seu nome?",
            "seu nome é",
            "para a música",
            "não para de ouvir música",
            "seu nome é uma frase longa demais para nome",
            "seu nome é 123",
        ] {
            assert_eq!(recognize(request), None, "{request}");
        }
    }

    #[test]
    fn memory_requests() {
        let remember = |what: &str| Control::Remember {
            what: what.to_owned(),
        };
        let about = |what: &str| Control::ForgetAbout {
            what: what.to_owned(),
        };
        for (request, expected) in [
            ("Lembra que eu prefiro café.", remember("eu prefiro café")),
            (
                "lembre-se de que moro em Recife",
                remember("moro em Recife"),
            ),
            ("não esquece que sou alérgico", remember("sou alérgico")),
            ("Anota aí que gosto de chá", remember("gosto de chá")),
            ("esquece isso", Control::ForgetLast),
            ("Esquece o que eu acabei de falar.", Control::ForgetLast),
            ("esquece que eu prefiro café", about("eu prefiro cafe")),
            ("esquece o meu aniversário", about("meu aniversario")),
            ("apaga todas as memórias", Control::ForgetEverything),
            (
                "esquece tudo que você sabe sobre mim",
                Control::ForgetEverything,
            ),
            ("O que você sabe sobre mim?", Control::TellMemories),
            ("o que você lembra de mim", Control::TellMemories),
            ("nova conversa", Control::NewConversation),
            ("Vamos mudar de assunto.", Control::NewConversation),
            (
                "Continua a conversa sobre a viagem.",
                Control::ResumeConversation {
                    about: "viagem".to_owned(),
                },
            ),
        ] {
            assert_eq!(recognize(request), Some(expected), "{request}");
        }
        for request in [
            "lembra que dia é hoje?",
            "apaga o arquivo memórias",
            "o que você sabe sobre buracos negros",
            "continua a música",
            "guarda o arquivo na pasta",
        ] {
            assert_eq!(recognize(request), None, "{request}");
        }
    }
}
