use std::{
    fs,
    os::unix::fs::MetadataExt,
    path::{Path, PathBuf},
};

use daemon_domain::{action::ToolError, text::fold};
use rustix::{
    io::Errno,
    process::{Pid, PidfdFlags, Signal, getuid, pidfd_open, pidfd_send_signal},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub names: Vec<String>,
    pub program: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Process {
    pub program: Option<PathBuf>,
    pid: i32,
    parent: i32,
    started: u64,
}

pub fn find(identity: &Identity) -> Vec<Process> {
    let Ok(entries) = fs::read_dir("/proc") else {
        return Vec::new();
    };
    let user = getuid().as_raw();
    entries
        .flatten()
        .filter_map(|entry| {
            let pid = entry.file_name().to_str()?.parse().ok()?;
            let mine = entry.metadata().ok()?.uid() == user;
            let directory = entry.path();
            (mine && belongs(&directory, identity)).then(|| Process::read(pid))?
        })
        .collect()
}

fn belongs(directory: &Path, identity: &Identity) -> bool {
    let unit = fs::read_to_string(directory.join("cgroup")).is_ok_and(|text| {
        unit_of(&text).is_some_and(|unit| identity.names.iter().any(|name| unit_is_of(unit, name)))
    });
    let runs = |program: &String| {
        let Ok(path) = fs::read_link(directory.join("exe")) else {
            return false;
        };
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        name == program.as_str()
            || (is_runtime(&name)
                && fs::read_to_string(directory.join("cmdline"))
                    .is_ok_and(|arguments| hosts(&arguments, program)))
    };
    unit || identity.program.as_ref().is_some_and(runs)
}

pub fn is_runtime(program: &str) -> bool {
    const RUNTIMES: &[&str] = &[
        "bash", "electron", "env", "flatpak", "java", "node", "perl", "python", "sh", "snap",
        "wine",
    ];
    let family = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    RUNTIMES.contains(&family)
}

fn hosts(arguments: &str, program: &str) -> bool {
    arguments
        .split(['\0', ' '])
        .skip(1)
        .filter(|argument| argument.starts_with("/usr/") || argument.starts_with("/opt/"))
        .any(|argument| argument.split('/').any(|part| part == program))
}

fn unit_of(cgroup: &str) -> Option<&str> {
    cgroup.lines().next()?.rsplit('/').find(|part| {
        part.starts_with("app-") && (part.ends_with(".service") || part.ends_with(".scope"))
    })
}

fn unit_is_of(unit: &str, id: &str) -> bool {
    let compact = |text: &str| fold(text).replace(' ', "");
    let Some((stem, kind)) = unit
        .strip_prefix("app-")
        .and_then(|unit| unit.rsplit_once('.'))
    else {
        return false;
    };
    let name = match kind {
        "service" => stem.split('@').next().unwrap_or(stem),
        _ => stem.rsplit_once('-').map_or(stem, |(name, _)| name),
    };
    let last = name.rsplit('-').next().unwrap_or(name);
    let id = compact(id);
    [name, last]
        .iter()
        .any(|candidate| compact(&unescape_unit(candidate)) == id)
}

pub fn escape_unit(name: &str) -> String {
    name.bytes()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | b'.' | b':' => {
                char::from(byte).to_string()
            }
            _ => format!("\\x{byte:02x}"),
        })
        .collect()
}

fn unescape_unit(name: &str) -> String {
    let mut bytes = Vec::with_capacity(name.len());
    let mut rest = name.as_bytes();
    while let Some((&first, tail)) = rest.split_first() {
        let escaped = tail
            .strip_prefix(b"x")
            .filter(|_| first == b'\\')
            .and_then(|hex| hex.get(..2))
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        match escaped {
            Some(byte) => {
                bytes.push(byte);
                rest = &tail[3..];
            }
            None => {
                bytes.push(first);
                rest = tail;
            }
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

pub fn main_processes(processes: Vec<Process>) -> Vec<Process> {
    let pids: Vec<i32> = processes.iter().map(|process| process.pid).collect();
    processes
        .into_iter()
        .filter(|process| !ancestors(process.parent).any(|pid| pids.contains(&pid)))
        .collect()
}

fn ancestors(pid: i32) -> impl Iterator<Item = i32> {
    std::iter::successors(Some(pid), |pid| {
        Process::read(*pid).map(|process| process.parent)
    })
    .take_while(|pid| *pid > 1)
}

impl Process {
    fn read(pid: i32) -> Option<Self> {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let fields: Vec<&str> = stat.rsplit_once(')')?.1.split_whitespace().collect();
        if *fields.first()? == "Z" {
            return None;
        }
        Some(Self {
            program: fs::read_link(format!("/proc/{pid}/exe")).ok(),
            pid,
            parent: fields.get(1)?.parse().ok()?,
            started: fields.get(19)?.parse().ok()?,
        })
    }

    pub fn is_alive(&self) -> bool {
        Self::read(self.pid).is_some_and(|now| now.started == self.started)
    }

    pub fn signal(&self, signal: Signal) -> Result<(), ToolError> {
        let failed = |error: Errno| ToolError::Failed(format!("processo {}: {error}", self.pid));
        let Some(pid) = Pid::from_raw(self.pid) else {
            return Ok(());
        };
        let descriptor = match pidfd_open(pid, PidfdFlags::empty()) {
            Ok(descriptor) => descriptor,
            Err(Errno::SRCH) => return Ok(()),
            Err(error) => return Err(failed(error)),
        };
        if !self.is_alive() {
            return Ok(());
        }
        match pidfd_send_signal(&descriptor, signal) {
            Ok(()) | Err(Errno::SRCH) => Ok(()),
            Err(error) => Err(failed(error)),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;

    #[test]
    fn units_are_matched_to_applications() {
        for (unit, id) in [
            ("app-discord@5fFUPU1I.service", "discord"),
            ("app-discord-2400.scope", "discord"),
            (
                "app-visual_studio_code_electron@KnPRUlsg.service",
                "visual-studio-code-electron",
            ),
            (r"app-daemon-google\x2dchrome@17.service", "google-chrome"),
            ("app-gnome-org.gnome.Meld-99.scope", "org.gnome.Meld"),
            ("app-com.google.Chrome-172102.scope", "com.google.Chrome"),
        ] {
            assert!(unit_is_of(unit, id), "{unit}");
            assert!(!unit_is_of(unit, "code"), "{unit}");
        }
        assert_eq!(unescape_unit(&escape_unit("a-b ç")), "a-b ç");
        let cgroup = "0::/user.slice/user-1000.slice/user@1000.service/app.slice/app-x@1.service\n";
        assert_eq!(unit_of(cgroup), Some("app-x@1.service"));
        assert_eq!(unit_of("0::/user.slice/session-3.scope\n"), None);
    }

    #[test]
    fn programs_inside_a_runtime_are_recognized() {
        assert!(is_runtime("electron43") && is_runtime("python3.14"));
        assert!(!is_runtime("spotify"));
        let arguments = "/usr/lib/electron43/electron\0/usr/lib/some-editor/main.js\0";
        assert!(hosts(arguments, "some-editor"));
        assert!(!hosts(arguments, "electron"));
        assert!(!hosts(
            "/usr/bin/python3\0/home/ana/spotify/list.py\0",
            "spotify"
        ));
    }

    #[test]
    fn only_the_chosen_process_is_signalled() {
        let program = format!("daemon-test-{}", std::process::id());
        let path = std::env::temp_dir().join(&program);
        let copied = Command::new("cp").arg("/usr/bin/sleep").arg(&path).status();
        assert!(copied.unwrap().success());
        let mut child = Command::new(&path).arg("30").spawn().unwrap();
        let identity = Identity {
            names: vec!["nothing-with-this-name".to_owned()],
            program: Some(program),
        };
        let found = main_processes(find(&identity));
        assert_eq!(found.len(), 1);
        assert!(found[0].is_alive());
        found[0].signal(Signal::TERM).unwrap();
        assert!(!child.wait().unwrap().success());
        assert!(!found[0].is_alive());
        found[0].signal(Signal::TERM).unwrap();
        assert!(find(&identity).is_empty());
        fs::remove_file(path).unwrap();
    }
}
