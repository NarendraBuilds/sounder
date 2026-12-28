//! LAN addresses and machine name for deck pairing.
//!
//! The deck pairing QR code lists the desktop's addresses in preference order, so the phone
//! tries the real Wi-Fi/Ethernet address first and hypervisor/VPN adapters last.

use std::net::Ipv4Addr;

/// One IPv4 address of one adapter, as seen by the classifier.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Candidate {
    name: String,
    ip: Ipv4Addr,
    up: bool,
    p2p: bool,
    mac: Option<[u8; 6]>,
}

/// Non-loopback, non-link-local IPv4 addresses of up interfaces, private ranges first
/// (192.168/16, 10/8, 172.16/12), virtual adapters (vEthernet, VirtualBox, VMware, Tailscale…) last.
pub fn lan_ipv4_addresses() -> Vec<Ipv4Addr> {
    let interfaces = match if_addrs::get_if_addrs() {
        Ok(list) => list,
        Err(e) => {
            tracing::warn!("listing network interfaces failed: {e}");
            return Vec::new();
        }
    };
    let candidates = interfaces
        .into_iter()
        .filter_map(|iface| {
            let up = iface.is_oper_up();
            let p2p = iface.is_p2p();
            let mac = iface.mac_addr().map(|m| m.0);
            match iface.addr {
                if_addrs::IfAddr::V4(v4) => Some(Candidate { name: iface.name, ip: v4.ip, up, p2p, mac }),
                if_addrs::IfAddr::V6(_) => None,
            }
        })
        .collect();
    rank(candidates)
}

/// Filter unusable addresses and sort: (physical before virtual, then private class), stable,
/// without duplicates.
fn rank(candidates: Vec<Candidate>) -> Vec<Ipv4Addr> {
    let mut usable: Vec<(bool, u8, Ipv4Addr)> = candidates
        .into_iter()
        .filter(|c| c.up && is_usable(c.ip))
        .map(|c| (c.p2p || is_virtual_adapter(&c.name, c.mac) || is_cgnat(c.ip), private_class(c.ip), c.ip))
        .collect();
    usable.sort_by_key(|(virt, class, _)| (*virt, *class));
    let mut out: Vec<Ipv4Addr> = Vec::with_capacity(usable.len());
    for (_, _, ip) in usable {
        if !out.contains(&ip) {
            out.push(ip);
        }
    }
    out
}

/// Addresses a phone on the LAN could actually connect to.
fn is_usable(ip: Ipv4Addr) -> bool {
    !(ip.is_loopback() || ip.is_link_local() || ip.is_unspecified() || ip.is_broadcast() || ip.is_multicast() || ip.is_documentation())
}

/// 0 = 192.168/16 (home routers), 1 = 10/8, 2 = 172.16/12, 3 = anything else.
fn private_class(ip: Ipv4Addr) -> u8 {
    let [a, b, ..] = ip.octets();
    match (a, b) {
        (192, 168) => 0,
        (10, _) => 1,
        (172, 16..=31) => 2,
        _ => 3,
    }
}

/// 100.64.0.0/10 carrier-grade NAT space — in practice Tailscale on a desktop.
fn is_cgnat(ip: Ipv4Addr) -> bool {
    let [a, b, ..] = ip.octets();
    a == 100 && (64..=127).contains(&b)
}

/// Case-insensitive substrings that identify hypervisor, container and VPN adapters.
const VIRTUAL_NAME_HINTS: &[&str] = &[
    "vethernet",
    "virtualbox",
    "vbox",
    "vmware",
    "vmnet",
    "hyper-v",
    "tailscale",
    "zerotier",
    "wsl",
    "docker",
    "virtual",
    "vpn",
    "wireguard",
    "loopback",
    "npcap",
    "hamachi",
    "radmin",
    "parallels",
];

/// Case-insensitive name prefixes for Unix-style virtual interfaces.
const VIRTUAL_NAME_PREFIXES: &[&str] = &["zt", "wg", "tun", "tap", "utun", "veth", "br-", "docker", "vmnet", "vboxnet", "bridge", "virbr"];

/// MAC OUIs assigned to hypervisors (Hyper-V, VMware, VirtualBox, Parallels, Docker).
const VIRTUAL_OUIS: &[[u8; 3]] = &[
    [0x00, 0x15, 0x5D], // Hyper-V
    [0x00, 0x50, 0x56], // VMware
    [0x00, 0x0C, 0x29], // VMware
    [0x00, 0x05, 0x69], // VMware
    [0x00, 0x1C, 0x14], // VMware
    [0x08, 0x00, 0x27], // VirtualBox
    [0x0A, 0x00, 0x27], // VirtualBox host-only
    [0x00, 0x1C, 0x42], // Parallels
];

/// Whether an adapter looks like a VM/VPN/container interface rather than real Wi-Fi/Ethernet.
fn is_virtual_adapter(name: &str, mac: Option<[u8; 6]>) -> bool {
    let lower = name.to_ascii_lowercase();
    if VIRTUAL_NAME_HINTS.iter().any(|h| lower.contains(h)) || VIRTUAL_NAME_PREFIXES.iter().any(|p| lower.starts_with(p)) {
        return true;
    }
    match mac {
        Some(m) => VIRTUAL_OUIS.iter().any(|oui| m[..3] == oui[..]) || (m[0] == 0x02 && m[1] == 0x42),
        None => false,
    }
}

/// Human-readable computer name (used as the default deck server name).
/// `hostname` first, then `%COMPUTERNAME%` (Windows) / `$HOSTNAME`; a `.local` suffix is
/// stripped; falls back to `"Sounder PC"`.
pub fn computer_name() -> String {
    let from_os = hostname::get().ok().and_then(|h| h.into_string().ok());
    let env_var = if cfg!(windows) { "COMPUTERNAME" } else { "HOSTNAME" };
    let from_env = || std::env::var(env_var).ok();
    from_os.and_then(|n| clean_name(&n)).or_else(|| from_env().and_then(|n| clean_name(&n))).unwrap_or_else(|| "Sounder PC".into())
}

/// Trim, drop a trailing `.local` / `.lan` (mDNS-style host names), reject empty names.
fn clean_name(raw: &str) -> Option<String> {
    let mut name = raw.trim();
    for suffix in [".local", ".lan", ".localdomain"] {
        if name.len() >= suffix.len() && name.to_ascii_lowercase().ends_with(suffix) {
            name = &name[..name.len() - suffix.len()];
        }
    }
    let name = name.trim_end_matches('.');
    if name.is_empty() || name.eq_ignore_ascii_case("localhost") { None } else { Some(name.to_string()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cand(name: &str, ip: [u8; 4]) -> Candidate {
        Candidate { name: name.into(), ip: Ipv4Addr::from(ip), up: true, p2p: false, mac: Some([0x3C, 0x22, 0xFB, 1, 2, 3]) }
    }

    #[test]
    fn private_ranges_first() {
        let list = vec![
            cand("Ethernet 3", [172, 20, 1, 5]),
            cand("Ethernet 2", [10, 0, 0, 7]),
            cand("Public", [81, 2, 3, 4]),
            cand("Wi-Fi", [192, 168, 1, 23]),
        ];
        assert_eq!(
            rank(list),
            vec![Ipv4Addr::new(192, 168, 1, 23), Ipv4Addr::new(10, 0, 0, 7), Ipv4Addr::new(172, 20, 1, 5), Ipv4Addr::new(81, 2, 3, 4)]
        );
    }

    #[test]
    fn virtual_adapters_last() {
        let mut hyperv = cand("vEthernet (WSL (Hyper-V firewall))", [172, 29, 0, 1]);
        hyperv.mac = Some([0x00, 0x15, 0x5D, 9, 9, 9]);
        let list = vec![
            cand("VirtualBox Host-Only Ethernet Adapter", [192, 168, 56, 1]),
            hyperv,
            cand("Tailscale", [100, 101, 102, 103]),
            cand("ZeroTier One [abcdef]", [10, 147, 0, 2]),
            cand("Ethernet", [10, 1, 1, 9]),
            cand("Wi-Fi", [192, 168, 0, 40]),
        ];
        let ranked = rank(list);
        assert_eq!(&ranked[..2], &[Ipv4Addr::new(192, 168, 0, 40), Ipv4Addr::new(10, 1, 1, 9)]);
        assert_eq!(ranked.len(), 6);
        // Within the virtual group the private class order still applies.
        assert_eq!(ranked[2], Ipv4Addr::new(192, 168, 56, 1));
        assert_eq!(ranked[5], Ipv4Addr::new(100, 101, 102, 103));
    }

    #[test]
    fn excludes_loopback_link_local_and_down() {
        let mut down = cand("Ethernet 4", [192, 168, 9, 9]);
        down.up = false;
        let list = vec![
            cand("Loopback Pseudo-Interface 1", [127, 0, 0, 1]),
            cand("Ethernet", [169, 254, 10, 20]),
            down,
            cand("Bad", [0, 0, 0, 0]),
            cand("Multicast", [224, 0, 0, 251]),
            cand("Wi-Fi", [192, 168, 1, 2]),
        ];
        assert_eq!(rank(list), vec![Ipv4Addr::new(192, 168, 1, 2)]);
    }

    #[test]
    fn dedupes_and_keeps_stable_order() {
        let list = vec![cand("A", [192, 168, 1, 3]), cand("B", [192, 168, 1, 2]), cand("C", [192, 168, 1, 3])];
        assert_eq!(rank(list), vec![Ipv4Addr::new(192, 168, 1, 3), Ipv4Addr::new(192, 168, 1, 2)]);
    }

    #[test]
    fn classifies_virtual_names_and_macs() {
        for name in [
            "vEthernet (Default Switch)",
            "VMware Network Adapter VMnet8",
            "VirtualBox Host-Only Network",
            "Tailscale",
            "ZeroTier One [8056c2e21c000001]",
            "vEthernet (WSL)",
            "Hyper-V Virtual Ethernet Adapter",
            "utun3",
            "docker0",
            "vboxnet0",
            "wg0",
            "tun0",
            "br-1a2b3c",
        ] {
            assert!(is_virtual_adapter(name, None), "{name} should be virtual");
        }
        for name in ["Wi-Fi", "Ethernet", "en0", "eth0", "wlan0", "Ethernet 2"] {
            assert!(!is_virtual_adapter(name, Some([0x3C, 0x22, 0xFB, 1, 2, 3])), "{name} should be physical");
        }
        assert!(is_virtual_adapter("Ethernet 5", Some([0x00, 0x50, 0x56, 1, 2, 3])));
        assert!(is_virtual_adapter("eth1", Some([0x02, 0x42, 0xAC, 0x11, 0, 2])));
    }

    #[test]
    fn point_to_point_counts_as_virtual() {
        let mut vpn = cand("Corp", [10, 8, 0, 2]);
        vpn.p2p = true;
        let list = vec![vpn, cand("Wi-Fi", [172, 16, 0, 5])];
        assert_eq!(rank(list), vec![Ipv4Addr::new(172, 16, 0, 5), Ipv4Addr::new(10, 8, 0, 2)]);
    }

    #[test]
    fn private_class_boundaries() {
        assert_eq!(private_class(Ipv4Addr::new(172, 15, 0, 1)), 3);
        assert_eq!(private_class(Ipv4Addr::new(172, 16, 0, 1)), 2);
        assert_eq!(private_class(Ipv4Addr::new(172, 31, 255, 1)), 2);
        assert_eq!(private_class(Ipv4Addr::new(172, 32, 0, 1)), 3);
        assert!(is_cgnat(Ipv4Addr::new(100, 64, 0, 1)));
        assert!(!is_cgnat(Ipv4Addr::new(100, 128, 0, 1)));
    }

    #[test]
    fn computer_name_cleanup() {
        assert_eq!(clean_name("  GAMING-RIG \n").as_deref(), Some("GAMING-RIG"));
        assert_eq!(clean_name("Jeffs-MacBook-Pro.local").as_deref(), Some("Jeffs-MacBook-Pro"));
        assert_eq!(clean_name("box.LAN").as_deref(), Some("box"));
        assert_eq!(clean_name(""), None);
        assert_eq!(clean_name("localhost"), None);
        assert_eq!(clean_name(".local"), None);
        assert!(!computer_name().is_empty());
    }

    #[test]
    fn live_addresses_are_well_formed() {
        for ip in lan_ipv4_addresses() {
            assert!(is_usable(ip));
        }
    }
}
