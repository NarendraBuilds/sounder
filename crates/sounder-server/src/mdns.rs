//! mDNS / DNS-SD advertising (PROTOCOL.md §1): `_sounder._tcp.local.` with the server name as the
//! instance name and TXT `id`, `name`, `proto`, `fp`.
//!
//! The record's addresses are not fixed at registration. mdns-sd re-reads the interfaces every
//! few seconds and announces the current IPv4 addresses of the physical LAN adapters, so a DHCP
//! change or a move to another network reaches the phone without a restart. Virtual,
//! VPN, link-local and loopback adapters are excluded (see [`advertise_on`]).
//!
//! Discovery is a convenience only, so every failure here is reported to the caller as a string
//! and treated as non-fatal by the server.

use std::net::IpAddr;

use mdns_sd::{IfKind, IfPredicate, ServiceDaemon, ServiceInfo};
use sounder_model::{DECK_PROTOCOL_VERSION, MDNS_SERVICE_TYPE};

/// Longest instance name we publish (bytes). DNS labels are capped at 63 bytes and mdns-sd
/// escapes `.` and `\`, which can double their size.
const MAX_INSTANCE_BYTES: usize = 40;
/// Longest `name` TXT value (a TXT entry must fit in 255 bytes including the key).
const MAX_TXT_NAME_BYTES: usize = 200;
/// Longest host label derived from the server id.
const MAX_HOST_LABEL: usize = 40;
/// Number of fingerprint hex chars published in the `fp` TXT record.
const FP_TXT_LEN: usize = 16;

/// A registered mDNS service; call [`MdnsAdvertiser::stop`] to withdraw it.
pub(crate) struct MdnsAdvertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl std::fmt::Debug for MdnsAdvertiser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MdnsAdvertiser").field("fullname", &self.fullname).finish_non_exhaustive()
    }
}

/// What to advertise.
#[derive(Debug, Clone)]
pub(crate) struct Advertisement {
    /// Human-readable server name (instance name and `name` TXT).
    pub server_name: String,
    /// Server id (`id` TXT, host name).
    pub server_id: String,
    /// Port the deck server actually listens on.
    pub port: u16,
    /// Full certificate fingerprint; only the first 16 hex chars are published.
    pub fingerprint: String,
}

impl MdnsAdvertiser {
    /// Start an mDNS daemon and register the service. Blocking (creates sockets and a thread).
    pub(crate) fn start(ad: &Advertisement) -> Result<Self, String> {
        let info = service_info(ad)?;
        let fullname = info.get_fullname().to_owned();
        let daemon = ServiceDaemon::new().map_err(|e| format!("mdns daemon: {e}"))?;
        // Evaluated again on every interface check, so adapters that appear later are filtered too.
        let lan_only = IfPredicate::new(|intf| !advertise_on(&intf.name, intf.ip()));
        if let Err(e) = daemon.disable_interface(IfKind::Predicate(lan_only)) {
            tracing::debug!(error = %e, "could not restrict mDNS to LAN adapters");
        }
        if let Err(e) = daemon.register(info) {
            let _ = daemon.shutdown();
            return Err(format!("mdns register: {e}"));
        }
        tracing::info!(service = %fullname, port = ad.port, "advertising deck server over mDNS");
        Ok(Self { daemon, fullname })
    }

    /// Withdraw the service (goodbye packets) and stop the daemon. Does not block.
    pub(crate) fn stop(self) {
        if let Err(e) = self.daemon.unregister(&self.fullname) {
            tracing::debug!(error = %e, "mdns unregister failed");
        }
        if let Err(e) = self.daemon.shutdown() {
            tracing::debug!(error = %e, "mdns shutdown failed");
        }
    }
}

/// Whether to announce on the adapter `name` with address `ip`: IPv4 on a physical LAN adapter
/// only, like the addresses of the pairing QR code.
fn advertise_on(name: &str, ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => sounder_platform::is_lan_interface(name, v4),
        IpAddr::V6(_) => false,
    }
}

/// Build the DNS-SD record for `ad`, with addresses that follow the interfaces.
pub(crate) fn service_info(ad: &Advertisement) -> Result<ServiceInfo, String> {
    let instance = instance_name(&ad.server_name);
    let host = host_name(&ad.server_id);
    let fp: String = ad.fingerprint.chars().take(FP_TXT_LEN).collect();
    let txt_name = truncate_bytes(&ad.server_name, MAX_TXT_NAME_BYTES);
    let txt_id = truncate_bytes(&ad.server_id, MAX_TXT_NAME_BYTES);
    let proto = DECK_PROTOCOL_VERSION.to_string();
    let props = [
        ("id", txt_id.as_str()),
        ("name", txt_name.as_str()),
        ("proto", proto.as_str()),
        ("fp", fp.as_str()),
    ];
    ServiceInfo::new(MDNS_SERVICE_TYPE, &instance, &host, (), ad.port, &props[..])
        .map(ServiceInfo::enable_addr_auto)
        .map_err(|e| format!("mdns service info: {e}"))
}

/// The instance name: the server name, trimmed and shortened to fit a DNS label.
fn instance_name(server_name: &str) -> String {
    let cleaned: String = server_name.trim().chars().filter(|c| !c.is_control()).collect();
    let name = truncate_bytes(cleaned.trim(), MAX_INSTANCE_BYTES);
    if name.is_empty() { "Sounder".to_owned() } else { name }
}

/// `sounder-<server id>.local.` restricted to letters, digits and `-`.
fn host_name(server_id: &str) -> String {
    let label: String = server_id
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c.to_ascii_lowercase() } else { '-' })
        .take(MAX_HOST_LABEL)
        .collect();
    let label = label.trim_matches('-');
    if label.is_empty() { "sounder.local.".to_owned() } else { format!("sounder-{label}.local.") }
}

/// The longest prefix of `s` that is at most `max` bytes and ends on a char boundary.
fn truncate_bytes(s: &str, max: usize) -> String {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    s[..end].to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ad(name: &str) -> Advertisement {
        Advertisement {
            server_name: name.to_owned(),
            server_id: "srv_1a2B".to_owned(),
            port: 47820,
            fingerprint: "0123456789abcdef".repeat(4),
        }
    }

    #[test]
    fn record_has_protocol_txt() {
        let info = service_info(&ad("Gaming Rig")).expect("info");
        assert_eq!(info.get_fullname(), format!("Gaming Rig.{MDNS_SERVICE_TYPE}"));
        assert_eq!(info.get_hostname(), "sounder-srv-1a2b.local.");
        assert_eq!(info.get_port(), 47820);
        assert_eq!(info.get_property_val_str("id"), Some("srv_1a2B"));
        assert_eq!(info.get_property_val_str("name"), Some("Gaming Rig"));
        assert_eq!(info.get_property_val_str("proto"), Some("1"));
        assert_eq!(info.get_property_val_str("fp"), Some("0123456789abcdef"));
        // Addresses follow the interfaces (DHCP renewals, network changes).
        assert!(info.is_addr_auto());
        assert!(info.get_addresses().is_empty());
    }

    #[test]
    fn announces_on_lan_ipv4_adapters_only() {
        let ip = |s: &str| s.parse::<IpAddr>().expect("ip");
        assert!(advertise_on("Wi-Fi", ip("192.168.1.10")));
        assert!(advertise_on("en0", ip("10.0.0.5")));
        assert!(!advertise_on("Wi-Fi", ip("fe80::1")));
        assert!(!advertise_on("Ethernet", ip("2001:db8::5")));
        assert!(!advertise_on("vEthernet (WSL)", ip("172.29.0.1")));
        assert!(!advertise_on("Tailscale", ip("100.100.1.2")));
        assert!(!advertise_on("Loopback Pseudo-Interface 1", ip("127.0.0.1")));
        assert!(!advertise_on("lo0", ip("127.0.0.1")));
        assert!(!advertise_on("Ethernet", ip("169.254.10.20")));
    }

    #[test]
    fn long_and_odd_names_are_sanitized() {
        let long = "Ünïcödé PC ".repeat(10);
        let name = instance_name(&long);
        assert!(name.len() <= MAX_INSTANCE_BYTES);
        assert!(long.starts_with(&name));
        assert_eq!(instance_name("  \n "), "Sounder");
        assert_eq!(host_name("___"), "sounder.local.");
        service_info(&ad(&long)).expect("long name still valid");
    }

    #[test]
    fn truncation_respects_char_boundaries() {
        assert_eq!(truncate_bytes("héllo", 2), "h");
        assert_eq!(truncate_bytes("héllo", 3), "hé");
        assert_eq!(truncate_bytes("abc", 10), "abc");
    }

    /// Registers on the real network.
    #[test]
    #[ignore = "uses the network (multicast)"]
    fn advertises_on_the_network() {
        let advertiser = MdnsAdvertiser::start(&ad("Sounder Test")).expect("start");
        std::thread::sleep(std::time::Duration::from_millis(200));
        advertiser.stop();
    }
}
