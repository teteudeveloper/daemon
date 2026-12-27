use std::{
    collections::HashSet,
    env, fs,
    path::{Path, PathBuf},
};

use daemon_domain::text::{fold, similarity};

use super::entry::Entry;
use crate::running::{Identity, is_runtime};

const MIN_SCORE: f64 = 0.75;

#[derive(Debug)]
pub struct Catalog {
    entries: Vec<Entry>,
}

impl Catalog {
    pub fn load() -> Self {
        let desktops = env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
        let mut seen = HashSet::new();
        let mut entries = Vec::new();
        for directory in directories() {
            let mut files = Vec::new();
            collect(&directory, "", &mut files);
            for (path, id) in files {
                if seen.insert(id.clone()) {
                    entries.extend(Entry::read(&path, id, &desktops));
                }
            }
        }
        Self { entries }
    }

    pub fn entries(&self) -> impl Iterator<Item = &Entry> {
        self.entries.iter().filter(|entry| !entry.hidden)
    }

    pub fn by_id(&self, id: &str) -> Option<&Entry> {
        self.entries.iter().find(|entry| entry.id == id)
    }

    pub fn find(&self, asked: &str) -> Option<&Entry> {
        let asked = clean(asked);
        self.entries()
            .map(|entry| (score(entry, &asked), entry))
            .filter(|(score, _)| *score >= MIN_SCORE)
            .max_by(|(a, one), (b, other)| {
                let shorter = other.name().len().cmp(&one.name().len());
                a.total_cmp(b).then(shorter)
            })
            .map(|(_, entry)| entry)
    }

    pub fn identity(&self, entry: &Entry) -> Identity {
        let program = self.exclusive_program(entry);
        let twins = self
            .entries
            .iter()
            .filter(|other| other.id == entry.id || is_twin(entry, other));
        let mut names: Vec<String> = twins
            .map(|twin| twin.id.trim_end_matches(".desktop").to_owned())
            .collect();
        names.extend(self.exclusive_class(entry));
        names.extend(program.clone());
        names.sort();
        names.dedup();
        Identity { names, program }
    }

    fn exclusive_class(&self, entry: &Entry) -> Option<String> {
        let class = entry.window_class.as_ref()?;
        let shared = is_runtime(&fold(class))
            || self.entries.iter().any(|other| {
                other.window_class.as_ref() == Some(class) && other.name() != entry.name()
            });
        (!shared).then(|| class.clone())
    }

    fn exclusive_program(&self, entry: &Entry) -> Option<String> {
        let program = entry.program()?;
        let others = self.entries.iter().any(|other| {
            other.id != entry.id
                && other.program().as_ref() == Some(&program)
                && other.name() != entry.name()
                && (other.is_plain() || !entry.is_plain())
        });
        (!others && !is_runtime(&program)).then_some(program)
    }
}

fn is_twin(entry: &Entry, other: &Entry) -> bool {
    let program = entry.program();
    program.is_some()
        && program == other.program()
        && fold(entry.name()) == fold(other.name())
        && program.is_none_or(|program| !is_runtime(&program))
}

fn directories() -> Vec<PathBuf> {
    let home = env::var_os("HOME").map(PathBuf::from).unwrap_or_default();
    let data =
        env::var_os("XDG_DATA_HOME").map_or_else(|| home.join(".local/share"), PathBuf::from);
    let mut directories = vec![data.join("applications")];
    if let Some(listed) = env::var_os("XDG_DATA_DIRS") {
        directories.extend(env::split_paths(&listed).map(|path| path.join("applications")));
    }
    directories.extend([
        home.join(".local/share/flatpak/exports/share/applications"),
        PathBuf::from("/var/lib/flatpak/exports/share/applications"),
        PathBuf::from("/usr/local/share/applications"),
        PathBuf::from("/usr/share/applications"),
    ]);
    directories
}

fn collect(directory: &Path, prefix: &str, files: &mut Vec<(PathBuf, String)>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let id = format!("{prefix}{}", entry.file_name().to_string_lossy());
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            collect(&path, &format!("{id}-"), files);
        } else if id.ends_with(".desktop") {
            files.push((path, id));
        }
    }
}

fn clean(asked: &str) -> String {
    let folded = fold(asked);
    let words = folded.split(' ').filter(|word| {
        !matches!(
            *word,
            "o" | "a" | "do" | "da" | "de" | "aplicativo" | "app" | "programa" | "jogo"
        )
    });
    words.collect::<Vec<_>>().join(" ")
}

fn score(entry: &Entry, asked: &str) -> f64 {
    if asked.is_empty() {
        return 0.0;
    }
    let best = |names: &[String], weight: f64| {
        names
            .iter()
            .map(|name| score_name(&clean(name), asked) * weight)
            .fold(0.0, f64::max)
    };
    let keyword = entry.keywords.iter().any(|word| fold(word) == asked);
    best(&entry.names, 1.0)
        .max(best(&entry.generic_names, 0.92))
        .max(if keyword { 0.8 } else { 0.0 })
}

fn score_name(name: &str, asked: &str) -> f64 {
    if name == asked || initials(name).iter().any(|short| short == asked) {
        return 1.0;
    }
    let words: Vec<&str> = name.split(' ').collect();
    if asked.split(' ').all(|word| words.contains(&word)) {
        return 0.95;
    }
    similarity(&by_sound(name), &by_sound(asked)) * 0.95
}

fn by_sound(text: &str) -> String {
    [
        (" ", ""),
        ("ai", "y"),
        ("ph", "f"),
        ("k", "c"),
        ("oo", "u"),
        ("ee", "i"),
    ]
    .iter()
    .fold(text.to_owned(), |text, (from, to)| text.replace(from, to))
}

fn initials(name: &str) -> Vec<String> {
    let words: Vec<&str> = name.split(' ').collect();
    (2..=words.len())
        .map(|count| {
            let short: String = words[..count]
                .iter()
                .filter_map(|word| word.chars().next())
                .collect();
            let mut parts = vec![short.as_str()];
            parts.extend(&words[count..]);
            parts.join(" ")
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{super::entry::tests::entry, *};

    fn catalog() -> Catalog {
        Catalog {
            entries: vec![
                entry("spotify", "Name=Spotify\nExec=spotify --uri=%u"),
                entry(
                    "google-chrome",
                    "Name=Google Chrome\nGenericName[pt_BR]=Navegador da Internet\nExec=/usr/bin/google-chrome-stable %U",
                ),
                entry(
                    "com.google.Chrome",
                    "Name=Google Chrome\nNoDisplay=true\nExec=/usr/bin/google-chrome-stable %U",
                ),
                entry(
                    "visual-studio-code-electron",
                    "Name=Visual Studio Code\nStartupWMClass=Code\nExec=/usr/bin/visual-studio-code-electron %F",
                ),
                entry(
                    "term",
                    "Name=COSMIC Terminal\nName[pt_BR]=Terminal\nExec=cosmic-term",
                ),
                entry("steam", "Name=Steam\nExec=/usr/bin/steam %U"),
                entry(
                    "Brawlhalla",
                    "Name=Brawlhalla\nExec=steam steam://rungameid/291550",
                ),
                entry(
                    "sober",
                    "Name=Sober\nExec=/usr/bin/flatpak run org.vinegarhq.Sober",
                ),
            ],
        }
    }

    #[test]
    fn applications_are_found_by_what_people_say() {
        let catalog = catalog();
        for (asked, id) in [
            ("Spotify.", "spotify"),
            ("o spoti fai", "spotify"),
            ("chrome", "google-chrome"),
            ("google", "google-chrome"),
            ("navegador da internet", "google-chrome"),
            ("VS Code", "visual-studio-code-electron"),
            ("visual studio", "visual-studio-code-electron"),
            ("terminal", "term"),
            ("cosmic terminal", "term"),
            ("jogo Brawlhala", "Brawlhalla"),
        ] {
            let found = catalog.find(asked).map(|entry| entry.id.as_str());
            assert_eq!(found, Some(format!("{id}.desktop").as_str()), "{asked}");
        }
        for asked in ["", "o", "janela", "porta", "photoshop"] {
            assert_eq!(catalog.find(asked), None, "{asked}");
        }
    }

    #[test]
    fn shared_programs_identify_no_application() {
        let catalog = catalog();
        let program = |id: &str| {
            let entry = catalog.by_id(&format!("{id}.desktop")).unwrap();
            catalog.identity(entry).program
        };
        assert_eq!(program("spotify").as_deref(), Some("spotify"));
        assert_eq!(program("steam").as_deref(), Some("steam"));
        for shared in ["Brawlhalla", "sober"] {
            assert_eq!(program(shared), None, "{shared}");
        }
    }

    #[test]
    fn every_name_a_window_may_register_is_known() {
        let catalog = catalog();
        let names = |id: &str| {
            let entry = catalog.by_id(&format!("{id}.desktop")).unwrap();
            catalog.identity(entry).names
        };
        assert!(names("google-chrome").contains(&"com.google.Chrome".to_owned()));
        assert!(names("visual-studio-code-electron").contains(&"Code".to_owned()));
        assert!(!names("steam").contains(&"Brawlhalla".to_owned()));
    }
}
