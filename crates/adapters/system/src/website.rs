use std::sync::Arc;

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
    text::fold,
};
use reqwest::Url;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{Runner, applications::start_detached, invalid, parse, unverified};

struct Site {
    names: &'static [&'static str],
    title: &'static str,
    home: &'static str,
    search: &'static str,
}

const fn site(
    names: &'static [&'static str],
    title: &'static str,
    home: &'static str,
    search: &'static str,
) -> Site {
    Site {
        names,
        title,
        home,
        search,
    }
}

const SITES: &[Site] = &[
    site(
        &["youtube", "you tube", "iutube"],
        "o YouTube",
        "https://www.youtube.com/",
        "https://www.youtube.com/results?search_query=",
    ),
    site(
        &["google"],
        "o Google",
        "https://www.google.com/",
        "https://www.google.com/search?q=",
    ),
    site(
        &["spotify"],
        "o Spotify",
        "https://open.spotify.com/",
        "spotify:search:",
    ),
    site(
        &["youtube music", "you tube music"],
        "o YouTube Music",
        "https://music.youtube.com/",
        "https://music.youtube.com/search?q=",
    ),
    site(
        &["netflix"],
        "a Netflix",
        "https://www.netflix.com/browse",
        "https://www.netflix.com/search?q=",
    ),
    site(
        &["prime video", "amazon prime", "prime"],
        "o Prime Video",
        "https://www.primevideo.com/",
        "https://www.primevideo.com/search?phrase=",
    ),
    site(
        &["disney", "disney plus", "disney mais"],
        "o Disney Plus",
        "https://www.disneyplus.com/",
        "",
    ),
    site(
        &["globoplay", "globo play"],
        "o Globoplay",
        "https://globoplay.globo.com/",
        "https://globoplay.globo.com/busca/?q=",
    ),
    site(
        &["twitch"],
        "a Twitch",
        "https://www.twitch.tv/",
        "https://www.twitch.tv/search?term=",
    ),
    site(
        &["github", "git hub"],
        "o GitHub",
        "https://github.com/",
        "https://github.com/search?q=",
    ),
    site(
        &["linkedin", "linked in"],
        "o LinkedIn",
        "https://www.linkedin.com/",
        "https://www.linkedin.com/search/results/all/?keywords=",
    ),
    site(
        &["instagram", "insta"],
        "o Instagram",
        "https://www.instagram.com/",
        "",
    ),
    site(
        &["whatsapp", "whatsapp web", "whats", "zap"],
        "o WhatsApp Web",
        "https://web.whatsapp.com/",
        "",
    ),
    site(
        &["facebook"],
        "o Facebook",
        "https://www.facebook.com/",
        "https://www.facebook.com/search/top?q=",
    ),
    site(
        &["twitter"],
        "o X",
        "https://x.com/",
        "https://x.com/search?q=",
    ),
    site(
        &["tiktok", "tik tok"],
        "o TikTok",
        "https://www.tiktok.com/",
        "https://www.tiktok.com/search?q=",
    ),
    site(
        &["reddit"],
        "o Reddit",
        "https://www.reddit.com/",
        "https://www.reddit.com/search/?q=",
    ),
    site(
        &["gmail", "g mail"],
        "o Gmail",
        "https://mail.google.com/",
        "",
    ),
    site(
        &["google drive"],
        "o Google Drive",
        "https://drive.google.com/",
        "",
    ),
    site(
        &["google agenda"],
        "o Google Agenda",
        "https://calendar.google.com/",
        "",
    ),
    site(
        &["google maps", "maps"],
        "o Google Maps",
        "https://www.google.com/maps",
        "https://www.google.com/maps/search/?api=1&query=",
    ),
    site(
        &["google tradutor", "tradutor"],
        "o Google Tradutor",
        "https://translate.google.com/",
        "",
    ),
    site(
        &["mercado livre"],
        "o Mercado Livre",
        "https://www.mercadolivre.com.br/",
        "https://www.mercadolivre.com.br/jm/search?as_word=",
    ),
    site(
        &["amazon"],
        "a Amazon",
        "https://www.amazon.com.br/",
        "https://www.amazon.com.br/s?k=",
    ),
    site(
        &["chatgpt", "chat gpt"],
        "o ChatGPT",
        "https://chatgpt.com/",
        "",
    ),
    site(&["claude"], "o Claude", "https://claude.ai/", ""),
    site(
        &["wikipedia"],
        "a Wikipédia",
        "https://pt.wikipedia.org/",
        "https://pt.wikipedia.org/w/index.php?search=",
    ),
    site(&["notion"], "o Notion", "https://www.notion.so/", ""),
    site(&["figma"], "o Figma", "https://www.figma.com/", ""),
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    site: String,
    #[serde(default)]
    search: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Found {
    title: String,
    address: String,
    search: Option<String>,
}

#[derive(Debug, Clone)]
pub struct OpenWebsite {
    pub runner: Arc<dyn Runner>,
}

impl OpenWebsite {
    pub const NAME: &'static str = daemon_domain::tool_names::OPEN_WEBSITE;
}

fn known(asked: &str) -> Option<&'static Site> {
    let asked = fold(asked);
    SITES
        .iter()
        .find(|site| site.names.contains(&asked.as_str()))
}

fn encoded(text: &str) -> Option<String> {
    let url = Url::parse_with_params("https://localhost/", [("q", text)]).ok()?;
    Some(url.query()?.strip_prefix("q=")?.replace('+', "%20"))
}

fn domain(asked: &str) -> Option<Url> {
    let asked = asked.trim().trim_end_matches(['.', '/']).to_lowercase();
    let bare = asked
        .strip_prefix("https://")
        .or_else(|| asked.strip_prefix("http://"))
        .unwrap_or(&asked);
    let host = bare.split('/').next()?;
    let labels: Vec<&str> = host.split('.').collect();
    let is_label = |label: &&str| {
        !label.is_empty() && label.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
    };
    let has_ending = labels.last()?.chars().all(|c| c.is_ascii_alphabetic());
    if labels.len() < 2 || !labels.iter().all(is_label) || !has_ending {
        return None;
    }
    Url::parse(&format!("https://{bare}")).ok()
}

fn is_allowed(address: &str) -> bool {
    address.starts_with("https://") || address.starts_with("spotify:search:")
}

#[async_trait]
impl Tool for OpenWebsite {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Opens a website in the browser, such as YouTube, Netflix or GitHub, \
                          optionally showing the results of a search inside it"
                .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "site": { "type": "string", "description": "Name or address of the website" },
                    "search": {
                        "type": "string",
                        "description": "What to look for inside the website, if the user said it",
                    },
                },
                "required": ["site"],
                "additionalProperties": false,
            }),
        }
    }

    async fn resolve(&self, args: Value) -> Result<Value, ToolError> {
        let Asked { site, search } = parse(&args)?;
        let search = search.filter(|search| !search.trim().is_empty());
        if let Some(site) = known(&site) {
            let query = search
                .filter(|_| !site.search.is_empty())
                .and_then(|search| Some((encoded(search.trim())?, search)));
            return Ok(match query {
                Some((encoded, search)) => json!({
                    "title": site.title,
                    "address": format!("{}{encoded}", site.search),
                    "search": search,
                }),
                None => json!({ "title": site.title, "address": site.home }),
            });
        }
        let url = domain(&site).ok_or_else(|| {
            ToolError::Refused(format!("não conheço o endereço do site {}", site.trim()))
        })?;
        let title = url.host_str().unwrap_or_default();
        Ok(json!({ "title": title, "address": url.as_str() }))
    }

    fn assess(&self, args: &Value) -> Risk {
        match parse::<Found>(args) {
            Ok(found) if is_allowed(&found.address) => Risk::Safe,
            _ => invalid(),
        }
    }

    fn describe(&self, args: &Value) -> String {
        format!("Vou abrir {}.", args["title"].as_str().unwrap_or_default())
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let found: Found = parse(&action.into_args_for(Self::NAME)?)?;
        let command = ["xdg-open".to_owned(), found.address];
        start_detached(self.runner.as_ref(), "website", None, &command).await?;
        let summary = match found.search {
            Some(search) => format!("Abri {} com a busca por {search}.", found.title),
            None => format!("Abri {}.", found.title),
        };
        Ok(unverified(summary, "the browser received the address"))
    }
}

#[cfg(test)]
mod tests {
    use std::{sync::Mutex, time::Duration};

    use super::*;
    use crate::{
        Captured,
        testing::{run, summary},
    };

    #[derive(Debug, Default)]
    struct FakeRunner(Mutex<Vec<String>>);

    #[async_trait]
    impl Runner for FakeRunner {
        async fn run(&self, program: &str, args: &[&str]) -> Result<String, ToolError> {
            let command = format!("{program} {}", args.join(" "));
            self.0.lock().unwrap().push(command);
            Ok(String::new())
        }

        async fn capture(
            &self,
            _: &str,
            _: &[&str],
            _: usize,
            _: Duration,
        ) -> Result<Captured, ToolError> {
            Err(ToolError::TimedOut)
        }
    }

    async fn open(args: Value) -> Result<(String, String), ToolError> {
        let runner = Arc::new(FakeRunner::default());
        let tool = OpenWebsite {
            runner: runner.clone(),
        };
        let outcome = run(&tool, args).await?;
        let command = runner.0.lock().unwrap().pop().unwrap();
        let address = command.rsplit(' ').next().unwrap().to_owned();
        assert!(command.contains("-- xdg-open "), "{command}");
        Ok((address, summary(&outcome).to_owned()))
    }

    #[tokio::test]
    async fn known_sites_open_and_search() {
        for (args, address, said) in [
            (
                json!({ "site": "YouTube" }),
                "https://www.youtube.com/",
                "Abri o YouTube.",
            ),
            (
                json!({ "site": "youtube", "search": "lo-fi & café" }),
                "https://www.youtube.com/results?search_query=lo-fi%20%26%20caf%C3%A9",
                "Abri o YouTube com a busca por lo-fi & café.",
            ),
            (
                json!({ "site": "spotify", "search": "Charlie Brown" }),
                "spotify:search:Charlie%20Brown",
                "Abri o Spotify com a busca por Charlie Brown.",
            ),
            (
                json!({ "site": "Gmail", "search": "boleto" }),
                "https://mail.google.com/",
                "Abri o Gmail.",
            ),
            (
                json!({ "site": "teteu.dev" }),
                "https://teteu.dev/",
                "Abri teteu.dev.",
            ),
        ] {
            let opened = open(args).await.unwrap();
            assert_eq!(opened, (address.to_owned(), said.to_owned()));
        }
    }

    #[tokio::test]
    async fn what_is_not_a_public_address_is_refused() {
        for site in [
            "padaria da esquina",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "192.168.0.1",
            "localhost",
            "a b.com",
            "--help",
        ] {
            let result = open(json!({ "site": site })).await;
            assert!(matches!(result, Err(ToolError::Refused(_))), "{site}");
        }
        let tool = OpenWebsite {
            runner: Arc::new(FakeRunner::default()),
        };
        let forged = json!({ "title": "x", "address": "file:///etc/passwd" });
        assert!(matches!(tool.assess(&forged), Risk::Forbidden { .. }));
    }
}
