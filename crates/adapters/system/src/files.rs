//! Finding, opening and moving the user's files.

mod boundaries;
mod search;

use std::{
    fs, io,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Arc,
};

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
};
use rustix::{
    fs::{CWD, RenameFlags, renameat_with},
    io::Errno,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

pub use self::boundaries::Boundaries;
use self::search::{Kind, Match, asks_for_newest, search};
use crate::{
    Runner, Sandbox, applications::start_detached, blocked, command::interpreter, invalid, parse,
    texts, unverified, verified,
};

/// Opening one of these may run a program instead of showing a document.
const RUNNABLE: &[&str] = &[
    "appimage", "bash", "bat", "com", "desktop", "exe", "fish", "jar", "js", "msi", "pl", "ps1",
    "py", "rb", "run", "scr", "sh", "url", "vbs", "zsh",
];

/// One exact item, which must still be the same when the action runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    path: PathBuf,
    /// Device and number, so that another file put in its place is not touched.
    identity: String,
}

impl Item {
    fn new(path: PathBuf) -> Result<Self, ToolError> {
        let identity = identity(&path)?;
        Ok(Self { path, identity })
    }

    /// Fails if the item changed, or if it is no longer within the boundaries.
    fn check(&self, boundaries: &Boundaries) -> Result<(), ToolError> {
        if !boundaries.permits(&self.path) {
            return Err(forbidden());
        }
        if identity(&self.path)? == self.identity {
            Ok(())
        } else {
            Err(ToolError::Refused(format!(
                "{} mudou depois do pedido, então não mexi em nada",
                spoken(&self.path)
            )))
        }
    }
}

fn identity(path: &Path) -> Result<String, ToolError> {
    match fs::symlink_metadata(path) {
        Ok(data) => Ok(format!("{}:{}", data.dev(), data.ino())),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Err(ToolError::Refused(format!(
            "{} não está mais lá",
            spoken(path)
        ))),
        Err(error) => Err(ToolError::Failed(format!("{}: {error}", path.display()))),
    }
}

fn forbidden() -> ToolError {
    ToolError::Refused("esse item está fora das pastas permitidas".to_owned())
}

/// How an item is mentioned aloud, such as "a pasta Projetos".
fn spoken(path: &Path) -> String {
    let kind = if path.is_dir() {
        "a pasta"
    } else {
        "o arquivo"
    };
    format!("{kind} {}", name(path))
}

fn name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().replace('_', " "))
        .unwrap_or_default()
}

/// Same as [`spoken`], with the folder it is in.
fn located(path: &Path, boundaries: &Boundaries) -> String {
    let place = match path.parent() {
        Some(parent) if boundaries.is_root(parent) => "na sua pasta pessoal".to_owned(),
        Some(parent) => format!("em {}", name(parent)),
        None => String::new(),
    };
    format!("{}, {place},", spoken(path))
}

/// Searching reads many folders, so it stays out of the asynchronous threads.
async fn find(boundaries: &Boundaries, query: &str, kind: Kind) -> Result<Vec<Match>, ToolError> {
    let (boundaries, query) = (boundaries.clone(), query.to_owned());
    tokio::task::spawn_blocking(move || search(&boundaries, &query, kind))
        .await
        .map_err(|error| ToolError::Failed(error.to_string()))
}

fn not_found(query: &str) -> ToolError {
    ToolError::Refused(format!("não encontrei {}", query.trim()))
}

/// The best match. Among equals, the most recent one.
async fn best(boundaries: &Boundaries, query: &str, kind: Kind) -> Result<Item, ToolError> {
    let found = find(boundaries, query, kind).await?.into_iter().next();
    Item::new(found.ok_or_else(|| not_found(query))?.path)
}

/// The only match. Guessing is not acceptable when something will change.
async fn only(boundaries: &Boundaries, query: &str) -> Result<Item, ToolError> {
    let found = find(boundaries, query, Kind::Any).await?;
    let first = found.first().ok_or_else(|| not_found(query))?;
    let equals: Vec<&Match> = found
        .iter()
        .take_while(|other| other.score == first.score)
        .collect();
    if let [_, second, ..] = equals.as_slice()
        && !asks_for_newest(query)
    {
        return Err(ToolError::Refused(format!(
            "encontrei {} itens parecidos, como {} e {}. Diga um nome mais específico",
            equals.len(),
            located(&first.path, boundaries).trim_end_matches(','),
            located(&second.path, boundaries).trim_end_matches(','),
        )));
    }
    if boundaries.is_essential(&first.path) {
        return Err(ToolError::Refused(format!(
            "{} é importante demais para eu mexer",
            spoken(&first.path)
        )));
    }
    Item::new(first.path.clone())
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Query {
    query: String,
    #[serde(default)]
    kind: Kind,
}

fn query_parameters() -> Value {
    json!({
        "type": "object",
        "properties": {
            "query": {
                "type": "string",
                "description": "Words of the name and the type, as in \"contrato pdf\"; add \"mais recente\" for the last one changed. Or the full path of a file already found",
            },
            "kind": { "type": "string", "enum": ["any", "file", "folder"] },
        },
        "required": ["query"],
        "additionalProperties": false,
    })
}

/// Tells where a file is.
#[derive(Debug, Clone)]
pub struct FindFile {
    pub boundaries: Boundaries,
}

impl FindFile {
    pub const NAME: &'static str = daemon_domain::tool_names::FIND_FILE;
}

#[async_trait]
impl Tool for FindFile {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Tells where a file or folder of the user is, without opening it"
                .to_owned(),
            parameters: query_parameters(),
        }
    }

    fn assess(&self, args: &Value) -> Risk {
        parse::<Query>(args).map_or_else(|_| invalid(), |_| Risk::Safe)
    }

    fn describe(&self, _: &Value) -> String {
        "Vou procurar nos seus arquivos.".to_owned()
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let args: Query = parse(&action.into_args_for(Self::NAME)?)?;
        let found = find(&self.boundaries, &args.query, args.kind).await?;
        let first = found.first().ok_or_else(|| not_found(&args.query))?;
        let place = located(&first.path, &self.boundaries);
        let place = place.trim_end_matches(',');
        let summary = match found.len() {
            1 => format!("Encontrei {place}."),
            count => format!("Encontrei {count} itens. O mais provável é {place}."),
        };
        let paths: Vec<&PathBuf> = found.iter().take(10).map(|found| &found.path).collect();
        Ok(ToolOutcome::Verified {
            data: json!({ "summary": summary, "paths": paths }),
        })
    }
}

/// Opens a file or folder with the application the user prefers.
#[derive(Debug, Clone)]
pub struct OpenFile {
    pub boundaries: Boundaries,
    pub runner: Arc<dyn Runner>,
}

impl OpenFile {
    pub const NAME: &'static str = daemon_domain::tool_names::OPEN_FILE;
}

fn may_run(path: &Path) -> bool {
    let extension = path
        .extension()
        .map(|extension| extension.to_string_lossy().to_lowercase());
    let known = extension.is_some_and(|extension| RUNNABLE.contains(&extension.as_str()));
    // When its permissions cannot be read, it is better to ask.
    let executable = fs::metadata(path).map_or(true, |data| {
        data.is_file() && data.permissions().mode() & 0o111 != 0
    });
    known || executable
}

#[async_trait]
impl Tool for OpenFile {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Opens a file or folder of the user, searching for it if needed"
                .to_owned(),
            parameters: query_parameters(),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        let args: Query = parse(&args)?;
        let item = best(&self.boundaries, &args.query, args.kind).await?;
        Ok(json!(item))
    }

    fn assess(&self, args: &Value) -> Risk {
        match parse::<Item>(args) {
            Ok(item) if may_run(&item.path) => Risk::Confirm {
                reason: "abrir esse arquivo pode executar um programa".to_owned(),
            },
            Ok(_) => Risk::Safe,
            Err(_) => invalid(),
        }
    }

    fn describe(&self, args: &Value) -> String {
        parse::<Item>(args).map_or_else(
            |_| String::new(),
            |item| {
                format!(
                    "Vou abrir {}, o que pode executar um programa.",
                    spoken(&item.path)
                )
            },
        )
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let item: Item = parse(&action.into_args_for(Self::NAME)?)?;
        item.check(&self.boundaries)?;
        let command = [
            "xdg-open".to_owned(),
            item.path.to_string_lossy().into_owned(),
        ];
        start_detached(self.runner.as_ref(), "xdg-open", None, &command).await?;
        Ok(unverified(
            format!("Pedi para abrir {}.", spoken(&item.path)),
            "the application that opens the file is not known",
        ))
    }
}

/// Moves an item to the trash, from where it can be restored.
#[derive(Debug, Clone)]
pub struct TrashFile {
    pub boundaries: Boundaries,
    pub runner: Arc<dyn Runner>,
}

impl TrashFile {
    pub const NAME: &'static str = daemon_domain::tool_names::TRASH_FILE;
}

#[async_trait]
impl Tool for TrashFile {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Moves a file or folder to the trash".to_owned(),
            parameters: texts(&[("query", "Words of the name of the item")]),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        let args: Query = parse(&args)?;
        Ok(json!(only(&self.boundaries, &args.query).await?))
    }

    fn assess(&self, args: &Value) -> Risk {
        parse::<Item>(args).map_or_else(
            |_| invalid(),
            |_| Risk::Confirm {
                reason: "o item sai do lugar".to_owned(),
            },
        )
    }

    fn describe(&self, args: &Value) -> String {
        parse::<Item>(args).map_or_else(
            |_| String::new(),
            |item| {
                format!(
                    "Vou mover {} para a lixeira.",
                    located(&item.path, &self.boundaries)
                )
            },
        )
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let item: Item = parse(&action.into_args_for(Self::NAME)?)?;
        item.check(&self.boundaries)?;
        let described = spoken(&item.path);
        let path = item.path.to_string_lossy();
        // It fails when there is no trash, and never deletes for good.
        self.runner.run("gio", &["trash", "--", &path]).await?;
        Ok(if fs::symlink_metadata(&item.path).is_err() {
            verified(format!("Movi {described} para a lixeira."))
        } else {
            unverified(
                format!("Tentei mover {described} para a lixeira, mas continua no lugar."),
                "the item is still there",
            )
        })
    }
}

/// Where an item is, and where it will be.
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Relocation {
    from: Item,
    to: PathBuf,
}

impl Relocation {
    fn new(from: Item, to: PathBuf, boundaries: &Boundaries) -> Result<Self, ToolError> {
        let inside = to.parent().is_some_and(|parent| boundaries.permits(parent));
        if !inside || to.starts_with(&from.path) {
            return Err(forbidden());
        }
        if fs::symlink_metadata(&to).is_ok() {
            return Err(already_there(&to));
        }
        Ok(Self { from, to })
    }

    fn execute(&self, boundaries: &Boundaries) -> Result<(), ToolError> {
        self.from.check(boundaries)?;
        if !self
            .to
            .parent()
            .is_some_and(|parent| boundaries.permits(parent))
        {
            return Err(forbidden());
        }
        // The system itself refuses to replace something at the destination.
        let result = renameat_with(CWD, &self.from.path, CWD, &self.to, RenameFlags::NOREPLACE);
        match result {
            Ok(()) => Ok(()),
            Err(Errno::EXIST) => Err(already_there(&self.to)),
            Err(Errno::XDEV) => Err(ToolError::Refused(
                "ainda não sei mover itens entre discos diferentes".to_owned(),
            )),
            Err(error) => Err(ToolError::Failed(format!(
                "{}: {error}",
                self.from.path.display()
            ))),
        }?;
        if identity(&self.to)? == self.from.identity {
            Ok(())
        } else {
            Err(ToolError::Failed("o destino não é o esperado".to_owned()))
        }
    }
}

fn already_there(path: &Path) -> ToolError {
    ToolError::Refused(format!("já existe {} no destino", name(path)))
}

fn assess_relocation(args: &Value) -> Risk {
    parse::<Relocation>(args).map_or_else(
        |_| invalid(),
        |_| Risk::Confirm {
            reason: "o item muda de lugar ou de nome".to_owned(),
        },
    )
}

/// Moves an item to another folder.
#[derive(Debug, Clone)]
pub struct MoveFile {
    pub boundaries: Boundaries,
}

impl MoveFile {
    pub const NAME: &'static str = daemon_domain::tool_names::MOVE_FILE;
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct MoveArgs {
    query: String,
    folder: String,
}

#[async_trait]
impl Tool for MoveFile {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Moves a file or folder into another folder".to_owned(),
            parameters: texts(&[
                ("query", "Words of the name of the item"),
                ("folder", "Name of the destination folder"),
            ]),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        let args: MoveArgs = parse(&args)?;
        let from = only(&self.boundaries, &args.query).await?;
        let folder = best(&self.boundaries, &args.folder, Kind::Folder).await?;
        let to = folder
            .path
            .join(from.path.file_name().ok_or_else(forbidden)?);
        Ok(json!(Relocation::new(from, to, &self.boundaries)?))
    }

    fn assess(&self, args: &Value) -> Risk {
        assess_relocation(args)
    }

    fn describe(&self, args: &Value) -> String {
        parse::<Relocation>(args).map_or_else(
            |_| String::new(),
            |change| {
                format!(
                    "Vou mover {} para {}.",
                    located(&change.from.path, &self.boundaries),
                    change.to.parent().map(spoken).unwrap_or_default()
                )
            },
        )
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let change: Relocation = parse(&action.into_args_for(Self::NAME)?)?;
        change.execute(&self.boundaries)?;
        let folder = change.to.parent().map(spoken).unwrap_or_default();
        Ok(verified(format!(
            "Movi {} para {folder}.",
            spoken(&change.to)
        )))
    }
}

/// Gives an item another name, in the same folder.
#[derive(Debug, Clone)]
pub struct RenameFile {
    pub boundaries: Boundaries,
}

impl RenameFile {
    pub const NAME: &'static str = daemon_domain::tool_names::RENAME_FILE;
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RenameArgs {
    query: String,
    name: String,
}

/// The new name, keeping the type of the file when it was not mentioned.
fn new_name(path: &Path, wanted: &str) -> Result<String, ToolError> {
    let wanted = wanted.trim();
    let bad = wanted.is_empty()
        || wanted.starts_with('.')
        || wanted.contains('/')
        || wanted.chars().any(char::is_control);
    if bad {
        return Err(ToolError::Refused("esse nome não é válido".to_owned()));
    }
    let extension = path
        .extension()
        .filter(|_| path.is_file() && Path::new(wanted).extension().is_none());
    Ok(match extension {
        Some(extension) => format!("{wanted}.{}", extension.to_string_lossy()),
        None => wanted.to_owned(),
    })
}

#[async_trait]
impl Tool for RenameFile {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Renames a file or folder".to_owned(),
            parameters: texts(&[
                ("query", "Words of the current name"),
                ("name", "The new name"),
            ]),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        let args: RenameArgs = parse(&args)?;
        let from = only(&self.boundaries, &args.query).await?;
        let to = from.path.with_file_name(new_name(&from.path, &args.name)?);
        Ok(json!(Relocation::new(from, to, &self.boundaries)?))
    }

    fn assess(&self, args: &Value) -> Risk {
        assess_relocation(args)
    }

    fn describe(&self, args: &Value) -> String {
        parse::<Relocation>(args).map_or_else(
            |_| String::new(),
            |change| {
                format!(
                    "Vou renomear {} para {}.",
                    located(&change.from.path, &self.boundaries),
                    name(&change.to)
                )
            },
        )
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let change: Relocation = parse(&action.into_args_for(Self::NAME)?)?;
        change.execute(&self.boundaries)?;
        Ok(verified(format!("O novo nome é {}.", name(&change.to))))
    }
}

/// Runs a script of the user, or starts a program that is not installed.
#[derive(Debug, Clone)]
pub struct RunFile {
    pub boundaries: Boundaries,
    pub sandbox: Sandbox,
}

impl RunFile {
    pub const NAME: &'static str = daemon_domain::tool_names::RUN_FILE;

    /// What is known to be harmful is not executed, even within a script.
    fn refusal(&self, path: &Path) -> Option<String> {
        if interpreter(path).is_none() && !may_run(path) {
            return Some(format!("{} não é um programa", spoken(path)));
        }
        let shell = interpreter(path).is_some_and(|name| blocked::SHELLS.contains(&name));
        let text = shell.then(|| fs::read_to_string(path).unwrap_or_default())?;
        blocked::script(&self.sandbox.home, &text)
            .map(|reason| format!("li {} e {reason}", spoken(path)))
    }
}

#[async_trait]
impl Tool for RunFile {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Runs a script or program that is one of the files of the user".to_owned(),
            parameters: texts(&[("query", "Name of the file")]),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        let Query { query, .. } = parse(&args)?;
        // What it is, and not how it is called.
        let name = ["script ", "programa ", "arquivo "]
            .iter()
            .find_map(|kind| query.trim().strip_prefix(kind))
            .unwrap_or(&query);
        Ok(json!(only(&self.boundaries, name).await?))
    }

    fn assess(&self, args: &Value) -> Risk {
        match parse::<Item>(args) {
            Ok(item) => match self.refusal(&item.path) {
                Some(reason) => Risk::Forbidden { reason },
                None => Risk::Confirm {
                    reason: "um programa pode mudar qualquer coisa".to_owned(),
                },
            },
            Err(_) => invalid(),
        }
    }

    fn describe(&self, args: &Value) -> String {
        parse::<Item>(args).map_or_else(
            |_| String::new(),
            |item| {
                format!("Vou executar {}", located(&item.path, &self.boundaries))
                    + " como um programa."
            },
        )
    }

    fn time_limit(&self) -> std::time::Duration {
        std::time::Duration::from_secs(120)
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let item: Item = parse(&action.into_args_for(Self::NAME)?)?;
        item.check(&self.boundaries)?;
        let path = item.path.display().to_string();
        if let Some(program) = interpreter(&item.path) {
            let data = self.sandbox.run(program, &[path]).await?;
            return Ok(ToolOutcome::Verified { data });
        }
        start_detached(self.sandbox.runner.as_ref(), "file", None, &[path]).await?;
        Ok(unverified(
            format!("Pedi para iniciar {}.", spoken(&item.path)),
            "the program runs on its own",
        ))
    }
}

#[cfg(test)]
mod tests;
