//! What this computer is made of, for the assistant to know where it lives.

use std::{collections::BTreeSet, fs, path::Path};

use crate::applications::Catalog;

const GIGABYTE: f64 = 1024.0 * 1024.0 * 1024.0;
/// A list longer than this only gets in the way of the model.
const MAX_PROGRAMS: usize = 60;

/// One line for each part, skipping what the system does not tell.
pub fn describe_computer() -> String {
    let lines = [
        ("Modelo", model()),
        ("Sistema", system()),
        ("Processador", processor(&read("/proc/cpuinfo"))),
        ("Memória RAM", memory(&read("/proc/meminfo"))),
        ("Placa de vídeo", graphics()),
        ("Armazenamento", storage(Path::new("/sys/block"))),
        ("Telas", screens(Path::new("/sys/class/drm"))),
    ];
    lines
        .into_iter()
        .filter_map(|(part, value)| Some(format!("- {part}: {}", value?)))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The applications a person would open, in alphabetical order.
pub fn installed_applications() -> Vec<String> {
    let names: BTreeSet<String> = Catalog::load()
        .entries()
        // Each panel of the settings is listed as an application.
        .filter(|entry| !entry.id.contains("Settings.") && !entry.id.contains("Applet"))
        .map(|entry| entry.name().to_owned())
        .collect();
    names.into_iter().take(MAX_PROGRAMS).collect()
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path)
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn some(text: String) -> Option<String> {
    (!text.is_empty()).then_some(text)
}

fn model() -> Option<String> {
    let maker = read("/sys/class/dmi/id/sys_vendor");
    let family = read("/sys/class/dmi/id/product_family");
    let name = read("/sys/class/dmi/id/product_name");
    some(match family.is_empty() {
        true => format!("{maker} {name}").trim().to_owned(),
        // The family usually has the name people know, and often the maker.
        false if family.starts_with(&maker) => format!("{family} ({name})"),
        false => format!("{maker} {family} ({name})"),
    })
}

fn system() -> Option<String> {
    let release = read("/etc/os-release");
    let name = release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))?
        .trim_matches('"');
    let kernel = read("/proc/sys/kernel/osrelease");
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    let desktop = if desktop.is_empty() {
        String::new()
    } else {
        format!(", ambiente {desktop}")
    };
    Some(format!("{name}, Linux {kernel}{desktop}"))
}

fn processor(cpuinfo: &str) -> Option<String> {
    let name = field(cpuinfo, "model name")?;
    let threads = cpuinfo
        .lines()
        .filter(|line| line.starts_with("processor"))
        .count();
    Some(match field(cpuinfo, "cpu cores") {
        Some(cores) => format!("{name}, {cores} núcleos e {threads} threads"),
        None => format!("{name}, {threads} threads"),
    })
}

/// "name : value"
fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    text.lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(key, _)| key.trim() == name)
        .map(|(_, value)| value.trim())
}

fn memory(meminfo: &str) -> Option<String> {
    let kilobytes: f64 = field(meminfo, "MemTotal")?
        .trim_end_matches(" kB")
        .parse()
        .ok()?;
    // The system keeps a part for itself, and memory is sold in even sizes.
    let gigabytes = (kilobytes * 1024.0 / GIGABYTE / 2.0).ceil() * 2.0;
    Some(format!("{gigabytes} GB"))
}

fn graphics() -> Option<String> {
    let cards = fs::read_dir("/proc/driver/nvidia/gpus").ok()?;
    let names: Vec<String> = cards
        .flatten()
        .filter_map(|card| {
            field(&read(card.path().join("information")), "Model").map(str::to_owned)
        })
        .collect();
    some(names.join(" e "))
}

fn storage(devices: &Path) -> Option<String> {
    let mut disks: Vec<String> = fs::read_dir(devices)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            // Memory, images and other things that are not disks have no model.
            let model = some(read(entry.path().join("device/model")))?;
            let sectors: f64 = read(entry.path().join("size")).parse().ok()?;
            let kind = match read(entry.path().join("queue/rotational")).as_str() {
                "0" => "SSD",
                _ => "disco",
            };
            let gigabytes = (sectors * 512.0 / 1e9).round();
            Some(format!("{kind} de {gigabytes} GB ({model})"))
        })
        .collect();
    disks.sort();
    some(disks.join(" e "))
}

fn screens(outputs: &Path) -> Option<String> {
    let mut screens: Vec<String> = fs::read_dir(outputs)
        .ok()?
        .flatten()
        .filter(|entry| read(entry.path().join("status")) == "connected")
        .map(|entry| {
            let output = entry.file_name().to_string_lossy().into_owned();
            let kind = if output.contains("eDP") {
                "a do notebook".to_owned()
            } else {
                let edid = fs::read(entry.path().join("edid")).unwrap_or_default();
                match monitor_name(&edid) {
                    Some(name) => format!("monitor {name}"),
                    None => "monitor externo".to_owned(),
                }
            };
            // The first mode is the preferred one.
            match read(entry.path().join("modes")).lines().next() {
                Some(mode) => format!("{kind}, {mode}"),
                None => kind,
            }
        })
        .collect();
    screens.sort();
    some(screens.join("; "))
}

/// The name in one of the four descriptors of 18 bytes that end the block.
fn monitor_name(edid: &[u8]) -> Option<String> {
    let descriptors = edid.get(54..126)?.as_chunks::<18>().0;
    let name = descriptors
        .iter()
        .find(|descriptor| descriptor[..5] == [0, 0, 0, 0xFC, 0])?;
    some(String::from_utf8_lossy(&name[5..]).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_summarized() {
        let cpuinfo = "processor\t: 0\nmodel name\t: Chip X\ncpu cores\t: 4\n\nprocessor\t: 1\n";
        assert_eq!(
            processor(cpuinfo).as_deref(),
            Some("Chip X, 4 núcleos e 2 threads")
        );
        assert_eq!(
            memory("MemTotal:        7814520 kB\n").as_deref(),
            Some("8 GB")
        );
        assert_eq!(processor(""), None);
    }

    #[test]
    fn the_monitor_tells_its_name() {
        let mut edid = vec![0; 128];
        edid[72..90].copy_from_slice(b"\0\0\0\xFC\x0025G3ZM\n      ");
        assert_eq!(monitor_name(&edid).as_deref(), Some("25G3ZM"));
        assert_eq!(monitor_name(&[]), None);
    }

    #[test]
    fn this_computer_is_described() {
        let text = describe_computer();
        assert!(text.contains("Processador"), "{text}");
    }
}
