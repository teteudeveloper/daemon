use daemon_domain::audio::AudioClip;
use daemon_ipc::ControlCommand;
use tokio::sync::{mpsc, oneshot};

#[derive(Debug)]
pub struct RemoteRequest {
    pub input: RemoteInput,
    pub continues: bool,
    pub reply: mpsc::Sender<RemoteEvent>,
}

#[derive(Debug)]
pub enum RemoteInput {
    Text(String),
    Speech(AudioClip),
}

#[derive(Debug, Clone, PartialEq)]
pub enum RemoteEvent {
    Heard(String),
    Say(String),
    Audio(AudioClip),
    Silence,
    Done { confirm_seconds: Option<u64> },
}

pub type ControlRequest = (ControlCommand, oneshot::Sender<()>);
