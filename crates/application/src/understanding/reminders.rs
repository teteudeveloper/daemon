use std::{ops::Range, sync::LazyLock, time::Duration};

use daemon_domain::text::fold;
use jiff::{ToSpan, ZonedDateTime, civil::Weekday};
use regex::{Captures, Regex};

use super::numbers::percent;
use crate::pattern;

const MAX_DAYS: u64 = 366;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReminderRequest {
    Create { what: String, when: When },
    WithoutTime,
    List,
    Agenda { day: Day },
    Cancel { about: String },
    CancelAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum When {
    In(Duration),
    At {
        day: Day,
        hour: i8,
        minute: i8,
        is_exact: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Day {
    Next,
    Today,
    Tomorrow,
    AfterTomorrow,
    On(Weekday),
}

const NUMBER: &str = r"(?:\d{1,3}|uma?|dois|duas|tres|quatro|cinco|seis|sete|oito|nove|dez|onze|doze|treze|quatorze|catorze|quinze|dezesseis|dezessete|dezoito|dezenove|(?:vinte|trinta|quarenta|cinquenta)(?: e (?:uma?|dois|duas|tres|quatro|cinco|seis|sete|oito|nove))?)";

const NOUN: &str = r"(?:lembretes?|alarmes?|timers?|temporizador(?:es)?|despertador(?:es)?)";

pub fn recognize(request: &str) -> Option<ReminderRequest> {
    static LIST: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"^(?:(?:quais|que) (?:sao )?(?:os )?(?:meus )?{NOUN}(?: eu)?(?: tenho| tem| estao marcados| ativos)*|(?:me (?:diz|diga|fala|mostra) |lista |liste )(?:os )?(?:meus )?{NOUN}|(?:eu )?(?:tenho|tem) (?:algum|alguns) {NOUN}(?: marcados?| ativos?)?)$"
        ))
    });
    static CANCEL_ALL: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:cancela|cancele|apaga|apague|remove|remova|desliga|desligue) (?:todos )?(?:os )?(?:meus )?(?:lembretes|alarmes|timers|temporizadores)$",
        )
    });
    static CANCEL: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"^(?:cancela|cancele|apaga|apague|remove|remova|desliga|desligue) (?:o |a |meu |esse )?(?:ultimo )?{NOUN}(?: (?:de|do|da|para|pra|sobre|que) (?P<about>.+))?$"
        ))
    });
    static ASK: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"^(?:(?:por favor|pode|voce pode) )*(?:me (?:lembra|lembre|lembrar|avisa|avise|avisar|acorda|acorde|acordar)|(?:lembra|lembre|avisa|avise|acorda|acorde) me|(?P<noun>(?:(?:cria|crie|coloca|coloque|poe|ponha|bota|marca|marque|programa|programe|faz|faca|adiciona|agenda|ativa|liga|inicia|inicie|comeca|quero) )?(?:um |o |mais um )?{NOUN})|(?:marca|marque|agenda|agende|anota|anote)(?: (?:na|em) (?:minha )?agenda)?)\b"
        ))
    });
    let text = fold(request);
    if LIST.is_match(&text) {
        return Some(ReminderRequest::List);
    }
    if let Some(day) = agenda(&text) {
        return Some(day.map_or(ReminderRequest::List, |day| ReminderRequest::Agenda { day }));
    }
    if CANCEL_ALL.is_match(&text) {
        return Some(ReminderRequest::CancelAll);
    }
    if let Some(found) = CANCEL.captures(&text) {
        let about = found.name("about").map_or("", |about| about.as_str());
        return Some(ReminderRequest::Cancel {
            about: about.to_owned(),
        });
    }
    let words = Words::new(request);
    let asked = ASK.captures(&words.folded)?;
    let is_noun = asked.name("noun").is_some();
    let start = asked.get(0)?.end();
    let Some((when, used)) = when(&words.folded, start) else {
        return is_noun.then_some(ReminderRequest::WithoutTime);
    };
    Some(ReminderRequest::Create {
        what: words.without(start, &used),
        when,
    })
}

fn agenda(text: &str) -> Option<Option<Day>> {
    static AGENDA: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"^(?:(?:e )?(?:o )?que (?:e que )?(?:eu )?(?:tenho|tem)(?: (?:marcado|agendado|pra fazer|para fazer|na (?:minha )?agenda))*|(?:(?:qual (?:e )?|como (?:esta|ta) |me (?:diz|fala|mostra) |mostra |le )?a )?minha agenda|(?:eu )?tenho (?:alguma coisa|algum compromisso|compromissos?|algo)(?: (?:marcad[oa]|agendad[oa]))?)(?: (?:(?:para |pra |de )?(?:(?P<today>hoje)|(?P<after>depois de amanha)|(?P<tomorrow>amanha))|(?:para |pra )?(?:na|no|nesta|neste|nessa|nesse|a|o) (?:proxim[ao] )?(?P<week>segunda|terca|quarta|quinta|sexta|sabado|domingo)(?: feira)?))?$",
        )
    });
    let found = AGENDA.captures(text)?;
    let day = if found.name("today").is_some() {
        Some(Day::Today)
    } else if found.name("tomorrow").is_some() {
        Some(Day::Tomorrow)
    } else if found.name("after").is_some() {
        Some(Day::AfterTomorrow)
    } else {
        found
            .name("week")
            .and_then(|week| weekday(week.as_str()))
            .map(Day::On)
    };
    (day.is_some() || text.contains("agenda")).then_some(day)
}

impl Day {
    pub fn is(self, date: &ZonedDateTime, now: &ZonedDateTime) -> bool {
        let days = match self {
            Self::Next | Self::Today => 0,
            Self::Tomorrow => 1,
            Self::AfterTomorrow => 2,
            Self::On(weekday) => i64::from(now.weekday().until(weekday)),
        };
        now.date()
            .checked_add(days.days())
            .is_ok_and(|day| day == date.date())
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Next | Self::Today => "hoje",
            Self::Tomorrow => "amanhã",
            Self::AfterTomorrow => "depois de amanhã",
            Self::On(Weekday::Monday) => "na segunda-feira",
            Self::On(Weekday::Tuesday) => "na terça-feira",
            Self::On(Weekday::Wednesday) => "na quarta-feira",
            Self::On(Weekday::Thursday) => "na quinta-feira",
            Self::On(Weekday::Friday) => "na sexta-feira",
            Self::On(Weekday::Saturday) => "no sábado",
            Self::On(Weekday::Sunday) => "no domingo",
        }
    }
}

struct Words<'a> {
    original: Vec<&'a str>,
    folded: String,
    starts: Vec<usize>,
}

impl<'a> Words<'a> {
    fn new(text: &'a str) -> Self {
        let mut words = Self {
            original: Vec::new(),
            folded: String::new(),
            starts: Vec::new(),
        };
        for word in text.split_whitespace() {
            let folded = fold(word);
            if folded.is_empty() {
                continue;
            }
            if !words.folded.is_empty() {
                words.folded.push(' ');
            }
            words.original.push(word);
            words.starts.push(words.folded.len());
            words.folded.push_str(&folded);
        }
        words
    }

    fn without(&self, start: usize, used: &[Range<usize>]) -> String {
        const LINKS: &[&str] = &[
            "de", "do", "da", "que", "pra", "para", "sobre", "e", "a", "o", "eu", "por", "favor",
        ];
        let mut left: Vec<&str> = self
            .original
            .iter()
            .zip(&self.starts)
            .filter(|(_, at)| **at >= start && !used.iter().any(|range| range.contains(at)))
            .map(|(word, _)| *word)
            .collect();
        while left
            .first()
            .is_some_and(|word| LINKS.contains(&fold(word).as_str()))
        {
            left.remove(0);
        }
        while left
            .last()
            .is_some_and(|word| LINKS.contains(&fold(word).as_str()))
        {
            left.pop();
        }
        left.join(" ")
            .trim_matches(|c: char| !c.is_alphanumeric() && !matches!(c, '"' | ')' | '('))
            .to_owned()
    }
}

fn number(text: &str) -> Option<u32> {
    match text {
        "uma" => Some(1),
        "duas" => Some(2),
        "catorze" => Some(14),
        _ => match text.strip_suffix(" uma") {
            Some(tens) => percent(&format!("{tens} um")),
            None => match text.strip_suffix(" duas") {
                Some(tens) => percent(&format!("{tens} dois")),
                None => percent(text),
            },
        },
    }
}

fn when(text: &str, start: usize) -> Option<(When, Vec<Range<usize>>)> {
    static HALF_HOUR: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"\b(?:(?:em|daqui a|daqui|dentro de|de|por) )?meia hora\b"));
    static DELAY: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"\b(?:(?:em|daqui a|daqui|dentro de|de|por) )?(?P<n>{NUMBER}) (?P<unit>segundos?|minutos?|horas?|dias?)(?: e (?:(?P<half>meia)|(?P<more>{NUMBER})(?: minutos?)?))?\b"
        ))
    });
    static CLOCK: LazyLock<Regex> = LazyLock::new(|| {
        pattern(&format!(
            r"\b(?:(?:para as|pra as|pras|as|para a|pra a|a|pra|para) (?P<h>\d{{1,2}}h(?P<glued>\d{{2}})?|{NUMBER})(?: horas?| h)?(?:(?: e)? (?:(?P<half>meia)|(?P<m>{NUMBER}))(?: minutos?)?)?|(?:para o |pro |ao |para a |a )?(?P<named>meio dia|meia noite)(?P<noon_half> e meia)?)(?: (?:em ponto|horas?))?(?: (?:da|de) (?P<period>manha|tarde|noite|madrugada))?\b"
        ))
    });
    static DAY: LazyLock<Regex> = LazyLock::new(|| {
        pattern(
            r"\b(?:de |para |pra )?(?:(?P<after>depois de amanha)|(?P<tomorrow>amanha)|(?P<today>hoje)|(?:(?:na|no|nesta|neste|nessa|nesse|esta|este|essa|esse) )(?:proxim[ao] )?(?P<week>segunda|terca|quarta|quinta|sexta|sabado|domingo)(?: feira)?)(?: (?:de|a|da|pela) (?P<period>manha|tarde|noite))?\b",
        )
    });
    let rest = &text[start..];
    let shift = |range: Range<usize>| range.start + start..range.end + start;
    if let Some(found) = HALF_HOUR.find(rest) {
        return Some((
            When::In(Duration::from_secs(1_800)),
            vec![shift(found.range())],
        ));
    }
    if let Some(found) = DELAY.captures(rest)
        && !is_clock(&found, rest)
    {
        let range = found.get(0)?.range();
        return Some((When::In(delay(&found)?), vec![shift(range)]));
    }
    let day = DAY.captures(rest);
    let mut masked = rest.to_owned();
    let mut used = Vec::new();
    if let Some(found) = &day {
        let range = found.get(0)?.range();
        masked.replace_range(range.clone(), &" ".repeat(range.len()));
        used.push(shift(range));
    }
    let clock = CLOCK
        .captures_iter(&masked)
        .find(|found| found.name("named").is_some() || is_time(found))?;
    used.push(shift(clock.get(0)?.range()));
    let period = clock
        .name("period")
        .or_else(|| day.as_ref()?.name("period"))
        .map(|period| period.as_str());
    let (hour, minute) = hour_and_minute(&clock)?;
    let (hour, is_exact) = match (hour, period) {
        (0..=11, Some("tarde" | "noite")) => (hour + 12, true),
        (12, Some("noite" | "madrugada")) => (0, true),
        _ => (
            hour,
            period.is_some() || hour > 12 || hour == 0 || clock.name("named").is_some(),
        ),
    };
    let day = match &day {
        None => Day::Next,
        Some(found) if found.name("after").is_some() => Day::AfterTomorrow,
        Some(found) if found.name("tomorrow").is_some() => Day::Tomorrow,
        Some(found) if found.name("today").is_some() => Day::Today,
        Some(found) => Day::On(weekday(&found["week"])?),
    };
    Some((
        When::At {
            day,
            hour,
            minute,
            is_exact,
        },
        used,
    ))
}

fn is_clock(found: &Captures<'_>, text: &str) -> bool {
    let start = found.get(0).map_or(0, |all| all.start());
    let before = text[..start].trim_end();
    found["unit"].starts_with("hora")
        && [" as", " pras"]
            .iter()
            .any(|end| format!(" {before}").ends_with(end))
}

fn is_time(found: &Captures<'_>) -> bool {
    let text = &found[0];
    let hour = &found["h"];
    let plural = text.starts_with("as ")
        || text.starts_with("pras ")
        || text.starts_with("para as ")
        || text.starts_with("pra as ");
    plural || hour == "uma" || hour.contains('h') || text.contains(" hora")
}

fn delay(found: &Captures<'_>) -> Option<Duration> {
    let count = u64::from(number(&found["n"])?);
    let unit = match &found["unit"] {
        unit if unit.starts_with("segundo") => 1,
        unit if unit.starts_with("minuto") => 60,
        unit if unit.starts_with("hora") => 3_600,
        _ => 86_400,
    };
    let more = match found.name("more") {
        Some(more) if unit == 3_600 => u64::from(number(more.as_str())?) * 60,
        Some(more) if unit == 60 => u64::from(number(more.as_str())?),
        _ if found.name("half").is_some() => unit / 2,
        _ => 0,
    };
    let seconds = count.checked_mul(unit)? + more;
    (1..=MAX_DAYS * 86_400)
        .contains(&seconds)
        .then(|| Duration::from_secs(seconds))
}

fn hour_and_minute(found: &Captures<'_>) -> Option<(i8, i8)> {
    if let Some(named) = found.name("named") {
        let hour = if named.as_str() == "meio dia" { 12 } else { 0 };
        let minute = if found.name("noon_half").is_some() {
            30
        } else {
            0
        };
        return Some((hour, minute));
    }
    let hour = found["h"].split('h').next().and_then(number)?;
    let minute = match (found.name("glued"), found.name("half"), found.name("m")) {
        (Some(glued), _, _) => number(glued.as_str())?,
        (_, Some(_), _) => 30,
        (_, _, Some(minute)) => number(minute.as_str())?,
        _ => 0,
    };
    let hour = if hour == 24 { 0 } else { hour };
    (hour < 24 && minute < 60).then_some((i8::try_from(hour).ok()?, i8::try_from(minute).ok()?))
}

fn weekday(name: &str) -> Option<Weekday> {
    Some(match name {
        "segunda" => Weekday::Monday,
        "terca" => Weekday::Tuesday,
        "quarta" => Weekday::Wednesday,
        "quinta" => Weekday::Thursday,
        "sexta" => Weekday::Friday,
        "sabado" => Weekday::Saturday,
        "domingo" => Weekday::Sunday,
        _ => return None,
    })
}

impl When {
    pub fn resolve(self, now: &ZonedDateTime) -> Option<ZonedDateTime> {
        let (day, hour, minute, is_exact) = match self {
            Self::In(delay) => return now.checked_add(delay).ok(),
            Self::At {
                day,
                hour,
                minute,
                is_exact,
            } => (day, hour, minute, is_exact),
        };
        let at = |days: i64, hour: i8| {
            now.date()
                .checked_add(days.days())
                .ok()?
                .at(hour, minute, 0, 0)
                .to_zoned_datetime(now.time_zone().clone())
                .ok()
        };
        let afternoon = if is_exact || hour >= 12 {
            hour
        } else {
            hour + 12
        };
        let sensible = if hour < 6 { afternoon } else { hour };
        match day {
            Day::Next => [(0, hour), (0, afternoon), (1, hour)]
                .into_iter()
                .filter_map(|(days, hour)| at(days, hour))
                .find(|time| time > now),
            Day::Today => [hour, afternoon]
                .into_iter()
                .filter_map(|hour| at(0, hour))
                .find(|time| time > now),
            Day::Tomorrow => at(1, sensible),
            Day::AfterTomorrow => at(2, sensible),
            Day::On(weekday) => {
                let days = i64::from(now.weekday().until(weekday));
                [days, days + 7]
                    .into_iter()
                    .filter_map(|days| at(days, sensible))
                    .find(|time| time > now)
            }
        }
    }
}

pub fn describe(due: &ZonedDateTime, now: &ZonedDateTime) -> String {
    let days = now
        .date()
        .until(due.date())
        .map(|span| span.get_days())
        .unwrap_or_default();
    let time = format!("{:02}:{:02}", due.hour(), due.minute());
    match days {
        0 => format!("às {time}"),
        1 => format!("amanhã às {time}"),
        2..=6 => {
            format!("{} às {time}", Day::On(due.weekday()).name())
        }
        _ => format!("no dia {:02}/{:02} às {time}", due.day(), due.month()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: &str = "2026-12-23T14:20:00[America/Sao_Paulo]";

    fn created(request: &str) -> (String, String) {
        let now: ZonedDateTime = NOW.parse().unwrap();
        match recognize(request) {
            Some(ReminderRequest::Create { what, when }) => {
                let due = when.resolve(&now).unwrap();
                (what, due.strftime("%d %H:%M").to_string())
            }
            other => panic!("{request}: {other:?}"),
        }
    }

    #[test]
    fn reminders_are_understood() {
        for (request, what, due) in [
            (
                "Me lembra de beber água em 10 minutos.",
                "beber água",
                "23 14:30",
            ),
            (
                "Me lembra daqui a duas horas de ligar para o João",
                "ligar para o João",
                "23 16:20",
            ),
            ("Me avisa em uma hora e meia", "", "23 15:50"),
            (
                "Me lembra em meia hora de tirar o bolo do forno",
                "tirar o bolo do forno",
                "23 14:50",
            ),
            ("Me lembra da reunião às 15:30.", "reunião", "23 15:30"),
            (
                "Me lembre que tenho dentista amanhã às nove",
                "tenho dentista",
                "24 09:00",
            ),
            (
                "Me lembra amanhã às 3 de pagar a conta",
                "pagar a conta",
                "24 15:00",
            ),
            (
                "Me lembra às oito e meia da noite de ver o jogo",
                "ver o jogo",
                "23 20:30",
            ),
            ("Me lembra de almoçar ao meio-dia", "almoçar", "24 12:00"),
            (
                "Me lembra na sexta às 10 de enviar o relatório",
                "enviar o relatório",
                "25 10:00",
            ),
            ("Me acorda às 7 da manhã", "", "24 07:00"),
            ("Coloca um alarme para as 18h30", "", "23 18:30"),
            ("Coloca um timer de 5 minutos", "", "23 14:25"),
            ("Timer de vinte e cinco minutos", "", "23 14:45"),
            (
                "Cria um lembrete para as 16 horas de buscar a Ana",
                "buscar a Ana",
                "23 16:00",
            ),
            ("Me lembra às 3 de sair", "sair", "23 15:00"),
            (
                "Marca uma reunião com o João na sexta às 15h",
                "uma reunião com o João",
                "25 15:00",
            ),
            ("Agenda dentista amanhã às nove", "dentista", "24 09:00"),
            ("Me lembra às 2 de sair", "sair", "24 02:00"),
        ] {
            assert_eq!(
                created(request),
                (what.to_owned(), due.to_owned()),
                "{request}"
            );
        }
    }

    #[test]
    fn the_agenda_is_asked_by_day() {
        for (request, day) in [
            ("O que eu tenho amanhã?", Day::Tomorrow),
            ("o que tenho marcado para hoje", Day::Today),
            (
                "Tenho algum compromisso na sexta?",
                Day::On(Weekday::Friday),
            ),
            ("Como está a minha agenda de amanhã?", Day::Tomorrow),
        ] {
            assert_eq!(
                recognize(request),
                Some(ReminderRequest::Agenda { day }),
                "{request}"
            );
        }
        assert_eq!(
            recognize("Qual é a minha agenda?"),
            Some(ReminderRequest::List)
        );
        for request in [
            "o que eu tenho?",
            "o que tem no disco",
            "marca esse arquivo",
        ] {
            assert_eq!(recognize(request), None, "{request}");
        }
    }

    #[test]
    fn existing_reminders_are_managed() {
        for request in ["Quais são os meus lembretes?", "Tenho algum lembrete?"] {
            assert_eq!(recognize(request), Some(ReminderRequest::List), "{request}");
        }
        for (request, about) in [
            ("Cancela o timer", ""),
            ("Cancela o lembrete da reunião", "reuniao"),
        ] {
            let about = about.to_owned();
            assert_eq!(recognize(request), Some(ReminderRequest::Cancel { about }));
        }
        assert_eq!(
            recognize("Apaga todos os lembretes"),
            Some(ReminderRequest::CancelAll)
        );
        assert_eq!(
            recognize("Cria um lembrete de comprar pão"),
            Some(ReminderRequest::WithoutTime)
        );
    }

    #[test]
    fn other_requests_are_left_alone() {
        for request in [
            "Lembra que a reunião é às 15 horas",
            "Me lembra o que eu falei sobre o contrato",
            "Me avisa quando terminar",
            "Que horas são?",
            "Aumenta o volume em 10",
        ] {
            assert_eq!(recognize(request), None, "{request}");
        }
    }

    #[test]
    fn a_past_time_today_is_refused() {
        let now: ZonedDateTime = NOW.parse().unwrap();
        let Some(ReminderRequest::Create { when, .. }) =
            recognize("Me lembra hoje às 13 horas de sair")
        else {
            panic!("not understood");
        };
        assert_eq!(when.resolve(&now), None);
    }

    #[test]
    fn times_are_described() {
        let now: ZonedDateTime = NOW.parse().unwrap();
        for (days, expected) in [
            (0, "às 14:20"),
            (1, "amanhã às 14:20"),
            (2, "na sexta-feira às 14:20"),
            (9, "no dia 01/01 às 14:20"),
        ] {
            let due = now.checked_add(i64::from(days).days()).unwrap();
            assert_eq!(describe(&due, &now), expected);
        }
    }
}
