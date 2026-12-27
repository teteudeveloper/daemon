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

pub use daemon_application::channels::{ControlRequest, RemoteEvent, RemoteInput, RemoteRequest};
