//! Remote registry/trending feed: fetch, cache (`cache_dir/feed.json`) and merge with the bundled data.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sounder_model::{ExploreFeed, SourceInfo, TrendingItem};

use crate::data::{self, FeedDocument, parse_feed_document};
use crate::{ContentService, Result, http};

/// Largest accepted remote feed.
const MAX_FEED_BYTES: u64 = 2 * 1024 * 1024;
/// Timeout of one feed request.
const FEED_TIMEOUT: Duration = Duration::from_secs(15);
/// After a failed fetch, non-refresh calls don't retry for this long.
const RETRY_AFTER: Duration = Duration::from_secs(5 * 60);
const CACHE_FILE: &str = "feed.json";

/// On-disk cache of the last successfully fetched remote feed.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedFeed {
    /// The URL the document was fetched from (a cache for another URL is ignored).
    feed_url: String,
    fetched_at_ms: i64,
    document: FeedDocument,
}

/// Mutable feed state of a [`ContentService`]. Never held across an `.await`.
#[derive(Debug, Default)]
pub(crate) struct FeedState {
    /// Remote document (fetched this session or loaded from the cache).
    pub remote: Option<FeedDocument>,
    /// A fetch succeeded during this session.
    fetched_this_session: bool,
    /// When the last fetch failed (for the retry back-off).
    last_failure: Option<Instant>,
    /// The most recent fetch attempt failed.
    last_attempt_failed: bool,
}

impl FeedState {
    /// Load the cached remote feed, if it was fetched from `feed_url`.
    pub(crate) fn from_cache(cache_dir: &Path, feed_url: Option<&str>) -> Self {
        let Some(feed_url) = feed_url else { return Self::default() };
        let path = cache_path(cache_dir);
        let remote = match std::fs::read_to_string(&path) {
            Ok(text) => match serde_json::from_str::<serde_json::Value>(&text) {
                Ok(v) if v.get("feedUrl").and_then(|u| u.as_str()) == Some(feed_url) => v
                    .get("document")
                    .map(|d| d.to_string())
                    .and_then(|d| parse_feed_document(&d).map_err(|e| tracing::warn!("feed cache: {e}")).ok()),
                Ok(_) => None,
                Err(e) => {
                    tracing::warn!("feed cache {} unreadable: {e}", path.display());
                    None
                }
            },
            Err(_) => None,
        };
        Self { remote, ..Self::default() }
    }
}

fn cache_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join(CACHE_FILE)
}

/// Bundled registry overridden (same id) and extended (new id) by the remote entries.
pub(crate) fn merge_sources(bundled: &[SourceInfo], remote: Option<&[SourceInfo]>) -> Vec<SourceInfo> {
    let mut out: Vec<SourceInfo> = bundled.to_vec();
    for r in remote.unwrap_or_default() {
        match out.iter_mut().find(|s| s.id == r.id) {
            Some(slot) => *slot = r.clone(),
            None => out.push(r.clone()),
        }
    }
    out
}

/// Trending items whose source exists and is enabled.
pub(crate) fn visible_trending(items: &[TrendingItem], sources: &[SourceInfo]) -> Vec<TrendingItem> {
    items
        .iter()
        .filter(|t| sources.iter().any(|s| s.id == t.source_id && s.enabled))
        .cloned()
        .collect()
}

impl ContentService {
    fn remote_feed_url(&self) -> Option<&str> {
        self.config.remote_feed_url.as_deref().map(str::trim).filter(|u| !u.is_empty())
    }

    pub(crate) async fn explore_feed_impl(&self, refresh: bool) -> ExploreFeed {
        let mut offline = false;
        if let Some(url) = self.remote_feed_url() {
            let should_fetch = refresh
                || self.feed_state(|s| {
                    !s.fetched_this_session && s.last_failure.is_none_or(|t| t.elapsed() >= RETRY_AFTER)
                });
            if should_fetch {
                match self.fetch_remote_feed(url).await {
                    Ok(doc) => {
                        self.write_feed_cache(url, &doc).await;
                        self.feed_state_mut(|s| {
                            s.remote = Some(doc);
                            s.fetched_this_session = true;
                            s.last_failure = None;
                            s.last_attempt_failed = false;
                        });
                    }
                    Err(e) => {
                        tracing::warn!("remote feed {url} unavailable: {e}");
                        self.feed_state_mut(|s| {
                            s.last_failure = Some(Instant::now());
                            s.last_attempt_failed = true;
                        });
                    }
                }
            }
            offline = self.feed_state(|s| s.last_attempt_failed);
        }

        let (sources, trending, updated_at) = self.feed_state(|s| {
            let remote = s.remote.as_ref();
            let sources = merge_sources(data::bundled_sources(), remote.map(|d| d.sources.as_slice()));
            let trending_src = match remote {
                Some(d) if !d.trending.is_empty() => d.trending.as_slice(),
                _ => data::bundled_trending(),
            };
            let trending = visible_trending(trending_src, &sources);
            let updated_at = remote
                .and_then(|d| d.updated_at.clone())
                .unwrap_or_else(|| data::bundled_updated_at().to_string());
            (sources, trending, updated_at)
        });
        ExploreFeed { updated_at, trending, sources, offline }
    }

    async fn fetch_remote_feed(&self, url: &str) -> Result<FeedDocument> {
        let text = http::get_text(&self.client, url, MAX_FEED_BYTES, FEED_TIMEOUT, &[]).await?;
        parse_feed_document(&text)
    }

    async fn write_feed_cache(&self, url: &str, doc: &FeedDocument) {
        let cached = CachedFeed { feed_url: url.to_string(), fetched_at_ms: crate::files::now_ms(), document: doc.clone() };
        match serde_json::to_vec_pretty(&cached) {
            Ok(bytes) => {
                if let Err(e) = crate::files::write_atomic(&cache_path(&self.config.cache_dir), &bytes).await {
                    tracing::warn!("couldn't write feed cache: {e}");
                }
            }
            Err(e) => tracing::warn!("couldn't serialize feed cache: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::{IntegrationMode, License};
    use std::collections::BTreeMap;

    fn src(id: &str, enabled: bool) -> SourceInfo {
        SourceInfo {
            id: id.into(),
            name: id.to_uppercase(),
            url: format!("https://{id}.example/"),
            description: String::new(),
            mode: IntegrationMode::UrlImport,
            license: License::PersonalUse,
            tos_url: None,
            verified_at: "2026-12-28".into(),
            enabled,
            notes: None,
            default_tags: BTreeMap::new(),
        }
    }

    #[test]
    fn merge_overrides_and_appends() {
        let bundled = vec![src("a", true), src("b", true)];
        let remote = vec![src("b", false), src("c", true)];
        let merged = merge_sources(&bundled, Some(&remote));
        let ids: Vec<_> = merged.iter().map(|s| (s.id.as_str(), s.enabled)).collect();
        assert_eq!(ids, [("a", true), ("b", false), ("c", true)]);
        assert_eq!(merge_sources(&bundled, None), bundled);
    }

    #[test]
    fn trending_of_disabled_or_unknown_sources_is_hidden() {
        let sources = vec![src("a", true), src("b", false)];
        let item = |id: &str, source: &str| TrendingItem {
            id: id.into(),
            title: id.into(),
            source_id: source.into(),
            url: "https://example.com/".into(),
            tags: BTreeMap::new(),
            trend_period: "classic".into(),
            description: None,
            emoji: None,
        };
        let items = vec![item("1", "a"), item("2", "b"), item("3", "zzz")];
        let visible = visible_trending(&items, &sources);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, "1");
    }

    #[test]
    fn cache_for_another_url_is_ignored() {
        let dir = tempfile::tempdir().unwrap();
        let doc = FeedDocument { updated_at: None, sources: vec![src("a", false)], trending: vec![] };
        let cached = CachedFeed { feed_url: "https://one.example/feed.json".into(), fetched_at_ms: 0, document: doc };
        std::fs::write(cache_path(dir.path()), serde_json::to_vec(&cached).unwrap()).unwrap();
        assert!(FeedState::from_cache(dir.path(), Some("https://one.example/feed.json")).remote.is_some());
        assert!(FeedState::from_cache(dir.path(), Some("https://two.example/feed.json")).remote.is_none());
        assert!(FeedState::from_cache(dir.path(), None).remote.is_none());
    }
}
