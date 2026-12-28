//! State shared by the HTTP handlers, the WebSocket sessions and the [`crate::DeckServer`] handle.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use parking_lot::{Mutex, RwLock};

use crate::pairing::Pairing;
use crate::registry::Registry;
use crate::status::StatusReporter;
use crate::{DeckBackend, ServerConfig};

/// Protocol timers. Production values come from [`Timeouts::default`]; tests shorten them.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Timeouts {
    /// Time allowed for the first `hello`/`pair` (PROTOCOL.md §4).
    pub auth: Duration,
    /// Silence after which an authenticated connection is dropped (PROTOCOL.md §2).
    pub idle: Duration,
    /// Interval of server-initiated WebSocket pings used to measure RTT.
    pub ping_interval: Duration,
    /// How long a closing connection may take to flush its queue, and then how long it may take
    /// to answer the close frame (so a session winds down within twice this). Keep it below half
    /// of `shutdown_grace` so shutdown normally sees every session finish.
    pub close_grace: Duration,
    /// How long [`crate::DeckServer::shutdown`] waits for connections to finish.
    pub shutdown_grace: Duration,
    /// How often the LAN addresses and the network profile are read again.
    pub network_poll: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            auth: Duration::from_secs(5),
            idle: Duration::from_secs(15),
            ping_interval: Duration::from_secs(5),
            close_grace: Duration::from_secs(1),
            shutdown_grace: Duration::from_secs(3),
            network_poll: Duration::from_secs(5),
        }
    }
}

/// The host's network as last read (see [`crate::DeckServer::runtime_info`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NetworkInfo {
    /// LAN IPv4 addresses, best first.
    pub addresses: Vec<String>,
    /// Windows reports a connected LAN network as Public; `None` if unknown (other OSes).
    pub public_network: Option<bool>,
}

impl NetworkInfo {
    /// Read the current values. Blocking (the network profile goes through COM on Windows).
    pub fn probe() -> Self {
        Self {
            addresses: sounder_platform::lan_ipv4_addresses().iter().map(ToString::to_string).collect(),
            public_network: sounder_platform::public_network_connected(),
        }
    }
}

/// Everything a session needs.
pub(crate) struct Shared {
    /// Configuration as passed to [`crate::DeckServer::start`].
    pub config: ServerConfig,
    /// The app.
    pub backend: Arc<dyn DeckBackend>,
    /// Live connections.
    pub registry: Registry,
    /// The open pairing window, if any.
    pub pairing: Mutex<Pairing>,
    /// Queue of `device_status` calls.
    pub status: StatusReporter,
    /// Protocol timers.
    pub timeouts: Timeouts,
    /// Port actually bound (differs from `config.port` when that is 0).
    pub port: u16,
    /// Certificate fingerprint (lowercase hex SHA-256).
    pub fingerprint: String,
    /// The host's network, refreshed every [`Timeouts::network_poll`].
    pub network: RwLock<NetworkInfo>,
}

impl Shared {
    /// Store a fresh [`NetworkInfo`]; returns whether it differs from the previous one.
    pub fn set_network(&self, info: NetworkInfo) -> bool {
        let mut network = self.network.write();
        if *network == info {
            return false;
        }
        *network = info;
        true
    }
}

/// Current wall-clock time as Unix epoch milliseconds (0 if the clock is before 1970).
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_timers_follow_the_protocol() {
        let t = Timeouts::default();
        assert_eq!(t.auth, Duration::from_secs(5));
        assert_eq!(t.idle, Duration::from_secs(15));
        // Server pings (like the client's own 5 s pings) keep a healthy connection inside the idle limit.
        assert!(t.ping_interval * 2 < t.idle);
        assert!(t.close_grace * 2 < t.shutdown_grace);
    }

    #[test]
    fn clock_is_after_2020() {
        assert!(now_ms() > 1_577_836_800_000);
    }
}
