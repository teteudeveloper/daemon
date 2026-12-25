//! Which tool serves each command, and with what arguments.

use daemon_actions::{
    CloseApplication, FindFile, ForceClose, InstallPackage, Media, MoveFile, OpenApplication,
    OpenFile, Power, RemovePackage, RenameFile, RunFile, SystemInfo, TrashFile, Volume,
};
use daemon_brain::commands::{Command, MediaAction, PowerAction, Topic, VolumeChange};
use serde_json::{Value, json};

pub fn request(command: Command) -> (&'static str, Value) {
    match command {
        Command::Tell(topic) => (SystemInfo::NAME, json!({ "about": about(topic) })),
        Command::Volume(change) => (Volume::NAME, volume(change)),
        Command::Media(action) => (Media::NAME, json!({ "action": media(action) })),
        Command::Power(action) => (Power::NAME, json!({ "action": power(action) })),
        Command::OpenApplication { name } => {
            (OpenApplication::NAME, json!({ "application": name }))
        }
        Command::CloseApplication { name } => {
            (CloseApplication::NAME, json!({ "application": name }))
        }
        Command::ForceClose { name } => (ForceClose::NAME, json!({ "application": name })),
        Command::OpenFile { query, folder } => {
            let kind = if folder { "folder" } else { "file" };
            (OpenFile::NAME, json!({ "query": query, "kind": kind }))
        }
        Command::FindFile { query } => (FindFile::NAME, json!({ "query": query })),
        Command::TrashFile { query } => (TrashFile::NAME, json!({ "query": query })),
        Command::RunFile { query } => (RunFile::NAME, json!({ "query": query })),
        Command::InstallPackage { name } => (InstallPackage::NAME, json!({ "package": name })),
        Command::RemovePackage { name } => (RemovePackage::NAME, json!({ "package": name })),
        Command::MoveFile { query, folder } => {
            (MoveFile::NAME, json!({ "query": query, "folder": folder }))
        }
        Command::RenameFile { query, name } => {
            (RenameFile::NAME, json!({ "query": query, "name": name }))
        }
    }
}

fn about(topic: Topic) -> &'static str {
    match topic {
        Topic::Time => "time",
        Topic::Date => "date",
        Topic::Battery => "battery",
        Topic::Memory => "memory",
        Topic::Disk => "disk",
        Topic::Processor => "processor",
        Topic::Uptime => "uptime",
        Topic::Graphics => "graphics",
        Topic::Computer => "computer",
    }
}

fn volume(change: VolumeChange) -> Value {
    match change {
        VolumeChange::Get => json!({ "action": "get" }),
        VolumeChange::Set(percent) => json!({ "action": "set", "percent": percent }),
        VolumeChange::Up(None) => json!({ "action": "up" }),
        VolumeChange::Up(Some(percent)) => json!({ "action": "up", "percent": percent }),
        VolumeChange::Down(None) => json!({ "action": "down" }),
        VolumeChange::Down(Some(percent)) => json!({ "action": "down", "percent": percent }),
        VolumeChange::Mute => json!({ "action": "mute" }),
        VolumeChange::Unmute => json!({ "action": "unmute" }),
    }
}

fn media(action: MediaAction) -> &'static str {
    match action {
        MediaAction::Play => "play",
        MediaAction::Pause => "pause",
        MediaAction::Next => "next",
        MediaAction::Previous => "previous",
        MediaAction::Current => "current",
    }
}

fn power(action: PowerAction) -> &'static str {
    match action {
        PowerAction::Lock => "lock",
        PowerAction::Suspend => "suspend",
        PowerAction::Reboot => "reboot",
        PowerAction::PowerOff => "power_off",
    }
}

#[cfg(test)]
mod tests {
    use std::{path::PathBuf, sync::Arc};

    use daemon_actions::{Boundaries, Sandbox, SystemRunner};
    use daemon_brain::commands::recognize;
    use daemon_domain::action::{Risk, Tool};

    use super::*;

    /// The words of the commands must be the ones each tool accepts.
    #[test]
    fn tools_understand_the_commands() {
        let tools = crate::engines::tools(
            &daemon_config::Config::parse("").unwrap(),
            &Boundaries::new(&[], &[], &PathBuf::from("/nonexistent")),
            &Sandbox {
                runner: Arc::new(SystemRunner),
                home: PathBuf::from("/nonexistent"),
                protected: Vec::new(),
            },
        );
        for (spoken, needs_confirmation) in [
            ("que horas são", false),
            ("que dia é hoje", false),
            ("como está a bateria", false),
            ("quanta memória livre", false),
            ("quanto espaço livre", false),
            ("qual o uso do processador", false),
            ("há quanto tempo o computador está ligado", false),
            ("qual é o volume", false),
            ("volume 30", false),
            ("aumenta o volume", false),
            ("diminui o volume em 5", false),
            ("muta", false),
            ("tira do mudo", false),
            ("continua a música", false),
            ("pausa", false),
            ("próxima música", false),
            ("música anterior", false),
            ("que música é essa", false),
            ("bloqueia a tela", false),
            ("suspende o computador", true),
            ("reinicia o computador", true),
            ("desliga o computador", true),
            ("procura o contrato", false),
            ("instala o vlc", true),
            ("desinstala o vlc", true),
        ] {
            let (name, args) = request(recognize(spoken).unwrap());
            let tool: &dyn Tool = tools
                .iter()
                .find(|tool| tool.spec().name == name)
                .unwrap()
                .as_ref();
            match tool.assess(&args) {
                Risk::Safe => assert!(!needs_confirmation, "{spoken}"),
                Risk::Confirm { .. } => assert!(needs_confirmation, "{spoken}"),
                Risk::Forbidden { reason } => panic!("{spoken}: {reason}"),
            }
        }
    }
}
