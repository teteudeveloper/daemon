use std::{fs, path::Path, time::Duration};

use async_trait::async_trait;
use daemon_domain::{
    action::{Risk, Tool, ToolContext, ToolError, ToolOutcome, ToolSpec},
    approval::ApprovedAction,
};
use jiff::ZonedDateTime;
use serde::Deserialize;
use serde_json::Value;

use crate::{Runner, SystemRunner, choice, invalid, machine::describe_computer, parse, verified};

const CPU_SAMPLE: Duration = Duration::from_millis(400);
const GIGABYTE: f64 = 1024.0 * 1024.0 * 1024.0;

/// Answers questions about the computer from the system itself.
#[derive(Debug, Clone, Copy, Default)]
pub struct SystemInfo;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Args {
    about: Topic,
}

#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Topic {
    Time,
    Date,
    Battery,
    Memory,
    Disk,
    Processor,
    Uptime,
    Graphics,
    Computer,
}

impl SystemInfo {
    pub const NAME: &'static str = daemon_domain::tool_names::SYSTEM_INFO;
}

#[async_trait]
impl Tool for SystemInfo {
    fn spec(&self) -> ToolSpec {
        ToolSpec {
            name: Self::NAME.to_owned(),
            description:
                "Tells the time, the date, the use of each part of the computer now, or its whole \
                          hardware (computer)"
                    .to_owned(),
            parameters: choice(
                "about",
                &[
                    "time",
                    "date",
                    "battery",
                    "memory",
                    "disk",
                    "processor",
                    "uptime",
                    "graphics",
                    "computer",
                ],
            ),
        }
    }

    fn assess(&self, args: &Value) -> Risk {
        parse::<Args>(args).map_or_else(|_| invalid(), |_| Risk::Safe)
    }

    fn describe(&self, _: &Value) -> String {
        "Vou consultar o sistema.".to_owned()
    }

    async fn execute(
        &self,
        action: ApprovedAction,
        _: ToolContext,
    ) -> Result<ToolOutcome, ToolError> {
        let args: Args = parse(&action.into_args_for(Self::NAME)?)?;
        let answer = match args.about {
            Topic::Time => {
                let now = ZonedDateTime::now();
                time(now.hour(), now.minute())
            }
            Topic::Date => today()?,
            Topic::Battery => battery(Path::new("/sys/class/power_supply"))?,
            Topic::Memory => memory(&read("/proc/meminfo")?).ok_or_else(unreadable)?,
            Topic::Disk => disk()?,
            Topic::Processor => {
                let before = processor_times(&read("/proc/stat")?).ok_or_else(unreadable)?;
                tokio::time::sleep(CPU_SAMPLE).await;
                let after = processor_times(&read("/proc/stat")?).ok_or_else(unreadable)?;
                format!("O processador está em {}% de uso.", usage(before, after))
            }
            Topic::Graphics => graphics().await?,
            Topic::Computer => describe_computer(),
            Topic::Uptime => uptime(&read("/proc/uptime")?).ok_or_else(unreadable)?,
        };
        Ok(verified(answer))
    }
}

fn read(path: impl AsRef<Path>) -> Result<String, ToolError> {
    let path = path.as_ref();
    fs::read_to_string(path)
        .map_err(|error| ToolError::Failed(format!("{}: {error}", path.display())))
}

fn unreadable() -> ToolError {
    ToolError::Failed("o sistema respondeu em um formato desconhecido".to_owned())
}

fn time(hour: i8, minute: i8) -> String {
    // "É uma e meia", "é meio-dia" and "é meia-noite", but "são duas".
    let verb = if hour % 12 <= 1 { "É" } else { "São" };
    format!("{verb} {hour:02}:{minute:02}.")
}

async fn graphics() -> Result<String, ToolError> {
    const QUERY: &[&str] = &[
        "--query-gpu=utilization.gpu,memory.used,memory.total,temperature.gpu",
        "--format=csv,noheader,nounits",
    ];
    let printed = SystemRunner
        .run("nvidia-smi", QUERY)
        .await
        .map_err(|_| ToolError::Refused("não consegui consultar a placa de vídeo".to_owned()))?;
    graphics_state(&printed).ok_or_else(unreadable)
}

fn graphics_state(csv: &str) -> Option<String> {
    let values: Vec<f64> = csv
        .lines()
        .next()?
        .split(',')
        .map(|value| value.trim().parse().ok())
        .collect::<Option<_>>()?;
    let &[usage, used, total, temperature] = values.as_slice() else {
        return None;
    };
    let gigabytes = |megabytes: f64| gigabytes(megabytes / 1024.0);
    Some(format!(
        "A placa de vídeo está em {usage}% de uso, com {} de {} ocupados, a {temperature} graus.",
        gigabytes(used),
        gigabytes(total)
    ))
}

/// "Hoje é quinta-feira, 24 de dezembro de 2026."
pub fn today() -> Result<String, ToolError> {
    let now = ZonedDateTime::now();
    let weekday = now.weekday().to_monday_zero_offset();
    date(weekday, now.day(), now.month(), now.year())
}

fn date(weekday: i8, day: i8, month: i8, year: i16) -> Result<String, ToolError> {
    const WEEKDAYS: [&str; 7] = [
        "segunda-feira",
        "terça-feira",
        "quarta-feira",
        "quinta-feira",
        "sexta-feira",
        "sábado",
        "domingo",
    ];
    const MONTHS: [&str; 12] = [
        "janeiro",
        "fevereiro",
        "março",
        "abril",
        "maio",
        "junho",
        "julho",
        "agosto",
        "setembro",
        "outubro",
        "novembro",
        "dezembro",
    ];
    let pick = |names: &[&'static str], index: i8| {
        usize::try_from(index)
            .ok()
            .and_then(|index| names.get(index).copied())
            .ok_or_else(unreadable)
    };
    let weekday = pick(&WEEKDAYS, weekday)?;
    let month = pick(&MONTHS, month - 1)?;
    let day = if day == 1 {
        "primeiro".to_owned()
    } else {
        day.to_string()
    };
    Ok(format!("Hoje é {weekday}, {day} de {month} de {year}."))
}

fn battery(supplies: &Path) -> Result<String, ToolError> {
    let entries = fs::read_dir(supplies)
        .map_err(|error| ToolError::Failed(format!("{}: {error}", supplies.display())))?;
    for directory in entries.flatten().map(|entry| entry.path()) {
        let field = |name: &str| {
            fs::read_to_string(directory.join(name))
                .map(|text| text.trim().to_owned())
                .unwrap_or_default()
        };
        // Wireless mice and headphones also show up here, with this scope.
        if field("type") != "Battery" || field("scope") == "Device" {
            continue;
        }
        let Ok(percent) = field("capacity").parse::<u32>() else {
            continue;
        };
        let state = match field("status").as_str() {
            "Charging" => ", carregando",
            "Full" => ", completa",
            "Discharging" => ", fora da tomada",
            "Not charging" => ", na tomada, sem carregar",
            _ => "",
        };
        return Ok(format!("A bateria está em {percent}%{state}."));
    }
    Err(ToolError::Refused(
        "este computador não tem bateria".to_owned(),
    ))
}

fn memory(meminfo: &str) -> Option<String> {
    let field = |name: &str| -> Option<f64> {
        let line = meminfo.lines().find(|line| line.starts_with(name))?;
        let kilobytes: f64 = line.split_whitespace().nth(1)?.parse().ok()?;
        Some(kilobytes * 1024.0 / GIGABYTE)
    };
    let (total, free) = (field("MemTotal:")?, field("MemAvailable:")?);
    Some(format!(
        "Há {} de memória livres, de {} no total.",
        gigabytes(free),
        gigabytes(total)
    ))
}

fn disk() -> Result<String, ToolError> {
    let home = std::env::var_os("HOME").unwrap_or_else(|| "/".into());
    let stats = rustix::fs::statvfs(Path::new(&home))
        .map_err(|error| ToolError::Failed(format!("disco: {error}")))?;
    let size = |blocks: u64| blocks as f64 * stats.f_frsize as f64 / GIGABYTE;
    Ok(format!(
        "Há {} livres no disco, de {} no total.",
        gigabytes(size(stats.f_bavail)),
        gigabytes(size(stats.f_blocks))
    ))
}

/// Decimals matter in small amounts, but only make large ones tiring to hear.
fn gigabytes(amount: f64) -> String {
    if amount >= 10.0 {
        format!("{amount:.0} GB")
    } else {
        format!("{amount:.1} GB")
            .replace(".0 GB", " GB")
            .replace('.', ",")
    }
}

/// Busy and total time since the start, from the first line of `/proc/stat`.
fn processor_times(stat: &str) -> Option<(u64, u64)> {
    let times: Vec<u64> = stat
        .lines()
        .next()?
        .strip_prefix("cpu ")?
        .split_whitespace()
        // The guest columns after the eighth are already part of the others.
        .take(8)
        .map(|time| time.parse().ok())
        .collect::<Option<_>>()?;
    let total: u64 = times.iter().sum();
    let idle = times.get(3)? + times.get(4)?;
    Some((total - idle, total))
}

fn usage(before: (u64, u64), after: (u64, u64)) -> u64 {
    let busy = after.0.saturating_sub(before.0);
    let total = after.1.saturating_sub(before.1).max(1);
    (busy * 100 / total).min(100)
}

fn uptime(uptime: &str) -> Option<String> {
    let seconds: f64 = uptime.split_whitespace().next()?.parse().ok()?;
    let minutes = seconds as u64 / 60;
    let plural = |amount: u64, one: &str, many: &str| {
        format!("{amount} {}", if amount == 1 { one } else { many })
    };
    let mut parts = Vec::new();
    if minutes >= 24 * 60 {
        parts.push(plural(minutes / (24 * 60), "dia", "dias"));
    }
    let (hours, minutes_left) = (minutes / 60 % 24, minutes % 60);
    if hours > 0 {
        parts.push(plural(hours, "hora", "horas"));
    }
    if minutes_left > 0 || parts.is_empty() {
        parts.push(plural(minutes_left, "minuto", "minutos"));
    }
    // Two parts say enough.
    parts.truncate(2);
    Some(format!(
        "O computador está ligado há {}.",
        parts.join(" e ")
    ))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::testing::{run, summary};

    #[test]
    fn time_and_date_agree_in_number() {
        assert_eq!(time(14, 5), "São 14:05.");
        assert_eq!(time(13, 30), "É 13:30.");
        assert_eq!(time(0, 0), "É 00:00.");
        assert_eq!(
            date(3, 24, 12, 2026).unwrap(),
            "Hoje é quinta-feira, 24 de dezembro de 2026."
        );
        assert_eq!(
            date(4, 1, 1, 2027).unwrap(),
            "Hoje é sexta-feira, primeiro de janeiro de 2027."
        );
    }

    #[test]
    fn the_graphics_card_is_summarized() {
        assert_eq!(
            graphics_state("7, 3072, 6144, 51\n").as_deref(),
            Some("A placa de vídeo está em 7% de uso, com 3 GB de 6 GB ocupados, a 51 graus.")
        );
        assert_eq!(graphics_state("[N/A], 1, 2, 3"), None);
    }

    #[test]
    fn system_files_are_summarized() {
        let meminfo = "MemTotal:  7816192 kB\nMemFree: 1 kB\nMemAvailable:  2097152 kB\n";
        assert_eq!(
            memory(meminfo).unwrap(),
            "Há 2 GB de memória livres, de 7,5 GB no total."
        );
        assert_eq!(gigabytes(357.6), "358 GB");
        let before = processor_times("cpu  10 0 10 70 10 0 0 0 0 0\n").unwrap();
        let after = processor_times("cpu  40 0 20 130 10 0 0 0 0 0\n").unwrap();
        assert_eq!(usage(before, after), 40);
        for (seconds, said) in [
            ("30.5 1", "0 minutos"),
            ("3660.0 1", "1 hora e 1 minuto"),
            ("180000 1", "2 dias e 2 horas"),
        ] {
            let expected = format!("O computador está ligado há {said}.");
            assert_eq!(uptime(seconds).unwrap(), expected);
        }
    }

    #[test]
    fn the_battery_of_a_mouse_is_ignored() {
        let root = std::env::temp_dir().join(format!("daemon-battery-{}", std::process::id()));
        let add = |name: &str, fields: &[(&str, &str)]| {
            fs::create_dir_all(root.join(name)).unwrap();
            for (field, value) in fields {
                fs::write(root.join(name).join(field), format!("{value}\n")).unwrap();
            }
        };
        add(
            "mouse",
            &[("type", "Battery"), ("scope", "Device"), ("capacity", "5")],
        );
        add("AC", &[("type", "Mains")]);
        assert!(matches!(battery(&root), Err(ToolError::Refused(_))));
        add(
            "BAT1",
            &[
                ("type", "Battery"),
                ("capacity", "80"),
                ("status", "Charging"),
            ],
        );
        assert_eq!(
            battery(&root).unwrap(),
            "A bateria está em 80%, carregando."
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[tokio::test]
    async fn this_computer_answers() {
        for about in ["time", "date", "memory", "disk", "processor", "uptime"] {
            let outcome = run(&SystemInfo, json!({ "about": about })).await.unwrap();
            assert!(!summary(&outcome).is_empty(), "{about}");
        }
    }
}
