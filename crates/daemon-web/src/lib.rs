//! Lets other devices in the same network talk to the assistant, through a page.
//!
//! Whoever gets in can control the computer. So the connection is encrypted,
//! only local addresses are served, and each device is paired with a code that
//! the computer itself shows.

mod access;
mod address;
mod certificate;
mod connect;
mod server;

pub use access::{Access, AccessError, Device};
pub use connect::Invitation;
pub use server::{Remote, Server, bind};

use daemon_domain::audio::AudioClip;
use daemon_ipc::ControlCommand;
use tokio::sync::{mpsc, oneshot};

/// What someone asked from another device.
#[derive(Debug)]
pub struct RemoteRequest {
    pub input: RemoteInput,
    /// It completes the previous one, which was given up before the answer.
    pub continues: bool,
    /// Where the answer goes, piece by piece.
    pub reply: mpsc::Sender<RemoteEvent>,
}

#[derive(Debug)]
pub enum RemoteInput {
    Text(String),
    /// At 16 kHz.
    Speech(AudioClip),
}

#[derive(Debug, Clone, PartialEq)]
pub enum RemoteEvent {
    /// What was understood.
    Heard(String),
    /// What is about to be spoken.
    Say(String),
    Audio(AudioClip),
    /// Whatever is still playing should not go on.
    Silence,
    /// The answer is complete. With the seconds left to confirm an action, if
    /// it ended in a question.
    Done {
        confirm_seconds: Option<u64>,
    },
}

/// A command for the running service, and where to report that it was done.
pub type ControlRequest = (ControlCommand, oneshot::Sender<()>);
