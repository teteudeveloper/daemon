use std::{
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::LazyLock,
};

use jiff::ZonedDateTime;
use regex::Regex;
use serde::Serialize;
use serde_json::Value;

/// Past this size, the record is set aside and a new one is started.
const MAX_SIZE: u64 = 5 * 1024 * 1024;

/// A record of every action, one JSON object per line.
///
/// Only the user can read it, and nothing that looks like a secret is written.
#[derive(Debug, Clone)]
pub struct AuditLog {
    path: PathBuf,
}

/// How far an action got.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// Needed no confirmation, and is about to run.
    Allowed,
    /// The user confirmed it, and it is about to run.
    Confirmed,
    Cancelled,
    Expired,
    Forbidden,
    /// Ran, and its effect was observed.
    Verified,
    /// Ran, but its effect could not be observed.
    Unverified,
    Failed,
}

#[derive(Debug, Clone)]
pub struct AuditEntry<'a> {
    /// The same number appears before and after the execution. A forbidden
    /// request never becomes an action, and has none.
    pub action: Option<u64>,
    pub tool: &'a str,
    pub args: &'a Value,
    pub stage: Stage,
    pub detail: Option<&'a str>,
}

#[derive(Debug, thiserror::Error)]
#[error("não foi possível registrar em {}: {source}", path.display())]
pub struct AuditError {
    path: PathBuf,
    source: io::Error,
}

#[derive(Serialize)]
struct Line<'a> {
    at: String,
    /// Tells apart the actions of different runs, which restart the count.
    process: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    action: Option<u64>,
    tool: &'a str,
    args: Value,
    stage: Stage,
    #[serde(skip_serializing_if = "Option::is_none")]
    detail: Option<String>,
}

impl AuditLog {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }

    pub fn record(&self, entry: &AuditEntry<'_>) -> Result<(), AuditError> {
        self.append(entry).map_err(|source| AuditError {
            path: self.path.clone(),
            source,
        })
    }

    fn append(&self, entry: &AuditEntry<'_>) -> io::Result<()> {
        let line = Line {
            at: ZonedDateTime::now()
                .strftime("%Y-%m-%dT%H:%M:%S%:z")
                .to_string(),
            process: std::process::id(),
            action: entry.action,
            tool: entry.tool,
            args: without_secrets(entry.args),
            stage: entry.stage,
            detail: entry.detail.map(mask),
        };
        let mut text = serde_json::to_vec(&line)?;
        text.push(b'\n');
        let mut file = self.open()?;
        // A single write, so that a crash cannot mix two lines.
        file.write_all(&text)?;
        file.sync_data()
    }

    fn open(&self) -> io::Result<File> {
        if let Some(directory) = self.path.parent() {
            fs::DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(directory)?;
        }
        if fs::metadata(&self.path).is_ok_and(|data| data.len() > MAX_SIZE) {
            fs::rename(&self.path, previous(&self.path))?;
        }
        OpenOptions::new()
            .append(true)
            .create(true)
            .mode(0o600)
            .open(&self.path)
    }
}

fn previous(path: &Path) -> PathBuf {
    path.with_extension("old.jsonl")
}

fn without_secrets(value: &Value) -> Value {
    match value {
        Value::String(text) => Value::String(mask(text)),
        Value::Array(items) => items.iter().map(without_secrets).collect(),
        Value::Object(fields) => fields
            .iter()
            .map(|(name, value)| (name.clone(), without_secrets(value)))
            .collect(),
        other => other.clone(),
    }
}

/// Hides passwords, tokens and keys. It prefers hiding too much.
fn mask(text: &str) -> String {
    /// Invariant: the pattern is a literal exercised by the tests below.
    #[expect(clippy::expect_used)]
    static SECRET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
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
        .expect("fixed pattern must be valid")
    });
    SECRET.replace_all(text, "[oculto]").into_owned()
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use serde_json::json;

    use super::*;

    #[test]
    fn actions_are_recorded_privately_and_without_secrets() {
        let directory = std::env::temp_dir().join(format!("daemon-audit-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        let log = AuditLog::new(directory.join("state/audit.jsonl"));
        let args = json!({ "name": "senha: 1234", "list": ["ghp_abcdefghijkl"], "percent": 5 });
        for stage in [Stage::Confirmed, Stage::Verified] {
            log.record(&AuditEntry {
                action: Some(7),
                tool: "volume",
                args: &args,
                stage,
                detail: None,
            })
            .unwrap();
        }
        let text = fs::read_to_string(&log.path).unwrap();
        let lines: Vec<Value> = text
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["stage"], "confirmed");
        assert_eq!(lines[1]["stage"], "verified");
        assert_eq!(lines[0]["action"], 7);
        assert_eq!(
            lines[0]["args"],
            json!({ "name": "[oculto]", "list": ["[oculto]"], "percent": 5 })
        );
        let mode = fs::metadata(&log.path).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        fs::write(&log.path, vec![b' '; MAX_SIZE as usize + 1]).unwrap();
        log.record(&AuditEntry {
            action: Some(8),
            tool: "volume",
            args: &args,
            stage: Stage::Failed,
            detail: Some("x"),
        })
        .unwrap();
        assert!(fs::metadata(&log.path).unwrap().len() < 1000);
        assert!(previous(&log.path).exists());
        fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn ordinary_text_is_kept() {
        for text in [
            "/home/x/Documents/contrato final.pdf",
            "Google Chrome",
            "chaves",
        ] {
            assert_eq!(mask(text), text);
        }
        for text in ["minha senha é abc", "TOKEN=xyz", "eyJhbGci.eyJzdWIi.abc"] {
            assert!(mask(text).contains("[oculto]"), "{text}");
        }
    }
}
