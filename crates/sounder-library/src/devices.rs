//! Paired deck devices. Only the SHA-256 of each bearer token is stored; verification is
//! constant-time. Device changes do not bump the library version (they are not library content).

use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use sounder_model::{DeviceId, PairedDevice};

use crate::{DbResultExt, Library, LibraryError, Result, ids};

/// Bytes of entropy in a bearer token.
const TOKEN_BYTES: usize = 32;
const MAX_NAME_CHARS: usize = 64;
const MAX_PLATFORM_CHARS: usize = 64;

const BASE64URL: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Unpadded base64url encoding (RFC 4648 §5).
pub(crate) fn base64url(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], chunk.get(1).copied().unwrap_or(0), chunk.get(2).copied().unwrap_or(0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        let chars = chunk.len() + 1;
        for i in 0..chars {
            let idx = (n >> (18 - 6 * i)) & 0x3f;
            out.push(BASE64URL[idx as usize] as char);
        }
    }
    out
}

fn sha256(token: &str) -> Vec<u8> {
    Sha256::digest(token.as_bytes()).as_slice().to_vec()
}

/// Compare two byte strings in time independent of where they differ.
pub(crate) fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b) {
        diff |= x ^ y;
    }
    std::hint::black_box(diff) == 0
}

fn device_from_row(r: &rusqlite::Row<'_>) -> rusqlite::Result<PairedDevice> {
    Ok(PairedDevice {
        id: r.get(0)?,
        name: r.get(1)?,
        platform: r.get(2)?,
        paired_at: r.get(3)?,
        last_seen_at: r.get(4)?,
        connected: false,
        rtt_ms: None,
    })
}

fn load_devices(conn: &Connection) -> Result<Vec<PairedDevice>> {
    let mut stmt = conn
        .prepare_cached("SELECT id, name, platform, paired_at, last_seen_at FROM paired_devices ORDER BY paired_at, id")
        .db()?;
    let rows = stmt.query_map([], device_from_row).db()?;
    rows.collect::<rusqlite::Result<Vec<_>>>().db()
}

fn clean(s: &str, max: usize, fallback: &str) -> String {
    let s: String = s.trim().chars().filter(|c| !c.is_control()).take(max).collect();
    if s.is_empty() { fallback.to_owned() } else { s }
}

impl Library {
    /// Every paired device in pairing order (`connected`/`rtt_ms` are filled in by the deck server).
    pub fn paired_devices(&self) -> Result<Vec<PairedDevice>> {
        self.read(load_devices)
    }

    /// Register a device; returns it plus the bearer token (only its SHA-256 is stored).
    /// The token is 32 random bytes, base64url-encoded without padding.
    pub fn add_paired_device(&self, name: &str, platform: &str) -> Result<(PairedDevice, String)> {
        let mut raw = [0u8; TOKEN_BYTES];
        rand::fill(&mut raw[..]);
        let token = base64url(&raw);
        let device = PairedDevice {
            id: ids::new_id(ids::DEVICE),
            name: clean(name, MAX_NAME_CHARS, "Deck"),
            platform: clean(platform, MAX_PLATFORM_CHARS, "unknown"),
            paired_at: ids::now_ms(),
            last_seen_at: None,
            connected: false,
            rtt_ms: None,
        };
        self.read(|conn| {
            conn.execute(
                "INSERT INTO paired_devices (id, name, platform, token_sha256, paired_at, last_seen_at) \
                 VALUES (?1, ?2, ?3, ?4, ?5, NULL)",
                params![device.id, device.name, device.platform, sha256(&token), device.paired_at],
            )
            .db()
        })?;
        Ok((device, token))
    }

    /// Constant-time token check. Unknown devices verify as `false`.
    pub fn verify_device_token(&self, id: &DeviceId, token: &str) -> Result<bool> {
        let stored: Option<Vec<u8>> = self.read(|conn| {
            conn.query_row("SELECT token_sha256 FROM paired_devices WHERE id = ?1", [id], |r| r.get(0))
                .optional()
                .db()
        })?;
        let presented = sha256(token);
        Ok(match stored {
            Some(stored) => constant_time_eq(&stored, &presented),
            None => {
                // Same amount of work for unknown ids.
                let _ = constant_time_eq(&presented, &[0u8; 32]);
                false
            }
        })
    }

    /// Record that a device was seen now.
    pub fn touch_device(&self, id: &DeviceId) -> Result<()> {
        let n = self.read(|conn| {
            conn.execute("UPDATE paired_devices SET last_seen_at = ?2 WHERE id = ?1", params![id, ids::now_ms()]).db()
        })?;
        if n == 0 {
            return Err(LibraryError::NotFound(format!("device {id}")));
        }
        Ok(())
    }

    /// Forget a paired device (its token stops verifying).
    pub fn remove_paired_device(&self, id: &DeviceId) -> Result<()> {
        let n = self.read(|conn| conn.execute("DELETE FROM paired_devices WHERE id = ?1", [id]).db())?;
        if n == 0 {
            return Err(LibraryError::NotFound(format!("device {id}")));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_vectors() {
        // RFC 4648 test vectors, unpadded.
        assert_eq!(base64url(b""), "");
        assert_eq!(base64url(b"f"), "Zg");
        assert_eq!(base64url(b"fo"), "Zm8");
        assert_eq!(base64url(b"foo"), "Zm9v");
        assert_eq!(base64url(b"foob"), "Zm9vYg");
        assert_eq!(base64url(b"fooba"), "Zm9vYmE");
        assert_eq!(base64url(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64url(&[0xfb, 0xff]), "-_8");
        assert_eq!(base64url(&[0u8; 32]).len(), 43);
    }

    #[test]
    fn constant_time_compare() {
        assert!(constant_time_eq(b"abc", b"abc"));
        assert!(!constant_time_eq(b"abc", b"abd"));
        assert!(!constant_time_eq(b"abc", b"ab"));
        assert!(constant_time_eq(b"", b""));
    }

    #[test]
    fn sha256_is_32_bytes() {
        assert_eq!(sha256("token").len(), 32);
        assert_ne!(sha256("a"), sha256("b"));
    }
}
