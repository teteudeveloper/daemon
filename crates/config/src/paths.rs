use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
};

const APP_DIR: &str = "daemon";

/// Where the assistant keeps its files, following the XDG standard.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XdgPaths {
    home: PathBuf,
    config_dir: PathBuf,
    data_dir: PathBuf,
    runtime_dir: PathBuf,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a variável HOME não aponta para uma pasta absoluta")]
pub struct HomeNotFound;

impl XdgPaths {
    pub fn from_env() -> Result<Self, HomeNotFound> {
        Self::resolve(|name| env::var_os(name))
    }

    /// Takes the lookup as a parameter so tests need not touch the environment.
    pub fn resolve(lookup: impl Fn(&str) -> Option<OsString>) -> Result<Self, HomeNotFound> {
        // The XDG standard says relative values must be ignored.
        let absolute = |name: &str| {
            lookup(name)
                .map(PathBuf::from)
                .filter(|path| path.is_absolute())
        };
        let home = absolute("HOME").ok_or(HomeNotFound)?;
        let config = absolute("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let data = absolute("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
        // Every systemd session has a runtime directory; the fallback is for others.
        let runtime = absolute("XDG_RUNTIME_DIR").unwrap_or_else(|| data.join(APP_DIR));
        Ok(Self {
            runtime_dir: runtime.join(APP_DIR),
            config_dir: config.join(APP_DIR),
            data_dir: data.join(APP_DIR),
            home,
        })
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn config_dir(&self) -> &Path {
        &self.config_dir
    }

    pub fn data_dir(&self) -> &Path {
        &self.data_dir
    }

    /// Where the running service can be reached.
    /// For what only exists while the service runs.
    pub fn runtime_dir(&self) -> PathBuf {
        self.runtime_dir.clone()
    }

    pub fn control_socket(&self) -> PathBuf {
        self.runtime_dir.join("control.sock")
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("daemon.toml")
    }

    pub fn pronunciation_file(&self) -> PathBuf {
        self.config_dir.join("pronunciation.toml")
    }

    /// What the user wants the assistant to know about them, in plain text.
    pub fn profile_file(&self) -> PathBuf {
        self.config_dir.join("profile.md")
    }

    /// Exists while the user wants the microphone off.
    pub fn muted_file(&self) -> PathBuf {
        self.data_dir.join("muted")
    }

    /// The record of the actions executed.
    pub fn audit_file(&self) -> PathBuf {
        self.data_dir.join("audit.jsonl")
    }

    /// Memories and conversations.
    /// The certificate and the devices that may connect.
    pub fn remote_dir(&self) -> PathBuf {
        self.data_dir.join("remote")
    }

    pub fn memory_file(&self) -> PathBuf {
        self.data_dir.join("memory.db")
    }

    pub fn models_dir(&self) -> PathBuf {
        self.data_dir.join("models")
    }
}

/// Expands a leading `~`. Entries are validated beforehand, see `validate`.
pub(crate) fn expand_home(entry: &str, home: &Path) -> PathBuf {
    match entry.strip_prefix('~') {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(entry),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_xdg_and_ignores_relative_values() {
        let paths = XdgPaths::resolve(|name| match name {
            "HOME" => Some("/home/x".into()),
            "XDG_CONFIG_HOME" => Some("/cfg".into()),
            "XDG_DATA_HOME" => Some("relative".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(paths.config_file(), Path::new("/cfg/daemon/daemon.toml"));
        assert_eq!(paths.data_dir(), Path::new("/home/x/.local/share/daemon"));
        assert_eq!(XdgPaths::resolve(|_| None), Err(HomeNotFound));
    }

    #[test]
    fn expands_the_home_directory() {
        let home = Path::new("/home/x");
        assert_eq!(expand_home("~", home), home);
        assert_eq!(expand_home("~/docs", home), home.join("docs"));
        assert_eq!(expand_home("/mnt", home), Path::new("/mnt"));
    }
}
