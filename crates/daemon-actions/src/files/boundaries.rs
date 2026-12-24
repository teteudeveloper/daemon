use std::{
    fs,
    path::{Path, PathBuf},
};

/// Folders the tools may touch, and the ones inside them that they may not.
#[derive(Debug, Clone)]
pub struct Boundaries {
    allowed: Vec<PathBuf>,
    excluded: Vec<PathBuf>,
    home: PathBuf,
}

/// Folders every desktop expects to find in the user's home.
const STANDARD_FOLDERS: &[&str] = &[
    "Desktop",
    "Documents",
    "Downloads",
    "Music",
    "Pictures",
    "Public",
    "Templates",
    "Videos",
    "Área de trabalho",
    "Documentos",
    "Imagens",
    "Modelos",
    "Música",
    "Músicas",
    "Público",
    "Vídeos",
];

/// Resolves links, or keeps the path if it does not exist.
fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

impl Boundaries {
    pub fn new(allowed: &[PathBuf], excluded: &[PathBuf], home: &Path) -> Self {
        // An excluded folder counts both by its name and by what it links to.
        let excluded = excluded
            .iter()
            .flat_map(|path| [path.clone(), real(path)])
            .collect();
        Self {
            allowed: allowed.iter().map(|path| real(path)).collect(),
            excluded,
            home: real(home),
        }
    }

    pub fn roots(&self) -> &[PathBuf] {
        &self.allowed
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn is_root(&self, path: &Path) -> bool {
        self.allowed.iter().any(|root| root == path)
    }

    pub fn is_excluded(&self, path: &Path) -> bool {
        self.excluded.iter().any(|folder| path.starts_with(folder))
    }

    /// Whether the item is really inside, wherever its folder's links lead.
    /// The item itself is not followed, since it is the link that would move.
    pub fn permits(&self, path: &Path) -> bool {
        let actual = match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => match fs::canonicalize(parent) {
                Ok(parent) => parent.join(name),
                Err(_) => return false,
            },
            _ => return false,
        };
        // Opening follows the link, so its destination must be allowed too.
        [actual.clone(), real(&actual)].iter().all(|path| {
            self.allowed.iter().any(|root| path.starts_with(root)) && !self.is_excluded(path)
        })
    }

    /// Items that would break something, or take a protected folder along.
    pub fn is_essential(&self, path: &Path) -> bool {
        let holds = |inner: &PathBuf| inner.starts_with(path);
        let standard = path.parent() == Some(self.home.as_path())
            && path.file_name().is_some_and(|name| {
                STANDARD_FOLDERS
                    .iter()
                    .any(|standard| name == std::ffi::OsStr::new(standard))
            });
        standard || self.allowed.iter().any(holds) || self.excluded.iter().any(holds)
    }
}
