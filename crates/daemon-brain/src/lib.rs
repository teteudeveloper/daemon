//! Understands requests, without executing anything.

pub mod commands;
pub mod controls;
mod numbers;

use regex::Regex;

/// Invariant: the patterns are literals exercised by the tests of each module.
#[expect(clippy::expect_used)]
fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("fixed pattern must be valid")
}
