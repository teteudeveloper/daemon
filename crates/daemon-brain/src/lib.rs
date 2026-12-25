//! Understands requests, without executing anything.

pub mod agent;
mod claims;
pub mod commands;
pub mod controls;
pub mod ending;
pub mod history;
pub mod noise;
mod numbers;
mod ollama;
pub mod prompt;
pub mod remember;
pub mod research;
mod schema;
mod sentences;

pub use ollama::Ollama;

use regex::Regex;

/// Invariant: the patterns are literals exercised by the tests of each module.
#[expect(clippy::expect_used)]
fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("fixed pattern must be valid")
}
