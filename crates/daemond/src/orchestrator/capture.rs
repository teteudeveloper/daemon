//! The microphone, as the user left it: on or off.

use std::{
    fs, io,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use daemon_domain::listening::{AudioInput, InputMode, UtteranceId};
use daemon_ipc::Status;
use tokio::sync::watch;
use tracing::{info, warn};

/// While it is off, nothing the assistant does turns it on again.
pub(super) struct Capture {
    input: Arc<dyn AudioInput>,
    status: Arc<watch::Sender<Status>>,
    muted: AtomicBool,
    /// Someone is talking from another device.
    suspended: AtomicBool,
    /// Exists while it is off, so that it stays so when the computer restarts.
    file: PathBuf,
}

impl Capture {
    pub fn new(
        input: Arc<dyn AudioInput>,
        status: Arc<watch::Sender<Status>>,
        file: PathBuf,
    ) -> Self {
        let capture = Self {
            input,
            status,
            muted: AtomicBool::new(file.exists()),
            suspended: AtomicBool::default(),
            file,
        };
        if capture.is_muted() {
            capture.input.set_mode(InputMode::Released);
            capture.publish();
        }
        capture
    }

    pub fn is_muted(&self) -> bool {
        self.muted.load(Ordering::Relaxed)
    }

    pub fn set_mode(&self, mode: InputMode) {
        if !self.is_muted() && !self.suspended.load(Ordering::Relaxed) {
            self.input.set_mode(mode);
        }
    }

    /// Hears nothing until it is resumed.
    pub fn suspend(&self) {
        self.set_mode(InputMode::Paused);
        self.suspended.store(true, Ordering::Relaxed);
    }

    pub fn resume(&self, mode: InputMode) {
        self.suspended.store(false, Ordering::Relaxed);
        self.set_mode(mode);
    }

    pub fn set_patience(&self, patience: Duration) {
        self.input.set_patience(patience);
    }

    /// Ends an utterance after a given silence, from wherever its words are read.
    pub fn conclusion(&self, id: UtteranceId) -> impl FnOnce(Duration) + Send + use<> {
        let input = Arc::clone(&self.input);
        move |after| input.conclude(id, after)
    }

    pub fn discard(&self, id: UtteranceId) {
        self.input.discard(id);
    }

    /// Only stops hearing: what was already asked is still answered.
    pub fn mute(&self) {
        info!("microphone released");
        self.muted.store(true, Ordering::Relaxed);
        self.input.set_mode(InputMode::Released);
        self.publish();
        if let Err(error) = fs::write(&self.file, "") {
            warn!(%error, "could not remember that the microphone is off");
        }
    }

    pub fn unmute(&self, mode: InputMode) {
        info!("listening again");
        self.muted.store(false, Ordering::Relaxed);
        self.set_mode(mode);
        self.publish();
        if let Err(error) = fs::remove_file(&self.file)
            && error.kind() != io::ErrorKind::NotFound
        {
            warn!(%error, "could not forget that the microphone was off");
        }
    }

    fn publish(&self) {
        let muted = self.is_muted();
        self.status.send_modify(|status| status.muted = muted);
    }
}
