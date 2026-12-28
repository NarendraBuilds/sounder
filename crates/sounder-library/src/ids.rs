//! Identifier and clock helpers.

use std::time::{SystemTime, UNIX_EPOCH};

/// Clip id prefix.
pub(crate) const CLIP: &str = "c_";
/// Collection id prefix.
pub(crate) const COLLECTION: &str = "col_";
/// Preset id prefix.
pub(crate) const PRESET: &str = "p_";
/// Hotkey id prefix.
pub(crate) const HOTKEY: &str = "hk_";
/// Profile id prefix.
pub(crate) const PROFILE: &str = "pr_";
/// Paired device id prefix.
pub(crate) const DEVICE: &str = "d_";

/// New random id with the given type prefix (`c_3f2a…`, 128 random bits).
pub(crate) fn new_id(prefix: &str) -> String {
    format!("{prefix}{}", uuid::Uuid::new_v4().simple())
}

/// Current Unix time in milliseconds.
pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis().min(i64::MAX as u128) as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_prefixed_and_unique() {
        let a = new_id(CLIP);
        let b = new_id(CLIP);
        assert!(a.starts_with("c_"));
        assert_eq!(a.len(), 2 + 32);
        assert_ne!(a, b);
        assert!(new_id(COLLECTION).starts_with("col_"));
        assert!(new_id(DEVICE).starts_with("d_"));
    }

    #[test]
    fn clock_is_sane() {
        assert!(now_ms() > 1_600_000_000_000);
    }
}
