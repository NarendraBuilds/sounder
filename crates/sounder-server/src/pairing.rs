//! Pairing windows (PROTOCOL.md §3): one-time codes, expiry, the brute-force guard, and the
//! [`PairingInfo`] shown on the desktop (URI + QR SVG).

use std::time::{Duration, Instant};

use qrcode::render::svg;
use qrcode::{EcLevel, QrCode};
use sounder_model::deck::PairingPayload;
use sounder_model::{DECK_PROTOCOL_VERSION, PairingInfo};

/// Alphabet of pairing codes: A–Z and 2–9 without the ambiguous `I`, `O`, `0`, `1`.
pub(crate) const CODE_ALPHABET: &[u8; 32] = b"ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
/// Length of a pairing code.
pub(crate) const CODE_LEN: usize = 8;
/// Wrong codes tolerated per window; the window is cancelled when this many have been tried.
pub(crate) const MAX_FAILED_ATTEMPTS: u32 = 5;
/// Upper bound for a pairing window, whatever the caller asks for.
const MAX_TTL: Duration = Duration::from_secs(24 * 60 * 60);
/// Minimum rendered QR size in pixels (both dimensions).
const QR_MIN_PX: u32 = 256;

/// Generate a random pairing code (uniform over [`CODE_ALPHABET`], OS-seeded CSPRNG).
pub(crate) fn generate_code() -> String {
    let mut bytes = [0u8; CODE_LEN];
    rand::fill(&mut bytes);
    // The alphabet has exactly 32 symbols, so the low 5 bits give an unbiased pick.
    bytes.iter().map(|b| char::from(CODE_ALPHABET[usize::from(b & 0x1f)])).collect()
}

/// Result of checking a code sent by a phone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PairOutcome {
    /// The code was right; the window is now closed (single use).
    Accepted,
    /// Wrong code, or no pairing window is open.
    Invalid,
    /// The window's time ran out.
    Expired,
}

#[derive(Debug)]
struct Window {
    code: String,
    expires: Instant,
    failed: u32,
}

/// The (at most one) open pairing window.
#[derive(Debug, Default)]
pub(crate) struct Pairing {
    window: Option<Window>,
}

impl Pairing {
    /// Open a new window with `code`, replacing any previous one. Returns the clamped TTL.
    pub(crate) fn open(&mut self, code: String, ttl: Duration, now: Instant) -> Duration {
        let ttl = ttl.min(MAX_TTL);
        let expires = now.checked_add(ttl).unwrap_or(now);
        self.window = Some(Window { code, expires, failed: 0 });
        ttl
    }

    /// Close the window, if any.
    pub(crate) fn cancel(&mut self) {
        self.window = None;
    }

    /// Whether a code can currently be redeemed.
    pub(crate) fn is_open(&self, now: Instant) -> bool {
        self.window.as_ref().is_some_and(|w| now < w.expires)
    }

    /// Check a code sent by a phone. A correct code closes the window; after
    /// [`MAX_FAILED_ATTEMPTS`] wrong codes the window is cancelled.
    pub(crate) fn attempt(&mut self, code: &str, now: Instant) -> PairOutcome {
        let Some(window) = self.window.as_mut() else { return PairOutcome::Invalid };
        if now >= window.expires {
            // Keep the expired window so every late attempt gets the same answer.
            return PairOutcome::Expired;
        }
        if codes_match(&window.code, &normalize_code(code)) {
            self.window = None;
            return PairOutcome::Accepted;
        }
        window.failed += 1;
        if window.failed >= MAX_FAILED_ATTEMPTS {
            tracing::warn!(attempts = window.failed, "too many wrong pairing codes; pairing window cancelled");
            self.window = None;
        }
        PairOutcome::Invalid
    }
}

/// Upper-case and drop separators people type when copying a code (`abcd-2345`, `ABCD 2345`).
fn normalize_code(code: &str) -> String {
    code.chars().filter(|c| !c.is_whitespace() && *c != '-').map(|c| c.to_ascii_uppercase()).collect()
}

/// Constant-time (for equal lengths) comparison.
fn codes_match(expected: &str, given: &str) -> bool {
    let (a, b) = (expected.as_bytes(), given.as_bytes());
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Everything needed to describe a pairing window to the desktop UI.
pub(crate) struct PairingDetails<'a> {
    /// The one-time code.
    pub code: String,
    /// Expiry as Unix epoch milliseconds.
    pub expires_at: i64,
    /// LAN addresses the phone should try, in order.
    pub hosts: Vec<String>,
    /// Port the server actually listens on.
    pub port: u16,
    /// Full certificate fingerprint (lowercase hex).
    pub cert_sha256: &'a str,
    /// Server id (`srv_…`).
    pub server_id: &'a str,
    /// Human-readable server name.
    pub server_name: &'a str,
}

/// Build the [`PairingInfo`] (URI, QR SVG, short fingerprint) for a window.
pub(crate) fn pairing_info(details: PairingDetails<'_>) -> PairingInfo {
    let payload = PairingPayload {
        version: DECK_PROTOCOL_VERSION,
        hosts: details.hosts.clone(),
        port: details.port,
        code: details.code.clone(),
        cert_sha256: details.cert_sha256.to_owned(),
        server_id: details.server_id.to_owned(),
        server_name: details.server_name.to_owned(),
    };
    let uri = payload.to_uri();
    let qr_svg = qr_svg(&uri);
    PairingInfo {
        code: details.code,
        uri,
        qr_svg,
        expires_at: details.expires_at,
        hosts: details.hosts,
        port: details.port,
        fingerprint_short: fingerprint_short(details.cert_sha256),
    }
}

/// Render `data` as a QR code SVG (dark modules on white, quiet zone, at least 256×256 px).
/// Returns an empty string if the data does not fit in a QR code.
pub(crate) fn qr_svg(data: &str) -> String {
    for level in [EcLevel::M, EcLevel::L] {
        if let Ok(code) = QrCode::with_error_correction_level(data.as_bytes(), level) {
            return code
                .render::<svg::Color<'_>>()
                .quiet_zone(true)
                .min_dimensions(QR_MIN_PX, QR_MIN_PX)
                .dark_color(svg::Color("#000000"))
                .light_color(svg::Color("#ffffff"))
                .build();
        }
    }
    tracing::warn!(len = data.len(), "pairing URI too long for a QR code");
    String::new()
}

/// First 8 hex chars of the fingerprint, uppercase and grouped in fours (`AB12 CD34`), as the
/// phone shows it for the manual comparison.
pub(crate) fn fingerprint_short(fingerprint: &str) -> String {
    let head: Vec<char> = fingerprint.chars().take(8).map(|c| c.to_ascii_uppercase()).collect();
    head.chunks(4).map(|c| c.iter().collect::<String>()).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_use_the_alphabet_and_length() {
        for _ in 0..200 {
            let code = generate_code();
            assert_eq!(code.len(), CODE_LEN);
            assert!(code.bytes().all(|b| CODE_ALPHABET.contains(&b)), "{code}");
        }
    }

    #[test]
    fn codes_are_not_repeated() {
        let codes: std::collections::HashSet<String> = (0..500).map(|_| generate_code()).collect();
        assert!(codes.len() > 495, "suspiciously many collisions: {}", codes.len());
    }

    #[test]
    fn all_alphabet_symbols_appear() {
        let mut seen = std::collections::HashSet::new();
        for _ in 0..400 {
            seen.extend(generate_code().bytes());
        }
        assert_eq!(seen.len(), CODE_ALPHABET.len());
    }

    #[test]
    fn correct_code_is_single_use() {
        let now = Instant::now();
        let mut p = Pairing::default();
        p.open("ABCD2345".into(), Duration::from_secs(60), now);
        assert!(p.is_open(now));
        assert_eq!(p.attempt("ABCD2345", now), PairOutcome::Accepted);
        assert!(!p.is_open(now));
        assert_eq!(p.attempt("ABCD2345", now), PairOutcome::Invalid);
    }

    #[test]
    fn code_is_normalized() {
        let now = Instant::now();
        let mut p = Pairing::default();
        p.open("ABCD2345".into(), Duration::from_secs(60), now);
        assert_eq!(p.attempt(" abcd-2345 ", now), PairOutcome::Accepted);
    }

    #[test]
    fn no_window_is_invalid() {
        let mut p = Pairing::default();
        assert_eq!(p.attempt("ABCD2345", Instant::now()), PairOutcome::Invalid);
    }

    #[test]
    fn expired_window_reports_expired() {
        let now = Instant::now();
        let mut p = Pairing::default();
        p.open("ABCD2345".into(), Duration::from_millis(10), now);
        let later = now + Duration::from_millis(11);
        assert!(!p.is_open(later));
        assert_eq!(p.attempt("ABCD2345", later), PairOutcome::Expired);
        assert_eq!(p.attempt("WRONGWRO", later), PairOutcome::Expired);
    }

    #[test]
    fn brute_force_cancels_window() {
        let now = Instant::now();
        let mut p = Pairing::default();
        p.open("ABCD2345".into(), Duration::from_secs(60), now);
        for _ in 0..MAX_FAILED_ATTEMPTS - 1 {
            assert_eq!(p.attempt("ZZZZZZZZ", now), PairOutcome::Invalid);
            assert!(p.is_open(now));
        }
        assert_eq!(p.attempt("ZZZZZZZZ", now), PairOutcome::Invalid);
        assert!(!p.is_open(now));
        assert_eq!(p.attempt("ABCD2345", now), PairOutcome::Invalid);
    }

    #[test]
    fn reopening_resets_attempts() {
        let now = Instant::now();
        let mut p = Pairing::default();
        p.open("ABCD2345".into(), Duration::from_secs(60), now);
        for _ in 0..MAX_FAILED_ATTEMPTS - 1 {
            p.attempt("ZZZZZZZZ", now);
        }
        p.open("EFGH6789".into(), Duration::from_secs(60), now);
        for _ in 0..MAX_FAILED_ATTEMPTS - 1 {
            p.attempt("ZZZZZZZZ", now);
        }
        assert_eq!(p.attempt("EFGH6789", now), PairOutcome::Accepted);
    }

    #[test]
    fn ttl_is_clamped() {
        let now = Instant::now();
        let mut p = Pairing::default();
        let ttl = p.open("ABCD2345".into(), Duration::MAX, now);
        assert_eq!(ttl, MAX_TTL);
        assert!(p.is_open(now + Duration::from_secs(60 * 60)));
    }

    #[test]
    fn short_fingerprint_is_grouped() {
        // Uppercase, like the phone's `Fingerprint.short`.
        assert_eq!(fingerprint_short("ab12cd34ef567890"), "AB12 CD34");
        assert_eq!(fingerprint_short("ab12c"), "AB12 C");
        assert_eq!(fingerprint_short(""), "");
    }

    #[test]
    fn pairing_info_contains_uri_and_qr() {
        let fp = "0123456789abcdef".repeat(4);
        let info = pairing_info(PairingDetails {
            code: "ABCD2345".into(),
            expires_at: 1_000,
            hosts: vec!["192.168.1.10".into(), "10.0.0.2".into()],
            port: 47820,
            cert_sha256: &fp,
            server_id: "srv_1a",
            server_name: "Gaming Rig",
        });
        assert_eq!(
            info.uri,
            format!("sounder://pair?v=1&h=192.168.1.10,10.0.0.2&p=47820&c=ABCD2345&fp={fp}&id=srv_1a&n=Gaming%20Rig")
        );
        assert_eq!(info.fingerprint_short, "0123 4567");
        assert_eq!(info.hosts.len(), 2);
        assert_eq!(info.port, 47820);
        assert_eq!(info.expires_at, 1_000);
        assert!(info.qr_svg.starts_with("<?xml"));
        assert!(info.qr_svg.contains("fill=\"#000000\""));
        assert!(info.qr_svg.contains("fill=\"#ffffff\""));
    }

    #[test]
    fn qr_is_at_least_256px() {
        let svg = qr_svg("sounder://pair?v=1");
        let width: u32 = svg
            .split("width=\"")
            .nth(1)
            .and_then(|s| s.split('"').next())
            .and_then(|s| s.parse().ok())
            .expect("width attribute");
        assert!(width >= QR_MIN_PX, "{width}");
    }

    #[test]
    fn oversized_qr_data_is_handled() {
        assert_eq!(qr_svg(&"x".repeat(10_000)), "");
    }
}
