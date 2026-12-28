//! mDNS / DNS-SD advertising (PROTOCOL.md §1): `_sounder._tcp.local.` with the server name as the
//! instance name and TXT `id`, `name`, `proto`, `fp`.
//!
//! Discovery is a convenience only, so every failure here is reported to the caller as a string
//! and treated as non-fatal by the server.

use std::net::IpAddr;

use mdns_sd::{IfKind, ServiceDaemon, ServiceInfo};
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
    /// LAN addresses to announce; empty = let mdns-sd use the addresses of all interfaces.
    pub addresses: Vec<IpAddr>,
}

impl MdnsAdvertiser {
    /// Start an mDNS daemon and register the service. Blocking (creates sockets and a thread).
    pub(crate) fn start(ad: &Advertisement) -> Result<Self, String> {
        let info = service_info(ad)?;
        let fullname = info.get_fullname().to_owned();
        let daemon = ServiceDaemon::new().map_err(|e| format!("mdns daemon: {e}"))?;
        if ad.addresses.is_empty()
            && let Err(e) = daemon.disable_interface(IfKind::IPv6)
        {
            tracing::debug!(error = %e, "could not restrict mDNS to IPv4");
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

/// Build the DNS-SD record for `ad`.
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
    let info = if ad.addresses.is_empty() {
        ServiceInfo::new(MDNS_SERVICE_TYPE, &instance, &host, (), ad.port, &props[..])
            .map(ServiceInfo::enable_addr_auto)
    } else {
        ServiceInfo::new(MDNS_SERVICE_TYPE, &instance, &host, ad.addresses.as_slice(), ad.port, &props[..])
    };
    info.map_err(|e| format!("mdns service info: {e}"))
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

    fn ad(name: &str, addresses: Vec<IpAddr>) -> Advertisement {
        Advertisement {
            server_name: name.to_owned(),
            server_id: "srv_1a2B".to_owned(),
            port: 47820,
            fingerprint: "0123456789abcdef".repeat(4),
            addresses,
        }
    }

    #[test]
    fn record_has_protocol_txt() {
        let info = service_info(&ad("Gaming Rig", vec!["192.168.1.10".parse().expect("ip")])).expect("info");
        assert_eq!(info.get_fullname(), format!("Gaming Rig.{MDNS_SERVICE_TYPE}"));
        assert_eq!(info.get_hostname(), "sounder-srv-1a2b.local.");
        assert_eq!(info.get_port(), 47820);
        assert_eq!(info.get_property_val_str("id"), Some("srv_1a2B"));
        assert_eq!(info.get_property_val_str("name"), Some("Gaming Rig"));
        assert_eq!(info.get_property_val_str("proto"), Some("1"));
        assert_eq!(info.get_property_val_str("fp"), Some("0123456789abcdef"));
        assert!(!info.is_addr_auto());
    }

    #[test]
    fn no_addresses_means_auto() {
        let info = service_info(&ad("Rig", Vec::new())).expect("info");
        assert!(info.is_addr_auto());
    }

    #[test]
    fn long_and_odd_names_are_sanitized() {
        let long = "Ünïcödé PC ".repeat(10);
        let name = instance_name(&long);
        assert!(name.len() <= MAX_INSTANCE_BYTES);
        assert!(long.starts_with(&name));
        assert_eq!(instance_name("  \n "), "Sounder");
        assert_eq!(host_name("___"), "sounder.local.");
        service_info(&ad(&long, Vec::new())).expect("long name still valid");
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
        let advertiser = MdnsAdvertiser::start(&ad("Sounder Test", Vec::new())).expect("start");
        std::thread::sleep(std::time::Duration::from_millis(200));
        advertiser.stop();
    }
}
