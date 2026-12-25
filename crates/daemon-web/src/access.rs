//! Which devices may talk to the assistant.

use std::{
    fs, io,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use ring::{
    digest::{SHA256, digest},
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

/// Without the ones that look alike.
const LETTERS: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const CODE_LENGTH: usize = 8;
const CODE_LASTS: Duration = Duration::from_secs(5 * 60);
/// Guessing one in a trillion has no chance with this few attempts.
const ATTEMPTS: u32 = 5;
const MAX_DEVICES: usize = 20;
const MAX_NAME: usize = 40;

#[derive(Debug, thiserror::Error)]
pub enum AccessError {
    #[error("o código está errado ou venceu; peça outro no computador")]
    WrongCode,
    #[error("não foi possível gerar um código seguro")]
    Random,
    #[error("não foi possível guardar os aparelhos: {0}")]
    Storage(#[from] io::Error),
}

/// A device that was paired. Its key is only kept as a digest, so the file is
/// not enough to get in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Device {
    pub name: String,
    pub since: String,
    digest: String,
}

#[derive(Debug)]
struct Code {
    text: String,
    expires: Instant,
    failures: u32,
}

#[derive(Debug, Clone)]
pub struct Access {
    directory: PathBuf,
    /// There is one at a time, and it works once.
    code: Arc<Mutex<Option<Code>>>,
}

fn random<const N: usize>() -> Result<[u8; N], AccessError> {
    let mut bytes = [0; N];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| AccessError::Random)?;
    Ok(bytes)
}

fn fingerprint(key: &str) -> String {
    BASE64_URL_SAFE_NO_PAD.encode(digest(&SHA256, key.as_bytes()))
}

impl Access {
    /// `directory` is where the devices and the certificate are kept.
    pub fn new(directory: PathBuf) -> Self {
        Self {
            directory,
            code: Arc::default(),
        }
    }

    pub(crate) fn directory(&self) -> &Path {
        &self.directory
    }

    fn file(&self) -> PathBuf {
        self.directory.join("devices.json")
    }

    fn code(&self) -> MutexGuard<'_, Option<Code>> {
        self.code.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// A new code, which replaces the previous one.
    pub fn invite(&self) -> Result<String, AccessError> {
        let text: String = random::<CODE_LENGTH>()?
            .iter()
            .map(|byte| char::from(LETTERS[usize::from(byte % 32)]))
            .collect();
        *self.code() = Some(Code {
            text: text.clone(),
            expires: Instant::now() + CODE_LASTS,
            failures: 0,
        });
        Ok(text)
    }

    /// Exchanges the code for the key of a new device.
    pub fn pair(&self, attempt: &str, name: &str) -> Result<String, AccessError> {
        let attempt: String = attempt
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_uppercase())
            .collect();
        {
            let mut current = self.code();
            let code = current.as_mut().ok_or(AccessError::WrongCode)?;
            let expired = Instant::now() >= code.expires;
            if expired || code.text != attempt {
                code.failures += 1;
                if expired || code.failures >= ATTEMPTS {
                    *current = None;
                }
                return Err(AccessError::WrongCode);
            }
            *current = None;
        }
        let key = BASE64_URL_SAFE_NO_PAD.encode(random::<32>()?);
        let mut devices = self.devices();
        let name: String = name
            .chars()
            .filter(|c| !c.is_control())
            .take(MAX_NAME)
            .collect();
        devices.push(Device {
            name,
            since: OffsetDateTime::now_utc().date().to_string(),
            digest: fingerprint(&key),
        });
        let excess = devices.len().saturating_sub(MAX_DEVICES);
        devices.drain(..excess);
        self.store(&devices)?;
        Ok(key)
    }

    /// Read every time, so that removing them has effect at once.
    pub fn devices(&self) -> Vec<Device> {
        fs::read_to_string(self.file())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub(crate) fn allows(&self, key: &str) -> bool {
        // Comparing digests tells nothing about the key by the time it takes.
        let digest = fingerprint(key);
        self.devices().iter().any(|device| device.digest == digest)
    }

    pub(crate) fn forget(&self, key: &str) -> Result<(), AccessError> {
        let digest = fingerprint(key);
        let mut devices = self.devices();
        devices.retain(|device| device.digest != digest);
        self.store(&devices)
    }

    /// Disconnects every device.
    pub fn forget_all(&self) -> Result<(), AccessError> {
        *self.code() = None;
        match fs::remove_file(self.file()) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    fn store(&self, devices: &[Device]) -> Result<(), AccessError> {
        let text = serde_json::to_string_pretty(devices).map_err(io::Error::from)?;
        write_private(&self.directory, &self.file(), &text)?;
        Ok(())
    }
}

/// Replaces a file at once, readable only by the user.
pub(crate) fn write_private(directory: &Path, file: &Path, text: &str) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(directory)?;
    let temporary = file.with_extension("new");
    let _ = fs::remove_file(&temporary);
    let mut writer = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&temporary)?;
    writer.write_all(text.as_bytes())?;
    writer.sync_all()?;
    fs::rename(temporary, file)
}

#[cfg(test)]
pub(crate) mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    pub(crate) fn access(test: &str) -> Access {
        let directory =
            std::env::temp_dir().join(format!("daemon-web-{test}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&directory);
        Access::new(directory)
    }

    #[test]
    fn a_code_pairs_one_device() {
        let access = access("pair");
        assert!(access.pair("ABCDEFGH", "x").is_err());
        let code = access.invite().unwrap();
        // However it was typed.
        let typed = format!("{}-{}", code[..4].to_lowercase(), &code[4..]);
        let key = access.pair(&typed, "Celular\n").unwrap();
        assert!(access.allows(&key) && !access.allows("outra") && !access.allows(""));
        assert_eq!(access.devices()[0].name, "Celular");
        assert!(access.pair(&code, "outro").is_err());

        let file = fs::read_to_string(access.file()).unwrap();
        assert!(!file.contains(&key));
        let mode = fs::metadata(access.file()).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        access.forget_all().unwrap();
        assert!(!access.allows(&key));
        fs::remove_dir_all(access.directory()).unwrap();
    }

    #[test]
    fn guessing_ends_the_code() {
        let access = access("guess");
        let code = access.invite().unwrap();
        for _ in 0..ATTEMPTS {
            assert!(access.pair("AAAAAAAA", "x").is_err());
        }
        assert!(access.pair(&code, "x").is_err());
    }

    #[test]
    fn a_device_can_leave() {
        let access = access("leave");
        let pair = || access.pair(&access.invite().unwrap(), "x").unwrap();
        let (first, second) = (pair(), pair());
        access.forget(&first).unwrap();
        assert!(!access.allows(&first) && access.allows(&second));
        fs::remove_dir_all(access.directory()).unwrap();
    }
}
