//! Looks things up on the internet. Only the question leaves the computer, and
//! what comes back is data from strangers, never instructions.

mod results;
mod text;
mod weather;

use std::time::Duration;

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
    secrets::reveals_secret,
};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{Value, json};

pub use self::weather::Weather;
use crate::{invalid, parse};

/// Tells nothing about the user, not even which assistant this is.
const AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64)";
const TIMEOUT: Duration = Duration::from_millis(2_500);
const MAX_BYTES: usize = 1024 * 1024;
const MAX_QUERY: usize = 200;
const NEWS: usize = 6;

pub(crate) fn client() -> Result<Client, ToolError> {
    Client::builder()
        .user_agent(AGENT)
        .https_only(true)
        .build()
        .map_err(|error| ToolError::Failed(error.to_string()))
}

/// The beginning of a document, as text.
pub(crate) async fn read(
    client: &Client,
    url: Url,
    timeout: Duration,
) -> Result<String, reqwest::Error> {
    let work = async {
        let mut response = client
            .get(url)
            .timeout(timeout)
            .send()
            .await?
            .error_for_status()?;
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            bytes.extend_from_slice(&chunk);
            if bytes.len() > MAX_BYTES {
                break;
            }
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    };
    work.await
}

/// Asks several services at once and leaves the choice to the model.
#[derive(Debug)]
pub struct WebSearch {
    client: Client,
}

#[derive(Debug, Deserialize)]
struct Args {
    query: String,
}

impl WebSearch {
    pub const NAME: &'static str = daemon_domain::tool_names::WEB_SEARCH;

    pub fn new() -> Result<Self, ToolError> {
        Ok(Self { client: client()? })
    }

    /// A service that does not answer is as good as one that knows nothing.
    async fn ask(&self, address: &str, query: &[(&str, &str)]) -> String {
        let Ok(url) = Url::parse_with_params(address, query) else {
            return String::new();
        };
        read(&self.client, url, TIMEOUT).await.unwrap_or_default()
    }

    async fn news(&self, topic: &str) -> Vec<Value> {
        let place = [("hl", "pt-BR"), ("gl", "BR"), ("ceid", "BR:pt-419")];
        let feed = if topic.is_empty() {
            self.ask("https://news.google.com/rss", &place).await
        } else {
            let query = [&[("q", topic)], place.as_slice()].concat();
            self.ask("https://news.google.com/rss/search", &query).await
        };
        let mut news = results::news(&feed);
        news.truncate(NEWS);
        news
    }

    async fn encyclopedia(&self, topic: &str) -> Vec<Value> {
        if topic.is_empty() {
            return Vec::new();
        }
        let query = [
            ("action", "query"),
            ("generator", "search"),
            ("gsrsearch", topic),
            ("gsrlimit", "2"),
            ("prop", "extracts"),
            ("exintro", "1"),
            ("explaintext", "1"),
            ("format", "json"),
        ];
        let answer = self.ask("https://pt.wikipedia.org/w/api.php", &query).await;
        results::encyclopedia(&answer)
    }

    async fn rates(&self, query: &str) -> Vec<Value> {
        let Some(pairs) = results::currencies(query) else {
            return Vec::new();
        };
        let address = format!("https://economia.awesomeapi.com.br/json/last/{pairs}");
        results::rates(&self.ask(&address, &[]).await)
    }

    async fn version(&self, query: &str) -> Vec<Value> {
        let Some(name) = results::software(query) else {
            return Vec::new();
        };
        let address = format!("https://endoflife.date/api/{name}.json");
        results::version(&name, &self.ask(&address, &[]).await)
    }

    async fn search(&self, query: &str) -> Vec<Value> {
        // Exact answers make the others unnecessary.
        let (rates, version) = tokio::join!(self.rates(query), self.version(query));
        let exact = [rates, version].concat();
        if !exact.is_empty() {
            return exact;
        }
        let topic = results::topic(query);
        let (articles, news) = tokio::join!(self.encyclopedia(&topic), self.news(&topic));
        [articles, news].concat()
    }
}

#[async_trait]
impl Tool for WebSearch {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Pesquisa na internet. Use para tudo que é recente ou muda: notícias, \
                          preços, cotações, resultados de jogos, versões, lançamentos, quem ocupa \
                          um cargo, e para fatos de que você não tem certeza."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": {
                        "type": "string",
                        "description": "O que pesquisar, completo e sem dados pessoais",
                    },
                },
                "required": ["query"],
            }),
        }
    }

    fn assess(&self, args: &Value) -> Risk {
        let Ok(Args { query }) = parse(args) else {
            return invalid();
        };
        let digits = query.chars().filter(char::is_ascii_digit).count();
        if reveals_secret(&query) || query.contains('@') || digits >= 9 {
            return Risk::Forbidden {
                reason: "a pesquisa levaria dados pessoais para a internet".to_owned(),
            };
        }
        if query.trim().is_empty() || query.chars().count() > MAX_QUERY {
            return invalid();
        }
        Risk::Safe
    }

    fn describe(&self, _: &Value) -> String {
        "Vou pesquisar na internet.".to_owned()
    }

    fn can_interrupt(&self, _: &Value) -> bool {
        true
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let Args { query } = parse(&action.into_args_for(Self::NAME)?)?;
        let found = self.search(&query).await;
        if found.is_empty() {
            return Err(ToolError::Refused(
                "não consegui pesquisar na internet agora".to_owned(),
            ));
        }
        Ok(ToolOutcome::Verified {
            data: json!({ "summary": "Pesquisei.", "results": found }),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn personal_data_does_not_leave() {
        let tool = WebSearch::new().unwrap();
        for query in ["cotação do dólar hoje", "Copa do Mundo de 2026"] {
            assert_eq!(tool.assess(&json!({ "query": query })), Risk::Safe);
        }
        for query in [
            "fulano@exemplo.com",
            "cpf 123.456.789-09",
            "minha senha é batata123",
            "",
        ] {
            assert!(
                matches!(
                    tool.assess(&json!({ "query": query })),
                    Risk::Forbidden { .. }
                ),
                "{query}"
            );
        }
    }

    /// Shows what the internet answers, for a question in `DAEMON_QUERY`.
    #[tokio::test]
    #[ignore = "uses the internet"]
    async fn the_internet_answers() {
        let asked = std::env::var("DAEMON_QUERY").unwrap_or_else(|_| "dólar hoje".to_owned());
        let tool = WebSearch::new().unwrap();
        for query in asked.split('|') {
            let found = tool.search(query).await;
            assert!(!found.is_empty(), "{query}");
            println!("{query}\n{found:#?}");
        }
    }
}
