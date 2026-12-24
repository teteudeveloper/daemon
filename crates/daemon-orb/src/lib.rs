//! Two eyes in a corner of the screen, showing what the assistant is doing.
//!
//! It is a separate program, so that the assistant keeps working if this fails.

mod actor;
pub mod eyes;
mod stage;
mod wayland;
mod x11;

pub use actor::run;
