use std::sync::LazyLock;

use regex::Regex;

use super::pattern;

/// Removes Markdown syntax, keeping only the words meant to be read.
pub(super) fn strip(raw: &str) -> String {
    static CODE_BLOCK: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?s)```.*?(?:```|$)"));
    static LINK: LazyLock<Regex> = LazyLock::new(|| pattern(r"!?\[([^\]]*)\]\([^)]*\)"));
    static PRODUCT: LazyLock<Regex> = LazyLock::new(|| pattern(r"(\d)\s*\*\s*(\d)"));

    let text = CODE_BLOCK.replace_all(raw, " ");
    let text = LINK.replace_all(&text, "$1");
    let text = PRODUCT.replace_all(&text, "$1 vezes $2");
    join_lines(&text)
        .chars()
        .filter(|c| !matches!(c, '*' | '`'))
        .collect::<String>()
        .replace("~~", "")
}

/// Joins lines, giving headings and list items the pause they have on paper.
fn join_lines(text: &str) -> String {
    static MARKER: LazyLock<Regex> =
        LazyLock::new(|| pattern(r"^\s*(?:#{1,6}\s+|[-*+•]\s+(?:\[[ xX]\]\s+)?|\d{1,2}[.)]\s+)"));
    static QUOTE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s*(?:>\s?)+"));
    static RULE: LazyLock<Regex> = LazyLock::new(|| pattern(r"^[\s|:*_=-]*$"));

    let mut joined = String::with_capacity(text.len());
    for line in text.lines() {
        if RULE.is_match(line) {
            end_sentence(&mut joined);
            continue;
        }
        let line = QUOTE.replace(line, "");
        let content = MARKER.replace(&line, "");
        let is_item = content.len() != line.len();
        if is_item {
            end_sentence(&mut joined);
        }
        joined.push_str(content.trim());
        if is_item {
            end_sentence(&mut joined);
        }
        joined.push(' ');
    }
    joined
}

fn end_sentence(text: &mut String) {
    let trimmed = text.trim_end().len();
    text.truncate(trimmed);
    if text.ends_with(|c: char| c.is_alphanumeric() || matches!(c, '*' | '`' | ')' | '_')) {
        text.push('.');
    }
    text.push(' ');
}
