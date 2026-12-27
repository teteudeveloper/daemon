use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone)]
pub struct Boundaries {
    allowed: Vec<PathBuf>,
    excluded: Vec<PathBuf>,
    home: PathBuf,
}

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

fn real(path: &Path) -> PathBuf {
    fs::canonicalize(path).unwrap_or_else(|_| path.to_owned())
}

impl Boundaries {
    pub fn new(allowed: &[PathBuf], excluded: &[PathBuf], home: &Path) -> Self {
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

    pub fn permits(&self, path: &Path) -> bool {
        let actual = match (path.parent(), path.file_name()) {
            (Some(parent), Some(name)) => match fs::canonicalize(parent) {
                Ok(parent) => parent.join(name),
                Err(_) => return false,
            },
            _ => return false,
        };
        [actual.clone(), real(&actual)].iter().all(|path| {
            self.allowed.iter().any(|root| path.starts_with(root)) && !self.is_excluded(path)
        })
    }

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
