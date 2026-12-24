//! Reading of `.desktop` files, following the freedesktop specification.

use std::{
    env, fs,
    path::{Path, PathBuf},
};

/// Terminals known to accept a command, and how each one takes it.
const TERMINALS: &[(&str, &[&str])] = &[
    ("xdg-terminal-exec", &[]),
    ("alacritty", &["-e"]),
    ("kitty", &[]),
    ("foot", &[]),
    ("konsole", &["-e"]),
    ("gnome-terminal", &["--"]),
    ("xterm", &["-e"]),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// File name, such as `org.gnome.Meld.desktop`.
    pub id: String,
    /// The first one is in the user's language.
    pub names: Vec<String>,
    pub generic_names: Vec<String>,
    pub keywords: Vec<String>,
    pub directory: Option<PathBuf>,
    exec: String,
    terminal: bool,
}

impl Entry {
    /// Returns nothing for entries that should not be offered to the user.
    pub fn read(path: &Path, id: String, desktops: &str) -> Option<Self> {
        Self::parse(&fs::read_to_string(path).ok()?, id, desktops)
    }

    fn parse(text: &str, id: String, desktops: &str) -> Option<Self> {
        let fields: Vec<(&str, &str)> = text
            .lines()
            .map(str::trim)
            .skip_while(|line| *line != "[Desktop Entry]")
            .skip(1)
            // The next groups describe secondary actions, such as "new window".
            .take_while(|line| !line.starts_with('['))
            .filter(|line| !line.starts_with('#'))
            .filter_map(|line| line.split_once('='))
            .map(|(key, value)| (key.trim(), value.trim()))
            .collect();
        let field = |name: &str| {
            fields
                .iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| unescape(value))
                .filter(|value| !value.is_empty())
        };
        let localized = |name: &str| -> Vec<String> {
            let mut values: Vec<String> = [
                format!("{name}[pt_BR]"),
                format!("{name}[pt]"),
                name.to_owned(),
            ]
            .iter()
            .filter_map(|key| field(key))
            .collect();
            values.dedup();
            values
        };
        let is_true = |name: &str| field(name).as_deref() == Some("true");
        let mentions_desktop = |name: &str| {
            field(name).map(|listed| {
                listed
                    .split(';')
                    .any(|one| desktops.split(':').any(|desktop| desktop == one))
            })
        };

        let hidden = is_true("NoDisplay")
            || is_true("Hidden")
            || field("Type").as_deref() != Some("Application")
            || mentions_desktop("OnlyShowIn") == Some(false)
            || mentions_desktop("NotShowIn") == Some(true);
        let names = localized("Name");
        if hidden || names.is_empty() {
            return None;
        }
        Some(Self {
            id,
            names,
            generic_names: localized("GenericName"),
            keywords: localized("Keywords")
                .iter()
                .flat_map(|list| list.split(';'))
                .filter(|word| !word.is_empty())
                .map(str::to_owned)
                .collect(),
            directory: field("Path").map(PathBuf::from),
            exec: field("Exec")?,
            terminal: is_true("Terminal"),
        })
    }

    /// The name in the user's language, if the program has one.
    pub fn name(&self) -> &str {
        self.names.first().map_or("", String::as_str)
    }

    /// The program and its arguments, ready to be executed without a shell.
    pub fn command(&self) -> Option<Vec<String>> {
        let command = split_command(&self.exec)?;
        if !self.terminal {
            return Some(command);
        }
        let (terminal, flags) = TERMINALS.iter().find(|(name, _)| in_path(name))?;
        let mut wrapped = vec![(*terminal).to_owned()];
        wrapped.extend(flags.iter().map(|flag| (*flag).to_owned()));
        wrapped.extend(command);
        Some(wrapped)
    }

    /// File name of the program, such as `spotify`.
    pub fn program(&self) -> Option<String> {
        let command = split_command(&self.exec)?;
        let name = Path::new(command.first()?).file_name()?;
        Some(name.to_string_lossy().into_owned())
    }
}

fn in_path(program: &str) -> bool {
    env::var_os("PATH")
        .is_some_and(|path| env::split_paths(&path).any(|folder| folder.join(program).is_file()))
}

/// Undoes the escapes every text field may have.
fn unescape(value: &str) -> String {
    let mut result = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            result.push(c);
            continue;
        }
        match chars.next() {
            Some('s') => result.push(' '),
            Some('n') => result.push('\n'),
            Some('t') => result.push('\t'),
            Some('r') => result.push('\r'),
            Some('\\') => result.push('\\'),
            Some(other) => result.extend(['\\', other]),
            None => result.push('\\'),
        }
    }
    result
}

/// Splits an `Exec` line, dropping the codes that stand for files to open.
fn split_command(exec: &str) -> Option<Vec<String>> {
    let mut arguments = Vec::new();
    let mut current: Option<String> = None;
    let mut quoted = false;
    let mut chars = exec.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                quoted = !quoted;
                current.get_or_insert_default();
            }
            '\\' if quoted => current.get_or_insert_default().extend(chars.next()),
            '%' if !quoted => {
                if chars.next() == Some('%') {
                    current.get_or_insert_default().push('%');
                }
            }
            c if c.is_whitespace() && !quoted => arguments.extend(current.take()),
            c => current.get_or_insert_default().push(c),
        }
    }
    arguments.extend(current);
    (!quoted && !arguments.is_empty()).then_some(arguments)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub fn entry(id: &str, text: &str) -> Entry {
        let text = format!("[Desktop Entry]\nType=Application\n{text}");
        Entry::parse(&text, format!("{id}.desktop"), "COSMIC").unwrap()
    }

    #[test]
    fn only_the_main_group_is_read() {
        let steam = entry(
            "steam",
            "Name=Steam\nExec=/usr/bin/steam %U\n[Desktop Action Store]\nName=Store\nName[pt_BR]=Loja",
        );
        assert_eq!(steam.names, ["Steam"]);
        assert_eq!(steam.command().unwrap(), ["/usr/bin/steam"]);
        assert_eq!(steam.program().unwrap(), "steam");
    }

    #[test]
    fn names_prefer_portuguese() {
        let files = entry(
            "files",
            "Name=Files\nName[pt]=Ficheiros\nName[pt_BR]=Arquivos\nExec=files",
        );
        assert_eq!(files.name(), "Arquivos");
    }

    #[test]
    fn hidden_entries_are_skipped() {
        for field in [
            "NoDisplay=true",
            "Hidden=true",
            "OnlyShowIn=GNOME;",
            "NotShowIn=COSMIC;",
        ] {
            let text = format!("[Desktop Entry]\nType=Application\nName=X\nExec=x\n{field}");
            assert_eq!(Entry::parse(&text, "x".into(), "COSMIC"), None, "{field}");
        }
    }

    #[test]
    fn commands_follow_the_quoting_rules() {
        for (exec, expected) in [
            ("spotify --uri=%u", vec!["spotify", "--uri="]),
            (
                r#""/opt/My App/run" --name "a \"b\" $c" %F"#,
                vec!["/opt/My App/run", "--name", r#"a "b" $c"#],
            ),
            ("x --half 50%%", vec!["x", "--half", "50%"]),
            (r#"x """#, vec!["x", ""]),
        ] {
            assert_eq!(split_command(exec).unwrap(), expected, "{exec}");
        }
        assert_eq!(split_command("x \"open"), None);
        assert_eq!(split_command("%U"), None);
    }
}
