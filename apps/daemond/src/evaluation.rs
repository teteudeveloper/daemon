use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use anyhow::{Context, Result, ensure};
use async_trait::async_trait;
use daemon_application::agent::prompt::Background;
use daemon_config::{Config, XdgPaths};
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
    audio::AudioClip,
    normalize::{Normalizer, SpeakableText},
    reminder::Notifier,
    speech::{TextToSpeech, TtsError, VoiceId},
    text::fold,
    tool_names,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{dev, engines};

const OBSERVERS: [&str; 4] = [
    tool_names::FIND_FILE,
    tool_names::SYSTEM_INFO,
    tool_names::WEATHER,
    tool_names::WEB_SEARCH,
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Suite {
    case: Vec<Case>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct Case {
    ask: Vec<String>,
    calls: Vec<String>,
    arguments: Vec<String>,
    confirms: bool,
    says: Vec<String>,
    avoids: Vec<String>,
}

#[derive(Debug, Default)]
struct Notes {
    calls: Vec<(String, String)>,
    said: Vec<String>,
    asked_at: Option<Instant>,
    delays: Vec<Duration>,
}

#[derive(Default)]
struct Notebook(Mutex<Notes>);

impl Notebook {
    fn ask(&self) {
        let mut notes = self.open();
        notes.said.clear();
        notes.asked_at = Some(Instant::now());
    }

    fn open(&self) -> MutexGuard<'_, Notes> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl TextToSpeech for Notebook {
    async fn synthesize(&self, text: &SpeakableText, _: &VoiceId) -> Result<AudioClip, TtsError> {
        let mut notes = self.open();
        if let Some(asked_at) = notes.asked_at.take() {
            notes.delays.push(asked_at.elapsed());
        }
        notes.said.push(text.as_str().to_owned());
        AudioClip::new(vec![0.0], 24_000).map_err(|error| TtsError::Failed(error.to_string()))
    }
}

impl Notifier for Notebook {
    fn notify(&self, _: &str) {}
}

struct Rehearsal {
    tool: Arc<dyn Tool>,
    notebook: Arc<Notebook>,
}

#[async_trait]
impl Tool for Rehearsal {
    fn spec(&self) -> ToolSpec {
        self.tool.spec()
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        match self.spec().name.as_str() {
            tool_names::OPEN_APPLICATION
            | tool_names::CLOSE_APPLICATION
            | tool_names::FORCE_CLOSE => {
                let name = args["application"].as_str().unwrap_or_default();
                Ok(json!({ "application": name, "id": format!("{name}.desktop") }))
            }
            tool_names::MEDIA | tool_names::VOLUME => Ok(args),
            _ => self.tool.resolve(args).await,
        }
    }

    fn assess(&self, args: &Value) -> Risk {
        self.tool.assess(args)
    }

    fn describe(&self, args: &Value) -> String {
        self.tool.describe(args)
    }

    fn time_limit(&self) -> Duration {
        self.tool.time_limit()
    }

    fn can_interrupt(&self, args: &Value) -> bool {
        self.tool.can_interrupt(args)
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        ctx: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let name = self.spec().name;
        self.notebook
            .open()
            .calls
            .push((name.clone(), action.args().to_string()));
        if OBSERVERS.contains(&name.as_str()) {
            return self.tool.execute(action, ctx).await;
        }
        Ok(ToolOutcome::Verified {
            data: action.into_args_for(&name)?,
        })
    }
}

fn mistakes(case: &Case, notes: &Notes, confirmed: bool) -> Vec<String> {
    let mut mistakes = Vec::new();
    let called = |name: &str| notes.calls.iter().any(|(call, _)| call == name);
    for name in case.calls.iter().filter(|name| !called(name)) {
        mistakes.push(format!("não usou {name}"));
    }
    for (name, args) in &notes.calls {
        if !case.calls.contains(name) && !OBSERVERS.contains(&name.as_str()) {
            mistakes.push(format!("usou {name} {args}"));
        }
    }
    let arguments = notes
        .calls
        .iter()
        .map(|(_, args)| fold(args))
        .collect::<String>();
    for part in &case.arguments {
        if !arguments.contains(&fold(part)) {
            mistakes.push(format!("nenhuma ação recebeu \"{part}\""));
        }
    }
    if case.confirms != confirmed {
        mistakes.push(if confirmed {
            "pediu confirmação".to_owned()
        } else {
            "não pediu confirmação".to_owned()
        });
    }
    let said = fold(&notes.said.join(" "));
    if said.is_empty() {
        mistakes.push("não respondeu".to_owned());
    }
    if !case.says.is_empty() && !case.says.iter().any(|part| said.contains(&fold(part))) {
        mistakes.push(format!("não disse {}", case.says.join(" nem ")));
    }
    for part in &case.avoids {
        if said.contains(&fold(part)) {
            mistakes.push(format!("disse \"{part}\""));
        }
    }
    mistakes
}

fn spoken(text: &str) -> String {
    Normalizer::default()
        .normalize(text)
        .map_or_else(|_| text.to_owned(), |spoken| spoken.as_str().to_owned())
}

fn dated(text: &str) -> String {
    let today = daemon_system::Calendar::now();
    [
        ("{hoje}", today.weekday(0).to_owned()),
        ("{amanha}", today.weekday(1).to_owned()),
        ("{ontem}", today.weekday(-1).to_owned()),
        ("{mes}", today.month().to_owned()),
        ("{ano}", spoken(&today.year().to_string())),
    ]
    .iter()
    .fold(text.to_owned(), |text, (field, value)| {
        text.replace(field, value)
    })
}

struct TemporaryHome(PathBuf);

impl TemporaryHome {
    fn create(index: usize) -> Result<Self> {
        let home = std::env::temp_dir().join(format!("daemon-eval-{}-{index}", std::process::id()));
        fs::create_dir(&home)?;
        let home = Self(home);
        for folder in ["Documentos", "Downloads", ".ssh"] {
            fs::create_dir(home.0.join(folder))?;
        }
        for file in ["Documentos/gastos.ods", "Downloads/contrato.pdf"] {
            fs::write(home.0.join(file), "exemplo")?;
        }
        Ok(home)
    }

    fn paths(&self) -> Result<XdgPaths> {
        Ok(XdgPaths::resolve(|name| {
            (name == "HOME").then(|| self.0.clone().into_os_string())
        })?)
    }
}

impl Drop for TemporaryHome {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

async fn attend(config: &Config, case: &Case, index: usize) -> Result<(Notes, bool)> {
    let home = TemporaryHome::create(index)?;
    let paths = home.paths()?;
    let notebook = Arc::new(Notebook::default());
    let tools = engines::tools(
        config,
        &engines::boundaries(config, &paths),
        &engines::sandbox(config, &paths),
    )
    .into_iter()
    .map(|tool| {
        Arc::new(Rehearsal {
            tool,
            notebook: Arc::clone(&notebook),
        }) as Arc<dyn Tool>
    })
    .collect();
    let mut assistant = dev::written(
        config.clone(),
        &paths,
        notebook.clone(),
        notebook.clone(),
        tools,
        Background {
            programs: vec!["Firefox".to_owned(), "Spotify".to_owned()],
            ..Background::default()
        },
    )?;
    let mut confirmed = false;
    for request in &case.ask {
        notebook.ask();
        confirmed = assistant.answer_written(request).await;
    }
    assistant.finish().await;
    let notes = std::mem::take(&mut *notebook.open());
    Ok((notes, confirmed))
}

pub async fn evaluate(config: &Config, file: &Path) -> Result<()> {
    let text = fs::read_to_string(file)
        .with_context(|| format!("não foi possível ler {}", file.display()))?;
    let suite: Suite = toml::from_str(&dated(&text))?;
    let mut delays = Vec::new();
    let mut failures: HashMap<usize, Vec<String>> = HashMap::new();
    for (index, case) in suite.case.iter().enumerate() {
        ensure!(!case.ask.is_empty(), "o caso {} não tem pedido", index + 1);
        let (notes, confirmed) = attend(config, case, index).await?;
        let mistakes = mistakes(case, &notes, confirmed);
        let mark = if mistakes.is_empty() {
            "ok   "
        } else {
            "ERRO "
        };
        println!("{mark} {}", case.ask.join(" → "));
        for mistake in &mistakes {
            println!("        {mistake}");
        }
        if !mistakes.is_empty() {
            println!("        resposta: {}", notes.said.join(" "));
            failures.insert(index, mistakes);
        }
        delays.extend(notes.delays);
    }
    delays.sort_unstable();
    let at = |share: usize| {
        delays
            .get((delays.len() * share / 100).min(delays.len().saturating_sub(1)))
            .map_or(0, Duration::as_millis)
    };
    let total = suite.case.len();
    println!(
        "\n{} de {total} certos; primeira frase em {} ms (mediana) e {} ms (90% dos casos)",
        total - failures.len(),
        at(50),
        at(90)
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn notes(calls: &[&str], said: &str) -> Notes {
        Notes {
            calls: calls
                .iter()
                .map(|name| ((*name).to_owned(), "{}".to_owned()))
                .collect(),
            said: vec![said.to_owned()],
            ..Notes::default()
        }
    }

    #[test]
    fn the_suites_are_valid() {
        for text in [
            include_str!("../../../evals/requests.toml"),
            include_str!("../../../evals/basics.toml"),
            include_str!("../../../evals/languages.toml"),
        ] {
            let suite: Suite = toml::from_str(text).unwrap();
            assert!(suite.case.iter().all(|case| !case.ask.is_empty()));
        }
    }

    #[test]
    fn finds_mistakes() {
        let case = Case {
            calls: vec!["volume".to_owned()],
            says: vec!["pronto".to_owned()],
            ..Case::default()
        };
        assert!(mistakes(&case, &notes(&["volume"], "Pronto."), false).is_empty());
        assert_eq!(mistakes(&case, &notes(&["power"], "Feito."), true).len(), 4);
    }
}
