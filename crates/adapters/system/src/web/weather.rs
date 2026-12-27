//! The weather, from Open-Meteo, which needs no account.

use std::time::Duration;

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
};
use reqwest::{Client, Url};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{client, read};
use crate::{invalid, parse};

const TIMEOUT: Duration = Duration::from_secs(4);

#[derive(Debug)]
pub struct Weather {
    client: Client,
}

#[derive(Debug, Deserialize)]
struct Args {
    city: String,
}

#[derive(Debug, Deserialize)]
struct Places {
    #[serde(default)]
    results: Vec<Place>,
}

#[derive(Debug, Deserialize)]
struct Place {
    name: String,
    #[serde(default)]
    admin1: String,
    latitude: f64,
    longitude: f64,
}

#[derive(Debug, Deserialize)]
struct Forecast {
    current: Current,
    daily: Daily,
}

#[derive(Debug, Deserialize)]
struct Current {
    temperature_2m: f64,
    apparent_temperature: f64,
    weather_code: u8,
}

#[derive(Debug, Deserialize)]
struct Daily {
    temperature_2m_max: Vec<f64>,
    temperature_2m_min: Vec<f64>,
    precipitation_probability_max: Vec<Option<f64>>,
    weather_code: Vec<u8>,
}

impl Weather {
    pub const NAME: &'static str = daemon_domain::tool_names::WEATHER;

    pub fn new() -> Result<Self, ToolError> {
        Ok(Self { client: client()? })
    }

    async fn get<T: for<'a> Deserialize<'a>>(
        &self,
        address: &str,
        query: &[(&str, &str)],
    ) -> Result<T, ToolError> {
        let unavailable =
            || ToolError::Refused("não consegui consultar a previsão do tempo agora".to_owned());
        let url = Url::parse_with_params(address, query).map_err(|_| unavailable())?;
        let text = read(&self.client, url, TIMEOUT)
            .await
            .map_err(|_| unavailable())?;
        serde_json::from_str(&text).map_err(|_| unavailable())
    }
}

/// The codes of the World Meteorological Organization.
fn sky(code: u8) -> &'static str {
    match code {
        0 => "céu limpo",
        1 | 2 => "parcialmente nublado",
        3 => "nublado",
        45 | 48 => "neblina",
        51..=57 => "garoa",
        61..=67 => "chuva",
        71..=77 | 85 | 86 => "neve",
        80..=82 => "pancadas de chuva",
        95..=99 => "tempestade",
        _ => "tempo indefinido",
    }
}

fn describe(place: &Place, forecast: &Forecast) -> Value {
    let day = |index: usize| {
        let daily = &forecast.daily;
        Some(json!({
            "sky": sky(*daily.weather_code.get(index)?),
            "min": daily.temperature_2m_min.get(index)?.round(),
            "max": daily.temperature_2m_max.get(index)?.round(),
            "rain_percent": daily.precipitation_probability_max.get(index).copied().flatten(),
        }))
    };
    json!({
        "summary": "Consultei a previsão.",
        "city": format!("{}, {}", place.name, place.admin1),
        "now": {
            "celsius": forecast.current.temperature_2m.round(),
            "feels_like": forecast.current.apparent_temperature.round(),
            "sky": sky(forecast.current.weather_code),
        },
        "today": day(0),
        "tomorrow": day(1),
        "day_after_tomorrow": day(2),
    })
}

#[async_trait]
impl Tool for Weather {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description: "Tempo agora e previsão para hoje, amanhã e depois de amanhã em uma \
                          cidade. Se ele não disser a cidade e você não souber onde ele mora, \
                          pergunte."
                .to_owned(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "city": { "type": "string", "description": "Só o nome da cidade" },
                },
                "required": ["city"],
            }),
        }
    }

    fn assess(&self, args: &Value) -> Risk {
        match parse::<Args>(args) {
            Ok(Args { city }) if (2..=60).contains(&city.trim().chars().count()) => Risk::Safe,
            _ => invalid(),
        }
    }

    fn describe(&self, _: &Value) -> String {
        "Vou consultar a previsão do tempo.".to_owned()
    }

    fn can_interrupt(&self, _: &Value) -> bool {
        true
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let Args { city } = parse(&action.into_args_for(Self::NAME)?)?;
        // "Natal, RN" is not found, and "Natal" is.
        let name = city.split([',', '-']).next().unwrap_or(&city).trim();
        let places: Places = self
            .get(
                "https://geocoding-api.open-meteo.com/v1/search",
                &[("name", name), ("count", "1"), ("language", "pt")],
            )
            .await?;
        let Some(place) = places.results.first() else {
            return Err(ToolError::Refused(format!("não encontrei a cidade {name}")));
        };
        let forecast: Forecast = self
            .get(
                "https://api.open-meteo.com/v1/forecast",
                &[
                    ("latitude", place.latitude.to_string().as_str()),
                    ("longitude", place.longitude.to_string().as_str()),
                    ("current", "temperature_2m,apparent_temperature,weather_code"),
                    (
                        "daily",
                        "temperature_2m_max,temperature_2m_min,precipitation_probability_max,weather_code",
                    ),
                    ("timezone", "auto"),
                    ("forecast_days", "3"),
                ],
            )
            .await?;
        Ok(ToolOutcome::Verified {
            data: describe(place, &forecast),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_forecast_is_described() {
        let place: Places = serde_json::from_str(
            r#"{"results":[{"name":"Natal","admin1":"Rio Grande do Norte","latitude":-5.8,"longitude":-35.2}]}"#,
        )
        .unwrap();
        let forecast = serde_json::from_str(
            r#"{"current":{"temperature_2m":28.6,"apparent_temperature":31.2,"weather_code":2},
                "daily":{"temperature_2m_max":[30.1,29.0],"temperature_2m_min":[24.0,24.4],
                "precipitation_probability_max":[40,null],"weather_code":[80,0]}}"#,
        )
        .unwrap();
        let data = describe(&place.results[0], &forecast);
        assert_eq!(data["now"]["celsius"], 29.0);
        assert_eq!(data["today"]["rain_percent"], 40.0);
        assert_eq!(data["tomorrow"]["sky"], "céu limpo");
        assert!(data["day_after_tomorrow"].is_null());
    }
}
