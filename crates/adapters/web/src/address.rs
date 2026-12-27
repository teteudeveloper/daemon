//! Who may connect, and where to find this computer.

use std::{
    fs,
    net::{IpAddr, Ipv4Addr, UdpSocket},
};

/// Whether an address belongs to the same network, and not to the internet.
pub(crate) fn is_local(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => {
            address.is_private() || address.is_loopback() || address.is_link_local()
        }
        IpAddr::V6(address) => match address.to_ipv4_mapped() {
            Some(address) => is_local(IpAddr::V4(address)),
            None => {
                address.is_loopback()
                    || address.is_unique_local()
                    || address.is_unicast_link_local()
            }
        },
    }
}

/// Whether a request was made to this computer by its own name or number.
/// Otherwise, any site could point its name here and use the page.
pub(crate) fn is_ours(host: &str, name: &str) -> bool {
    let host = host.to_ascii_lowercase();
    if let Some((inside, _)) = host.strip_prefix('[').and_then(|rest| rest.split_once(']')) {
        return inside.parse().is_ok_and(is_local);
    }
    let host = host.split(':').next().unwrap_or_default();
    let name = name.to_ascii_lowercase();
    host.parse().is_ok_and(is_local)
        || host == "localhost"
        || (!name.is_empty() && (host == name || host == format!("{name}.local")))
}

/// The address other devices should use.
pub(crate) fn of_this_computer() -> Option<Ipv4Addr> {
    // Choosing a route sends nothing.
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    match socket.local_addr().ok()?.ip() {
        IpAddr::V4(address) if is_local(IpAddr::V4(address)) && !address.is_loopback() => {
            Some(address)
        }
        _ => None,
    }
}

pub(crate) fn host_name() -> String {
    fs::read_to_string("/proc/sys/kernel/hostname")
        .unwrap_or_default()
        .trim()
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_same_network_is_local() {
        for address in [
            "192.168.0.20",
            "10.1.2.3",
            "127.0.0.1",
            "::1",
            "fe80::1",
            "::ffff:192.168.0.2",
        ] {
            assert!(is_local(address.parse().unwrap()), "{address}");
        }
        for address in [
            "8.8.8.8",
            "2001:4860:4860::8888",
            "::ffff:8.8.8.8",
            "172.32.0.1",
        ] {
            assert!(!is_local(address.parse().unwrap()), "{address}");
        }
    }

    #[test]
    fn other_names_are_not_ours() {
        for host in [
            "192.168.0.11:8443",
            "pc.local:8443",
            "PC",
            "localhost",
            "[::1]:8443",
        ] {
            assert!(is_ours(host, "pc"), "{host}");
        }
        for host in [
            "evil.example",
            "evil.example:8443",
            "8.8.8.8",
            "",
            "pc.evil.example",
        ] {
            assert!(!is_ours(host, "pc"), "{host}");
        }
    }
}
