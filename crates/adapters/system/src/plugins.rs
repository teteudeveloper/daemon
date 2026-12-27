use std::{collections::BTreeMap, fs, path::Path, time::Duration};

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tracing::warn;

use crate::{Sandbox, invalid, parse, texts};

const LIMIT: Duration = Duration::from_secs(120);
const MAX_ARGUMENT: usize = 300;

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    description: String,
    command: Vec<String>,
    #[serde(default)]
    parameters: BTreeMap<String, String>,
    #[serde(default = "yes")]
    confirm: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone)]
pub struct Plugin {
    name: String,
    manifest: Manifest,
    sandbox: Sandbox,
}

impl Plugin {
    pub fn load_all(directory: &Path, sandbox: &Sandbox) -> Vec<Self> {
        let Ok(files) = fs::read_dir(directory) else {
            return Vec::new();
        };
        let mut plugins: Vec<Self> = files
            .flatten()
            .map(|file| file.path())
            .filter(|path| path.extension().is_some_and(|kind| kind == "toml"))
            .filter_map(|path| match Self::load(&path, sandbox) {
                Ok(plugin) => Some(plugin),
                Err(reason) => {
                    warn!(file = %path.display(), reason, "a plugin was ignored");
                    None
                }
            })
            .collect();
        plugins.sort_by(|one, other| one.name.cmp(&other.name));
        plugins
    }

    fn load(path: &Path, sandbox: &Sandbox) -> Result<Self, String> {
        let text = fs::read_to_string(path).map_err(|error| error.to_string())?;
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        Self::parse(&stem, &text, sandbox)
    }

    fn parse(name: &str, text: &str, sandbox: &Sandbox) -> Result<Self, String> {
        let manifest: Manifest = toml::from_str(text).map_err(|error| error.to_string())?;
        let is_simple = |text: &str| {
            !text.is_empty() && text.chars().all(|c| c.is_ascii_lowercase() || c == '_')
        };
        if !is_simple(name) || !manifest.parameters.keys().all(|key| is_simple(key)) {
            return Err("names may only have a to z and _".to_owned());
        }
        if manifest
            .command
            .first()
            .is_none_or(|program| program.is_empty() || program.contains('{'))
        {
            return Err("command needs a fixed program".to_owned());
        }
        Ok(Self {
            name: format!("plugin_{name}"),
            manifest,
            sandbox: sandbox.clone(),
        })
    }

    fn arguments(&self, values: &BTreeMap<String, String>) -> Vec<String> {
        self.manifest.command[1..]
            .iter()
            .map(|part| {
                part.strip_prefix('{')
                    .and_then(|part| part.strip_suffix('}'))
                    .and_then(|name| values.get(name))
                    .unwrap_or(part)
                    .clone()
            })
            .collect()
    }
}

#[async_trait]
impl Tool for Plugin {
    fn spec(&self) -> ToolSpec {
        let fields: Vec<(&str, &str)> = self
            .manifest
            .parameters
            .iter()
            .map(|(name, description)| (name.as_str(), description.as_str()))
            .collect();
        ToolSpec {
            name: self.name.clone(),
            description: self.manifest.description.clone(),
            parameters: texts(&fields),
        }
    }

    fn assess(&self, args: &Value) -> Risk {
        let Ok(values) = parse::<BTreeMap<String, String>>(args) else {
            return invalid();
        };
        let is_fine = |value: &String| {
            !value.starts_with('-')
                && value.chars().count() <= MAX_ARGUMENT
                && !value.contains(char::is_control)
        };
        if !values.keys().eq(self.manifest.parameters.keys()) || !values.values().all(is_fine) {
            return invalid();
        }
        if self.manifest.confirm {
            Risk::Confirm {
                reason: "é um plugin".to_owned(),
            }
        } else {
            Risk::Safe
        }
    }

    fn describe(&self, args: &Value) -> String {
        let name = self.name.trim_start_matches("plugin_").replace('_', " ");
        let values: Vec<&str> = args
            .as_object()
            .into_iter()
            .flat_map(|args| args.values())
            .filter_map(Value::as_str)
            .collect();
        if values.is_empty() {
            format!("Vou usar o plugin {name}.")
        } else {
            format!("Vou usar o plugin {name} com {}.", values.join(", "))
        }
    }

    fn time_limit(&self) -> Duration {
        LIMIT
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let values = parse(&action.into_args_for(&self.name)?)?;
        let program = &self.manifest.command[0];
        let result = self.sandbox.run(program, &self.arguments(&values)).await?;
        let output = result["output"].as_str().unwrap_or_default();
        let summary = output.lines().next().unwrap_or("Pronto.");
        Ok(ToolOutcome::Verified {
            data: json!({ "summary": summary, "output": output }),
        })
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::Arc};

    use super::*;
    use crate::{
        runner::fake::FakeRunner,
        testing::{run, summary},
    };

    fn sandbox(runner: Arc<FakeRunner>) -> Sandbox {
        Sandbox {
            runner,
            home: PathBuf::from("/home/ana"),
            protected: Vec::new(),
        }
    }

    const LIGHT: &str = r#"
        description = "Turns the lights on or off"
        command = ["/usr/bin/light", "--room", "{room}"]
        confirm = false
        [parameters]
        room = "Name of the room"
    "#;

    #[tokio::test]
    async fn a_plugin_runs_with_what_was_asked() {
        let runner = Arc::new(FakeRunner::new(|_| Ok("Luz acesa.\n".to_owned())));
        let plugin = Plugin::parse("luz", LIGHT, &sandbox(runner.clone())).unwrap();
        assert_eq!(plugin.spec().name, "plugin_luz");
        let outcome = run(&plugin, json!({ "room": "sala; rm x" })).await.unwrap();
        assert_eq!(summary(&outcome), "Luz acesa.");
        let calls = runner.calls.lock().unwrap();
        assert!(
            calls[0].ends_with("-- /usr/bin/light --room sala; rm x"),
            "{calls:?}"
        );
    }

    #[test]
    fn confirmation_is_the_default_and_strange_values_are_refused() {
        let runner = Arc::new(FakeRunner::new(|_| Ok(String::new())));
        let text = LIGHT.replace("confirm = false", "");
        let plugin = Plugin::parse("luz", &text, &sandbox(runner.clone())).unwrap();
        let risk = |args: Value| plugin.assess(&args);
        assert!(matches!(
            risk(json!({ "room": "sala" })),
            Risk::Confirm { .. }
        ));
        for args in [
            json!({}),
            json!({ "room": "--all" }),
            json!({ "other": "x" }),
        ] {
            assert!(matches!(risk(args), Risk::Forbidden { .. }));
        }
        for (name, text) in [
            ("Luz!", LIGHT),
            ("luz", "description = \"x\"\ncommand = []"),
            ("luz", "description = \"x\"\ncommand = [\"{a}\"]"),
        ] {
            assert!(Plugin::parse(name, text, &sandbox(runner.clone())).is_err());
        }
    }
}
