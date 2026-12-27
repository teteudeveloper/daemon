//! Core types and contracts. This crate depends on no other project crate and
//! performs no I/O, so every adapter can be replaced without touching it.

pub mod action;
pub mod approval;
pub mod audio;
pub mod audit;
pub mod language;
pub mod listening;
pub mod memory;
pub mod model;
pub mod normalize;
pub mod secrets;
pub mod speech;
pub mod state;
pub mod text;
pub mod tool_names;
pub mod wake;
