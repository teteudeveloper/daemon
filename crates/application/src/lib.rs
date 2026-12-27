pub mod agent;
pub mod assistant;
pub mod channels;
mod tools;
mod translation;
pub mod understanding;
pub mod voice;

pub use tools::request;

use regex::Regex;

#[expect(clippy::expect_used)]
fn pattern(source: &str) -> Regex {
    Regex::new(source).expect("fixed pattern must be valid")
}
