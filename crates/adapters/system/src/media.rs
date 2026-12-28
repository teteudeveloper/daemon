use std::{collections::HashMap, time::Duration};

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::time::Instant;
use zbus::{Connection, OwnedVariant, Proxy, fdo::DBusProxy, proxy::CacheProperties};

use crate::{invalid, parse, unverified, verified};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const RELAY: &str = "org.mpris.MediaPlayer2.playerctld";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
const PATIENCE: Duration = Duration::from_secs(3);
const RESTARTED: Duration = Duration::from_secs(4);
const SKIP: u32 = 10;
const POLL: Duration = Duration::from_millis(150);

#[derive(Debug, Clone, Copy, Default)]
pub struct Media;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    action: Action,
    #[serde(default)]
    seconds: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Action {
    Play,
    Pause,
    Next,
    Previous,
    Current,
    Forward,
    Back,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Playing,
    Paused,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
struct Track {
    title: String,
    artist: String,
}

fn failed(error: zbus::Error) -> ToolError {
    ToolError::Failed(format!("mpris: {error}"))
}

fn nothing_open() -> ToolError {
    ToolError::Refused("não encontrei nada tocando".to_owned())
}

struct Player<'a>(Proxy<'a>);

impl<'a> Player<'a> {
    async fn new(connection: &Connection, name: &'a str) -> Result<Self, ToolError> {
        let proxy: Proxy<'a> = zbus::proxy::Builder::new(connection)
            .destination(name)
            .path(PATH)
            .interface(PLAYER)
            .cache_properties(CacheProperties::No)
            .build()
            .await
            .map_err(failed)?;
        Ok(Self(proxy))
    }

    async fn status(&self) -> Result<Status, ToolError> {
        let status: String = self
            .0
            .get_property("PlaybackStatus")
            .await
            .map_err(failed)?;
        Ok(match status.as_str() {
            "Playing" => Status::Playing,
            "Paused" => Status::Paused,
            _ => Status::Stopped,
        })
    }

    async fn track(&self) -> Result<Track, ToolError> {
        let mut metadata: HashMap<String, OwnedVariant> =
            self.0.get_property("Metadata").await.map_err(failed)?;
        let title = metadata
            .remove("xesam:title")
            .and_then(|value| String::try_from(value).ok());
        let artists = metadata
            .remove("xesam:artist")
            .and_then(|value| Vec::<String>::try_from(value).ok());
        Ok(Track {
            title: title.unwrap_or_default(),
            artist: artists.unwrap_or_default().join(", "),
        })
    }

    async fn position(&self) -> Option<Duration> {
        let position: i64 = self.0.get_property("Position").await.ok()?;
        u64::try_from(position).ok().map(Duration::from_micros)
    }

    async fn changes(&self, before: &Track) -> Result<bool, ToolError> {
        let deadline = Instant::now() + PATIENCE / 2;
        while Instant::now() < deadline {
            if self.track().await? != *before {
                return Ok(true);
            }
            tokio::time::sleep(POLL).await;
        }
        Ok(false)
    }

    async fn go_back(&self, before: &Track) -> Result<ToolOutcome, ToolError> {
        for _ in 0..2 {
            self.0.call_method("Previous", &()).await.map_err(failed)?;
            if self.changes(before).await? {
                return Ok(verified(match self.track().await?.describe() {
                    Some(track) => format!("Tocando {track}."),
                    None => "Tocando.".to_owned(),
                }));
            }
        }
        if self
            .position()
            .await
            .is_some_and(|position| position < RESTARTED)
        {
            return Ok(verified(
                "Voltei pro começo, porque não tem nada antes dessa.",
            ));
        }
        Ok(unverified(
            "Pedi a anterior, mas o programa não trocou.",
            "the player did not change",
        ))
    }

    async fn skip(&self, seconds: u32, forward: bool) -> Result<ToolOutcome, ToolError> {
        let able: bool = self.0.get_property("CanSeek").await.unwrap_or(false);
        if !able {
            return Err(ToolError::Refused(
                "o que está tocando não deixa avançar nem voltar".to_owned(),
            ));
        }
        let offset = i64::from(seconds) * 1_000_000;
        let offset = if forward { offset } else { -offset };
        self.0.call_method("Seek", &offset).await.map_err(failed)?;
        let way = if forward { "Avancei" } else { "Voltei" };
        let unit = if seconds == 1 { "segundo" } else { "segundos" };
        Ok(unverified(
            format!("{way} {seconds} {unit}."),
            "the player accepted the request",
        ))
    }

    async fn execute(&self, action: Action, seconds: u32) -> Result<ToolOutcome, ToolError> {
        let before = self.track().await?;
        let method = match action {
            Action::Play => "Play",
            Action::Pause => "Pause",
            Action::Next => "Next",
            Action::Previous => return self.go_back(&before).await,
            Action::Forward => return self.skip(seconds, true).await,
            Action::Back => return self.skip(seconds, false).await,
            Action::Current => {
                return Ok(verified(match before.describe() {
                    Some(track) => format!("Esta é {track}."),
                    None => "O programa não informou o nome da música.".to_owned(),
                }));
            }
        };
        self.0.call_method(method, &()).await.map_err(failed)?;

        let deadline = Instant::now() + PATIENCE;
        loop {
            let done = match action {
                Action::Play => self.status().await? == Status::Playing,
                Action::Pause => self.status().await? != Status::Playing,
                _ => self.track().await? != before,
            };
            if done {
                break;
            }
            if Instant::now() >= deadline {
                return Ok(unverified(
                    "Fiz o pedido ao programa, mas não vi nada mudar.",
                    "the player did not change",
                ));
            }
            tokio::time::sleep(POLL).await;
        }
        let track = self.track().await?.describe();
        Ok(verified(match (action, track) {
            (Action::Pause, _) => "Pausei.".to_owned(),
            (_, Some(track)) => format!("Tocando {track}."),
            (_, None) => "Tocando.".to_owned(),
        }))
    }
}

impl Track {
    fn describe(&self) -> Option<String> {
        match (self.title.as_str(), self.artist.as_str()) {
            ("", _) => None,
            (title, "") => Some(title.to_owned()),
            (title, artist) => Some(format!("{title}, de {artist}")),
        }
    }
}

fn choose(players: &[(String, Status)], action: Action) -> Option<&str> {
    let with = |wanted: Status| {
        players
            .iter()
            .find(|(_, status)| *status == wanted)
            .map(|(name, _)| name.as_str())
    };
    match action {
        Action::Pause => with(Status::Playing),
        _ => with(Status::Playing)
            .or_else(|| with(Status::Paused))
            .or_else(|| with(Status::Stopped)),
    }
}

impl Media {
    pub const NAME: &'static str = daemon_domain::tool_names::MEDIA;
}

#[async_trait]
impl Tool for Media {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Controls the music or video that is playing. Forward and back skip \
                          some seconds"
                .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": ["play", "pause", "next", "previous", "current", "forward", "back"],
                    },
                    "seconds": { "type": "integer", "description": "How much to skip" },
                },
                "required": ["action"],
                "additionalProperties": false,
            }),
        }
    }

    fn assess(&self, args: &Value) -> Risk {
        parse::<Args>(args).map_or_else(|_| invalid(), |_| Risk::Safe)
    }

    fn describe(&self, _: &Value) -> String {
        "Vou controlar a música.".to_owned()
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let args: Args = parse(&action.into_args_for(Self::NAME)?)?;
        let connection = Connection::session().await.map_err(failed)?;
        let bus = DBusProxy::new(&connection).await.map_err(failed)?;
        let names = bus
            .list_names()
            .await
            .map_err(|error| ToolError::Failed(format!("mpris: {error}")))?;
        let mut players = Vec::new();
        for name in names {
            let name = name.to_string();
            if !name.starts_with(PREFIX) || name == RELAY {
                continue;
            }
            let status = match Player::new(&connection, &name).await {
                Ok(player) => player.status().await,
                Err(error) => Err(error),
            };
            if let Ok(status) = status {
                players.push((name, status));
            }
        }
        let name = choose(&players, args.action).ok_or_else(nothing_open)?;
        Player::new(&connection, name)
            .await?
            .execute(args.action, args.seconds.unwrap_or(SKIP))
            .await
    }
}

#[cfg(test)]
mod tests {
    use zbus::{Guid, Variant, connection::Builder, interface};

    use super::*;
    use crate::testing::summary;

    #[test]
    fn what_is_playing_has_priority() {
        let players = |list: &[(&str, Status)]| -> Vec<(String, Status)> {
            list.iter()
                .map(|(name, status)| ((*name).to_owned(), *status))
                .collect()
        };
        let both = players(&[("a", Status::Paused), ("b", Status::Playing)]);
        assert_eq!(choose(&both, Action::Next), Some("b"));
        assert_eq!(choose(&both, Action::Pause), Some("b"));
        let paused = players(&[("s", Status::Stopped), ("a", Status::Paused)]);
        assert_eq!(choose(&paused, Action::Play), Some("a"));
        assert_eq!(choose(&paused, Action::Pause), None);
        assert_eq!(choose(&[], Action::Play), None);
    }

    struct FakePlayer {
        playing: bool,
        track: usize,
        obeys: bool,
        position: i64,
    }

    #[interface(name = "org.mpris.MediaPlayer2.Player")]
    impl FakePlayer {
        fn play(&mut self) {
            self.playing |= self.obeys;
        }

        fn pause(&mut self) {
            self.playing &= !self.obeys;
        }

        fn next(&mut self) {
            self.track += usize::from(self.obeys);
        }

        fn previous(&mut self) {
            if self.position > 3_000_000 || self.track == 1 {
                self.position = 0;
            } else {
                self.track -= 1;
            }
        }

        fn seek(&mut self, offset: i64) {
            self.position += offset;
        }

        #[zbus(property)]
        fn position(&self) -> i64 {
            self.position
        }

        #[zbus(property)]
        fn can_seek(&self) -> bool {
            self.obeys
        }

        #[zbus(property)]
        fn playback_status(&self) -> String {
            if self.playing { "Playing" } else { "Paused" }.to_owned()
        }

        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, Variant<'static>> {
            let title = format!("Faixa {}", self.track);
            HashMap::from([
                ("xesam:title".to_owned(), Variant::from(title)),
                (
                    "xesam:artist".to_owned(),
                    Variant::from(vec!["Ana".to_owned()]),
                ),
            ])
        }
    }

    async fn control(obeys: bool, actions: &[Action]) -> Vec<ToolOutcome> {
        let (ours, theirs) = std::os::unix::net::UnixStream::pair().unwrap();
        let player = FakePlayer {
            playing: false,
            track: 1,
            obeys,
            position: 60_000_000,
        };
        let server = Builder::unix_stream(theirs)
            .server(Guid::generate())
            .p2p()
            .serve_at(PATH, player)
            .build();
        let client = Builder::unix_stream(ours).p2p().build();
        let (_server, client) = tokio::try_join!(server, client).unwrap();
        let player = Player::new(&client, "org.mpris.MediaPlayer2.fake")
            .await
            .unwrap();
        let mut outcomes = Vec::new();
        for action in actions {
            outcomes.push(player.execute(*action, 10).await.unwrap());
        }
        outcomes
    }

    #[tokio::test]
    async fn the_player_is_followed_until_it_obeys() {
        let outcomes = control(
            true,
            &[Action::Play, Action::Next, Action::Current, Action::Pause],
        )
        .await;
        let said: Vec<&str> = outcomes.iter().map(summary).collect();
        assert_eq!(
            said,
            [
                "Tocando Faixa 1, de Ana.",
                "Tocando Faixa 2, de Ana.",
                "Esta é Faixa 2, de Ana.",
                "Pausei."
            ]
        );
        let outcomes = control(
            true,
            &[
                Action::Next,
                Action::Back,
                Action::Previous,
                Action::Previous,
            ],
        )
        .await;
        let said: Vec<&str> = outcomes.iter().map(summary).collect();
        assert_eq!(
            said[1..],
            [
                "Voltei 10 segundos.",
                "Tocando Faixa 1, de Ana.",
                "Voltei pro começo, porque não tem nada antes dessa.",
            ]
        );
        let ignored = control(false, &[Action::Play]).await;
        assert!(matches!(ignored[0], ToolOutcome::Unverified { .. }));
    }
}
