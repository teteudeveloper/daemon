//! The services that are asked, all of them open to programs and free of keys.

use std::sync::LazyLock;

use daemon_domain::text::fold;
use regex::Regex;
use serde::Deserialize;
use serde_json::{Value, json};

use super::text::{pattern, plain};

const LONGEST: usize = 700;

/// Newest first is not guaranteed, so each one carries its date.
pub(super) fn news(feed: &str) -> Vec<Value> {
    static ITEM: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?s)<item>(.*?)</item>"));
    ITEM.captures_iter(feed)
        .map(|item| {
            let date = field(&item[1], "pubDate");
            json!({
                "news": field(&item[1], "title"),
                // "Fri, 25 Dec 2026 10:55:12 GMT"
                "date": date.get(5..16).unwrap_or(&date),
            })
        })
        .collect()
}

fn field(item: &str, name: &str) -> String {
    let value = item
        .split_once(&format!("<{name}>"))
        .and_then(|(_, rest)| rest.split_once(&format!("</{name}>")))
        .map_or("", |(value, _)| value);
    // Once for the feed, and once for the page inside it.
    plain(&plain(value))
}

pub(super) fn encyclopedia(answer: &str) -> Vec<Value> {
    #[derive(Deserialize)]
    struct Page {
        index: u32,
        title: String,
        #[serde(default)]
        extract: String,
    }
    let Ok(mut answer) = serde_json::from_str::<Value>(answer) else {
        return Vec::new();
    };
    let Value::Object(pages) = answer["query"]["pages"].take() else {
        return Vec::new();
    };
    let mut pages: Vec<Page> = pages
        .into_iter()
        .filter_map(|(_, page)| Page::deserialize(page).ok())
        .filter(|page| !page.extract.trim().is_empty())
        .collect();
    pages.sort_by_key(|page| page.index);
    pages
        .into_iter()
        .map(|page| {
            let text: String = page.extract.chars().take(LONGEST).collect();
            json!({ "wikipedia": page.title, "text": text })
        })
        .collect()
}

/// The pairs that a question about money needs.
pub(super) fn currencies(query: &str) -> Option<String> {
    let query = fold(query);
    let pairs: Vec<&str> = [
        ("dolar", "USD-BRL"),
        ("euro", "EUR-BRL"),
        ("libra", "GBP-BRL"),
        ("peso", "ARS-BRL"),
        ("iene", "JPY-BRL"),
        ("bitcoin", "BTC-BRL"),
        ("ethereum", "ETH-BRL"),
    ]
    .into_iter()
    .filter(|(name, _)| {
        query
            .split(' ')
            .any(|word| word.trim_end_matches('s') == *name || word == *name)
    })
    .map(|(_, pair)| pair)
    .collect();
    (!pairs.is_empty()).then(|| pairs.join(","))
}

pub(super) fn rates(answer: &str) -> Vec<Value> {
    let Ok(Value::Object(rates)) = serde_json::from_str::<Value>(answer) else {
        return Vec::new();
    };
    rates
        .into_iter()
        .filter_map(|(_, rate)| {
            let value: f64 = rate["bid"].as_str()?.parse().ok()?;
            let change: f64 = rate["pctChange"].as_str()?.parse().ok()?;
            Some(json!({
                "rate": rate["name"],
                "value": format!("R$ {value:.2}").replace('.', ","),
                "change": format!("{change:.2}%").replace('.', ","),
                "date": rate["create_date"],
            }))
        })
        .collect()
}

/// How a program is known there, if the question is about its version.
pub(super) fn software(query: &str) -> Option<String> {
    let folded = fold(query);
    if !folded
        .split(' ')
        .any(|word| word == "versao" || word == "versoes")
    {
        return None;
    }
    let name: Vec<String> = topic(query)
        .split_whitespace()
        .map(|word| fold(word).replace([' ', '.'], ""))
        .collect();
    let name = name.join("-");
    let known = match name.as_str() {
        "node" | "node-js" => "nodejs",
        "next" | "next-js" => "nextjs",
        "postgres" => "postgresql",
        "vue-js" => "vue",
        "docker" => "docker-engine",
        other => other,
    };
    // It becomes part of an address.
    let is_plain = known.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    (is_plain && !known.is_empty()).then(|| known.to_owned())
}

pub(super) fn version(name: &str, answer: &str) -> Vec<Value> {
    let Ok(cycles) = serde_json::from_str::<Vec<Value>>(answer) else {
        return Vec::new();
    };
    let Some(newest) = cycles.first() else {
        return Vec::new();
    };
    vec![json!({
        "software": name,
        "latest_version": newest["latest"],
        "released": newest["latestReleaseDate"],
    })]
}

/// The subject of a question, without the words that only ask.
pub(super) fn topic(query: &str) -> String {
    const ASKING: &str = "a o as os e um uma do da de dos das no na nos nas em ao pra para por com \
        que qual quais quem quando onde quanto quantos como sobre me fala fale conta diz diga ver \
        sabe saber pesquisa procura busca noticia noticias novidade novidades manchete manchetes \
        ultima ultimas ultimo principais aconteceu acontecendo rolando esta estao ta tao foi e sao \
        hoje agora dia tem alguma recente recentes mais nova novo atual versao versoes custa \
        custando valendo la ai mundo";
    let names_an_event = fold(query).contains("copa do mundo");
    query
        .split_whitespace()
        .filter(|word| {
            let word = fold(word);
            let word = word.trim();
            (names_an_event && word == "mundo")
                || !ASKING.split_whitespace().any(|asking| asking == word)
        })
        .map(|word| word.trim_matches(|c: char| !c.is_alphanumeric()))
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn news_are_read() {
        let feed = "<title>Feed</title><item><title>Papa fala &amp;amp; reza - G1</title>\
            <pubDate>Fri, 25 Dec 2026 10:55:12 GMT</pubDate></item>";
        assert_eq!(
            news(feed),
            [json!({ "news": "Papa fala & reza - G1", "date": "25 Dec 2026" })]
        );
        assert!(news("<html>erro</html>").is_empty());
    }

    #[test]
    fn articles_come_in_order() {
        let answer = r#"{"query":{"pages":{
            "1":{"index":2,"title":"B","extract":"b"},
            "2":{"index":1,"title":"A","extract":"a"},
            "3":{"index":3,"title":"C"}}}}"#;
        assert_eq!(
            encyclopedia(answer),
            [
                json!({ "wikipedia": "A", "text": "a" }),
                json!({ "wikipedia": "B", "text": "b" })
            ]
        );
        assert!(encyclopedia("{}").is_empty());
    }

    #[test]
    fn rates_are_read() {
        assert_eq!(currencies("Quanto tá o dólar?").as_deref(), Some("USD-BRL"));
        assert_eq!(
            currencies("dólar e euro hoje").as_deref(),
            Some("USD-BRL,EUR-BRL")
        );
        assert_eq!(currencies("Europa"), None);
        let answer = r#"{"USDBRL":{"name":"Dólar/Real","bid":"5.6487","pctChange":"0.06","create_date":"2026-12-24"}}"#;
        assert_eq!(rates(answer)[0]["value"], "R$ 5,65");
    }

    #[test]
    fn versions_are_read() {
        assert_eq!(
            software("Qual a versão mais recente do Laravel").as_deref(),
            Some("laravel")
        );
        assert_eq!(
            software("última versão do Next.js?").as_deref(),
            Some("nextjs")
        );
        assert_eq!(software("Laravel"), None);
        let answer = r#"[{"latest":"13.49.0","latestReleaseDate":"2026-12-22"},{"latest":"12.0"}]"#;
        assert_eq!(version("laravel", answer)[0]["latest_version"], "13.49.0");
        assert!(version("x", "nada").is_empty());
    }

    #[test]
    fn the_subject_is_found() {
        assert_eq!(topic("Quais são as notícias de hoje?"), "");
        assert_eq!(
            topic("últimas notícias sobre inteligência artificial"),
            "inteligência artificial"
        );
        assert_eq!(
            topic("Quem ganhou a Copa do Mundo de 2026?"),
            "ganhou Copa Mundo 2026"
        );
    }
}
