use std::{
    fmt::Display,
    ops::RangeInclusive,
    path::{Component, Path},
};

use daemon_domain::{approval::ConfirmationRules, language::Language, text::fold};
use url::{Host, Url};

use crate::{
    Config, Problem,
    schema::{POCKET, is_supertonic},
};

const MAX_TOOL_CALLS: u64 = 6;
const MAX_STEPS: usize = 10;
const CORNERS: [&str; 4] = ["top-left", "top-right", "bottom-left", "bottom-right"];

pub(crate) fn check(config: &Config) -> Vec<Problem> {
    let mut problems = Problems::default();
    check_assistant(config, &mut problems);
    check_wake(config, &mut problems);
    check_stt(config, &mut problems);
    check_tts(config, &mut problems);
    check_llm(config, &mut problems);
    problems.range("remote.port", config.remote.port, 1_024..=65_535);
    check_security(config, &mut problems);
    if !CORNERS.contains(&config.indicator.corner.as_str()) {
        problems.add(
            "indicator.corner",
            format!("deve ser um destes: {}", CORNERS.join(", ")),
        );
    }
    problems.range(
        "memory.conversation_idle_minutes",
        config.memory.conversation_idle_minutes,
        1..=1440,
    );
    for (name, steps) in &config.routines {
        if fold(name).is_empty() || !(1..=MAX_STEPS).contains(&steps.len()) {
            problems.add(
                format!("routines.{name}"),
                format!("precisa de um nome e de 1 a {MAX_STEPS} pedidos"),
            );
        }
    }
    problems.0
}

#[derive(Default)]
struct Problems(Vec<Problem>);

impl Problems {
    fn add(&mut self, field: impl Into<String>, message: impl Into<String>) {
        self.0.push(Problem::new(field, message));
    }

    fn range<T: PartialOrd + Display>(&mut self, field: &str, value: T, range: RangeInclusive<T>) {
        if !range.contains(&value) {
            let (min, max) = (range.start(), range.end());
            self.add(
                field,
                format!("deve ficar entre {min} e {max}, mas é {value}"),
            );
        }
    }
}

fn check_assistant(config: &Config, problems: &mut Problems) {
    let assistant = &config.assistant;
    if !is_speakable_name(&assistant.name) {
        problems.add("assistant.name", NAME_RULE);
    }
    if !assistant
        .aliases
        .iter()
        .all(|alias| is_speakable_name(alias))
    {
        problems.add("assistant.aliases", format!("cada variação {NAME_RULE}"));
    }
    if !assistant
        .address_user_as
        .chars()
        .all(|c| c.is_alphabetic() || matches!(c, ' ' | '-' | '.' | '\''))
    {
        problems.add("assistant.address_user_as", "só pode ter letras e espaços");
    }
    let language = Language::from_tag(&assistant.default_language);
    if !config
        .tts
        .voices
        .keys()
        .any(|tag| language.has_voice() && Language::from_tag(tag) == language)
    {
        problems.add(
            "assistant.default_language",
            format!("não há voz para \"{}\"", assistant.default_language),
        );
    }
    problems.range(
        "assistant.answer_after_seconds",
        assistant.answer_after_seconds,
        0.5..=10.0,
    );
    problems.range(
        "assistant.follow_up_seconds",
        assistant.follow_up_seconds,
        1..=60,
    );
}

const NAME_RULE: &str = "deve ter ao menos duas letras e só letras, espaços ou hífens";

fn is_speakable_name(name: &str) -> bool {
    name.chars().filter(|c| c.is_alphabetic()).count() >= 2
        && name
            .chars()
            .all(|c| c.is_alphabetic() || matches!(c, ' ' | '-'))
}

fn check_wake(config: &Config, problems: &mut Problems) {
    let threshold = config.wake.similarity_threshold;
    if !(0.0..=1.0).contains(&threshold) || threshold == 0.0 {
        problems.add(
            "wake.similarity_threshold",
            format!("deve ser maior que 0 e no máximo 1, mas é {threshold}"),
        );
    }
    problems.range(
        "wake.max_word_position",
        config.wake.max_word_position,
        1..=10,
    );
}

fn check_stt(config: &Config, problems: &mut Problems) {
    for (field, model) in [
        ("stt.wake_model", &config.stt.wake_model),
        ("stt.main_model", &config.stt.main_model),
    ] {
        let valid = !model.is_empty()
            && !model.starts_with('.')
            && model
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
        if !valid {
            problems.add(field, format!("\"{model}\" não é um nome de modelo válido"));
        } else if model.split(['.', '-']).any(|part| part == "en") {
            problems.add(
                field,
                format!("\"{model}\" só entende inglês; use um modelo multilíngue"),
            );
        }
    }
}

fn check_tts(config: &Config, problems: &mut Problems) {
    problems.range("tts.speed", config.tts.speed, 0.5..=2.0);
    problems.range("tts.pitch", config.tts.pitch, 0.8..=1.3);
    problems.range("tts.steps", config.tts.steps, 2..=30);
    for (tag, voice) in &config.tts.voices {
        let field = format!("tts.voices.{tag}");
        let prefixes: &[char] = match Language::from_tag(tag) {
            Language::Portuguese => &['p'],
            Language::English => &['a', 'b'],
            Language::Spanish => &['e'],
            Language::Italian => &['i'],
            Language::Other(_) => {
                problems.add(field, "idioma sem suporte; use pt-BR, en, es ou it");
                continue;
            }
        };
        let well_formed = voice.split('+').all(|part| {
            part.split_once('_').is_some_and(|(prefix, name)| {
                prefix.len() == 2
                    && prefix.ends_with(['m', 'f'])
                    && !name.is_empty()
                    && name.chars().all(|c| c.is_ascii_alphanumeric())
            })
        });
        let is_pocket = voice == POCKET && Language::from_tag(tag) == Language::Portuguese;
        let is_known =
            is_pocket || is_supertonic(voice) || (well_formed && voice.starts_with(prefixes));
        if !is_known {
            problems.add(field, format!("\"{voice}\" não é uma voz desse idioma"));
        }
    }
}

fn check_llm(config: &Config, problems: &mut Problems) {
    if let Err(message) = check_local_endpoint(&config.llm.endpoint) {
        problems.add("llm.endpoint", message);
    }
    if config.llm.model.trim().is_empty() {
        problems.add("llm.model", "não pode ficar vazio");
    }
    problems.range(
        "llm.max_tool_calls",
        config.llm.max_tool_calls,
        1..=MAX_TOOL_CALLS,
    );
}

fn check_local_endpoint(endpoint: &str) -> Result<(), String> {
    let url =
        Url::parse(endpoint).map_err(|_| format!("\"{endpoint}\" não é um endereço válido"))?;
    if url.scheme() != "http" {
        return Err("deve começar com http://".to_owned());
    }
    let local = match url.host() {
        Some(Host::Domain(domain)) => domain == "localhost",
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if local {
        Ok(())
    } else {
        Err("deve apontar para este computador, como http://127.0.0.1:11434".to_owned())
    }
}

fn check_security(config: &Config, problems: &mut Problems) {
    let security = &config.security;
    problems.range(
        "security.confirmation_seconds",
        security.confirmation_seconds,
        1..=60,
    );
    if let Err(error) = ConfirmationRules::new(&security.confirmation_words) {
        problems.add("security.confirmation_words", error.to_string());
    }
    if security.allowed_entries().is_empty() {
        problems.add("security.allowed_directories", "informe ao menos uma pasta");
    }
    for (field, entries) in [
        ("security.allowed_directories", security.allowed_entries()),
        ("security.excluded_directories", security.excluded_entries()),
    ] {
        for entry in entries.iter().filter(|entry| !is_absolute_entry(entry)) {
            problems.add(
                field,
                format!("\"{entry}\" deve começar com / ou ~/ e não pode conter \"..\""),
            );
        }
    }
}

fn is_absolute_entry(entry: &str) -> bool {
    let anchored = entry == "~" || entry.starts_with("~/") || entry.starts_with('/');
    anchored
        && !Path::new(entry)
            .components()
            .any(|part| part == Component::ParentDir)
}
