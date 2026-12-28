use daemon_domain::tool_names;
use serde_json::{Value, json};

use crate::understanding::commands::{Command, MediaAction, PowerAction, Topic, VolumeChange};

pub fn request(command: Command) -> (&'static str, Value) {
    match command {
        Command::Tell(topic) => (tool_names::SYSTEM_INFO, json!({ "about": about(topic) })),
        Command::Volume(change) => (tool_names::VOLUME, volume(change)),
        Command::Media(action) => (tool_names::MEDIA, media(action)),
        Command::Power(action) => (tool_names::POWER, json!({ "action": power(action) })),
        Command::OpenApplication { name } => {
            (tool_names::OPEN_APPLICATION, json!({ "application": name }))
        }
        Command::OpenWebsite { site, search } => {
            let mut args = json!({ "site": site });
            if let Some(search) = search {
                args["search"] = search.into();
            }
            (tool_names::OPEN_WEBSITE, args)
        }
        Command::CloseApplication { name } => (
            tool_names::CLOSE_APPLICATION,
            json!({ "application": name }),
        ),
        Command::ForceClose { name } => (tool_names::FORCE_CLOSE, json!({ "application": name })),
        Command::OpenFile { query, folder } => {
            let kind = if folder { "folder" } else { "file" };
            (
                tool_names::OPEN_FILE,
                json!({ "query": query, "kind": kind }),
            )
        }
        Command::FindFile { query } => (tool_names::FIND_FILE, json!({ "query": query })),
        Command::TrashFile { query } => (tool_names::TRASH_FILE, json!({ "query": query })),
        Command::RunFile { query } => (tool_names::RUN_FILE, json!({ "query": query })),
        Command::InstallPackage { name } => {
            (tool_names::INSTALL_PACKAGE, json!({ "package": name }))
        }
        Command::RemovePackage { name } => (tool_names::REMOVE_PACKAGE, json!({ "package": name })),
        Command::MoveFile { query, folder } => (
            tool_names::MOVE_FILE,
            json!({ "query": query, "folder": folder }),
        ),
        Command::RenameFile { query, name } => (
            tool_names::RENAME_FILE,
            json!({ "query": query, "name": name }),
        ),
    }
}

fn about(topic: Topic) -> &'static str {
    match topic {
        Topic::Time => "time",
        Topic::Date => "date",
        Topic::Tomorrow => "tomorrow",
        Topic::Yesterday => "yesterday",
        Topic::Month => "month",
        Topic::Year => "year",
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

fn media(action: MediaAction) -> Value {
    let name = match action {
        MediaAction::Forward(seconds) => {
            return json!({ "action": "forward", "seconds": seconds });
        }
        MediaAction::Back(seconds) => return json!({ "action": "back", "seconds": seconds }),
        MediaAction::Play => "play",
        MediaAction::Pause => "pause",
        MediaAction::Next => "next",
        MediaAction::Previous => "previous",
        MediaAction::Current => "current",
    };
    json!({ "action": name })
}

fn power(action: PowerAction) -> &'static str {
    match action {
        PowerAction::Lock => "lock",
        PowerAction::Suspend => "suspend",
        PowerAction::Reboot => "reboot",
        PowerAction::PowerOff => "power_off",
    }
}
