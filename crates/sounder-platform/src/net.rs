//! LAN addresses and machine name for deck pairing.

use std::net::Ipv4Addr;

/// Non-loopback, non-link-local IPv4 addresses of up interfaces, private ranges first
/// (192.168/16, 10/8, 172.16/12), virtual adapters (vEthernet, VirtualBox, VMware, Tailscale…) last.
pub fn lan_ipv4_addresses() -> Vec<Ipv4Addr> {
    // STUB
    Vec::new()
}

/// Human-readable computer name (used as the default deck server name).
pub fn computer_name() -> String {
    // STUB
    "Sounder PC".into()
}
