use std::{
    cmp::Ordering,
    fs,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use daemon_domain::text::{fold, similarity};
use serde::Deserialize;

use super::Boundaries;

/// Enough for a large home folder; a partial answer is better than none.
const MAX_TIME: Duration = Duration::from_secs(4);
const MAX_MATCHES: usize = 1_000;
const MIN_SIMILARITY: f64 = 0.8;

/// Folders with many files that nobody looks for by name.
const GENERATED: &[&str] = &["__pycache__", "node_modules", "target", "venv"];

/// Said along with a name, but not part of it.
const FILLER: &[&str] = &[
    "a",
    "as",
    "arquivo",
    "arquivos",
    "chamada",
    "chamado",
    "com",
    "da",
    "das",
    "de",
    "do",
    "dos",
    "documento",
    "e",
    "em",
    "meu",
    "meus",
    "minha",
    "minhas",
    "na",
    "no",
    "nome",
    "o",
    "os",
    "pasta",
    "ponto",
    "um",
    "uma",
];

/// Ask for the last one that was changed, among all that match.
const NEWEST: &[&str] = &[
    "recente", "recentes", "ultima", "ultimas", "ultimo", "ultimos",
];

/// Kinds of file, as people call them.
const TYPES: &[(&str, &[&str])] = &[
    ("audio", &["flac", "m4a", "mp3", "ogg", "opus", "wav"]),
    ("apresentacao", &["key", "odp", "ppt", "pptx"]),
    ("foto", &["heic", "jpeg", "jpg", "png", "webp"]),
    (
        "imagem",
        &["gif", "heic", "jpeg", "jpg", "png", "svg", "webp"],
    ),
    ("musica", &["flac", "m4a", "mp3", "ogg", "opus"]),
    ("planilha", &["csv", "ods", "xls", "xlsx"]),
    ("texto", &["doc", "docx", "md", "odt", "txt"]),
    ("video", &["avi", "mkv", "mov", "mp4", "webm"]),
    ("word", &["doc", "docx"]),
    ("excel", &["xls", "xlsx"]),
    ("pdf", &["pdf"]),
];

/// Standard folders have English names in many systems.
const FOLDERS: &[(&str, &str)] = &[
    ("area de trabalho", "Desktop"),
    ("documentos", "Documents"),
    ("imagens", "Pictures"),
    ("fotos", "Pictures"),
    ("musicas", "Music"),
    ("videos", "Videos"),
    ("downloads", "Downloads"),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    #[default]
    Any,
    File,
    Folder,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Match {
    pub path: PathBuf,
    pub score: f64,
    modified: SystemTime,
}

/// What was asked, prepared for comparison.
struct Wanted {
    words: Vec<String>,
    extensions: Vec<&'static str>,
    newest: bool,
}

impl Wanted {
    fn new(query: &str) -> Self {
        let mut wanted = Self {
            words: Vec::new(),
            extensions: Vec::new(),
            newest: false,
        };
        let folded = fold(query);
        for word in folded.replace("mais recente", "recente").split(' ') {
            if NEWEST.contains(&word) {
                wanted.newest = true;
                continue;
            }
            match TYPES.iter().find(|(name, _)| *name == word) {
                Some((_, extensions)) => wanted.extensions.extend(*extensions),
                None if word.is_empty() || FILLER.contains(&word) => {}
                None => wanted.words.push(word.to_owned()),
            }
        }
        wanted
    }

    /// How well a name matches, from 0 to 1.
    fn score(&self, path: &Path, is_folder: bool) -> f64 {
        let text =
            |part: Option<&std::ffi::OsStr>| fold(&part.unwrap_or_default().to_string_lossy());
        let extension = text(path.extension());
        let typed = self.extensions.contains(&extension.as_str());
        if !self.extensions.is_empty() && (is_folder || !typed) {
            return 0.0;
        }
        if self.words.is_empty() {
            return if typed { 0.9 } else { 0.0 };
        }
        let name = if is_folder {
            text(path.file_name())
        } else {
            text(path.file_stem())
        };
        // "relatório txt" may be the name and the extension.
        let mut words = self.words.as_slice();
        if let [rest @ .., last] = words
            && !rest.is_empty()
            && !is_folder
            && *last == extension
        {
            words = rest;
        }
        let asked = words.join(" ");
        let have: Vec<&str> = name.split(' ').collect();
        let meaningful: Vec<&str> = have
            .iter()
            .copied()
            .filter(|word| !FILLER.contains(word))
            .collect();
        if name == asked || meaningful.join(" ") == asked {
            1.0
        } else if words.iter().all(|word| have.contains(&word.as_str())) {
            0.9
        } else {
            let close = similarity(&meaningful.concat(), &words.concat());
            if close >= MIN_SIMILARITY {
                close * 0.85
            } else {
                0.0
            }
        }
    }
}

/// Whether the request itself says which one of several matches it wants.
pub fn asks_for_newest(query: &str) -> bool {
    Wanted::new(query).newest
}

/// Matches from best to worst; among equals, the most recent comes first.
///
/// Hidden items and links are left out, so the search cannot leave the
/// permitted folders.
pub fn search(boundaries: &Boundaries, query: &str, kind: Kind) -> Vec<Match> {
    if let Some(path) = exact(boundaries, query, kind) {
        return vec![Match {
            path,
            score: 1.0,
            modified: SystemTime::UNIX_EPOCH,
        }];
    }
    let wanted = Wanted::new(query);
    let deadline = Instant::now() + MAX_TIME;
    let mut matches = Vec::new();
    let mut folders: Vec<PathBuf> = boundaries.roots().to_vec();
    while let Some(folder) = folders.pop() {
        if Instant::now() >= deadline || matches.len() >= MAX_MATCHES {
            break;
        }
        let Ok(entries) = fs::read_dir(&folder) else {
            continue;
        };
        for entry in entries.flatten() {
            let file_name = entry.file_name();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            let path = entry.path();
            if file_name.as_encoded_bytes().starts_with(b".")
                || file_type.is_symlink()
                || boundaries.is_excluded(&path)
            {
                continue;
            }
            let is_folder = file_type.is_dir();
            if is_folder && !GENERATED.iter().any(|name| file_name == *name) {
                folders.push(path.clone());
            }
            let fits = match kind {
                Kind::Any => true,
                Kind::File => !is_folder,
                Kind::Folder => is_folder,
            };
            let score = if fits {
                wanted.score(&path, is_folder)
            } else {
                0.0
            };
            if score > 0.0 {
                let modified = entry
                    .metadata()
                    .and_then(|data| data.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH);
                matches.push(Match {
                    path,
                    score,
                    modified,
                });
            }
        }
    }
    matches.sort_by(|a, b| {
        let score = if wanted.newest {
            Ordering::Equal
        } else {
            b.score.total_cmp(&a.score)
        };
        score
            .then_with(|| b.modified.cmp(&a.modified))
            .then_with(|| a.path.cmp(&b.path))
    });
    matches
}

/// A full path, or one of the standard folders.
fn exact(boundaries: &Boundaries, query: &str, kind: Kind) -> Option<PathBuf> {
    let query = query.trim();
    let path = if query.starts_with('/') {
        PathBuf::from(query)
    } else if let Some(rest) = query.strip_prefix("~/") {
        boundaries.home().join(rest)
    } else {
        if kind == Kind::File {
            return None;
        }
        let folded = fold(query);
        let name = folded.strip_prefix("pasta ").unwrap_or(&folded);
        let (_, standard) = FOLDERS.iter().find(|(spoken, _)| *spoken == name)?;
        boundaries.home().join(standard)
    };
    (path.exists() && boundaries.permits(&path)).then_some(path)
}
