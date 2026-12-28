//! Bundled data files (`data/*.yaml|json`) and the lenient feed-document parser shared by the
//! bundled registry, the remote feed and its on-disk cache.

use std::collections::HashSet;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sounder_model::{Facet, SourceInfo, TrendingItem, ValorantAgent};

use crate::{ContentError, Result};

const SOURCES_YAML: &str = include_str!("../data/sources.yaml");
const TRENDING_YAML: &str = include_str!("../data/trending.yaml");
const AGENTS_JSON: &str = include_str!("../data/agents.json");

/// Fallback feed date when no document carries `updatedAt`.
const FALLBACK_UPDATED_AT: &str = "2026-12-28";

/// Schema of `sources.yaml`, `trending.yaml` and the optional remote feed (JSON or YAML).
///
/// ```yaml
/// updatedAt: "2026-12-28"
/// sources:   [ SourceInfo, … ]   # camelCase fields, see sounder_model::SourceInfo
/// trending:  [ TrendingItem, … ]
/// ```
///
/// Either list may be omitted. A remote feed's `sources` are merged into the bundled registry by
/// `id`; an entry for a bundled id may be partial (missing fields are taken from the bundled entry),
/// so `sources: [{id: tiktok, enabled: false}]` is a complete kill-switch feed. A non-empty remote
/// `trending` list replaces the bundled one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct FeedDocument {
    /// ISO date (YYYY-MM-DD) the document was curated.
    pub updated_at: Option<String>,
    /// Source registry entries.
    pub sources: Vec<SourceInfo>,
    /// Curated trending entries.
    pub trending: Vec<TrendingItem>,
}

/// Parse a feed document leniently.
///
/// JSON is detected by a leading `{`, anything else is parsed as YAML. Individual malformed
/// entries (missing fields, unknown enum values, non-http trending links) are skipped with a
/// warning instead of failing the whole document; unknown or derived facet keys in tag maps are
/// dropped; duplicate ids keep the first entry. Missing `enabled` defaults to `true`, missing
/// `defaultTags`/`tags` to empty, missing `description`/`verifiedAt` to `""`. A source entry whose
/// id is in the bundled registry inherits the bundled entry's fields it doesn't set.
///
/// Fails only when the text isn't JSON/YAML or contains neither a `sources` nor a `trending` list.
pub fn parse_feed_document(text: &str) -> Result<FeedDocument> {
    parse_with_base(text, bundled_sources())
}

/// [`parse_feed_document`] with an explicit base registry for partial source entries.
fn parse_with_base(text: &str, base: &[SourceInfo]) -> Result<FeedDocument> {
    let text = text.trim_start_matches('\u{feff}').trim();
    let root: Value = if text.starts_with('{') {
        serde_json::from_str(text).map_err(|e| ContentError::Parse(format!("feed JSON: {e}")))?
    } else {
        serde_yaml_ng::from_str(text).map_err(|e| ContentError::Parse(format!("feed YAML: {e}")))?
    };
    let Value::Object(root) = root else {
        return Err(ContentError::Parse("feed: top level must be a mapping".into()));
    };
    let sources_val = root.get("sources");
    let trending_val = root.get("trending");
    if !matches!(sources_val, Some(Value::Array(_))) && !matches!(trending_val, Some(Value::Array(_))) {
        return Err(ContentError::Parse("feed: neither `sources` nor `trending` list present".into()));
    }

    let updated_at = root.get("updatedAt").and_then(Value::as_str).map(|s| s.trim().to_string()).filter(|s| !s.is_empty());

    let mut sources = Vec::new();
    let mut seen = HashSet::new();
    for item in sources_val.and_then(Value::as_array).into_iter().flatten() {
        match parse_source(item, base) {
            Ok(src) if seen.insert(src.id.clone()) => sources.push(src),
            Ok(src) => tracing::warn!(id = %src.id, "feed: duplicate source id skipped"),
            Err(e) => tracing::warn!("feed: skipping source entry: {e}"),
        }
    }

    let mut trending = Vec::new();
    let mut seen = HashSet::new();
    for item in trending_val.and_then(Value::as_array).into_iter().flatten() {
        match parse_trending(item) {
            Ok(t) if seen.insert(t.id.clone()) => trending.push(t),
            Ok(t) => tracing::warn!(id = %t.id, "feed: duplicate trending id skipped"),
            Err(e) => tracing::warn!("feed: skipping trending entry: {e}"),
        }
    }

    Ok(FeedDocument { updated_at, sources, trending })
}

fn parse_source(item: &Value, base: &[SourceInfo]) -> std::result::Result<SourceInfo, String> {
    let Value::Object(entry) = item else { return Err("not a mapping".into()) };
    let id = entry.get("id").and_then(Value::as_str).unwrap_or_default();
    let mut obj = match base.iter().find(|s| s.id == id).map(serde_json::to_value) {
        Some(Ok(Value::Object(inherited))) => inherited,
        _ => Map::new(),
    };
    obj.extend(entry.iter().map(|(k, v)| (k.clone(), v.clone())));
    obj.entry("enabled").or_insert(Value::Bool(true));
    obj.entry("description").or_insert_with(|| Value::String(String::new()));
    obj.entry("verifiedAt").or_insert_with(|| Value::String(String::new()));
    sanitize_tags(&mut obj, "defaultTags");
    let src: SourceInfo = serde_json::from_value(Value::Object(obj)).map_err(|e| e.to_string())?;
    if src.id.trim().is_empty() || src.name.trim().is_empty() {
        return Err("empty id or name".into());
    }
    Ok(src)
}

fn parse_trending(item: &Value) -> std::result::Result<TrendingItem, String> {
    let Value::Object(obj) = item else { return Err("not a mapping".into()) };
    let mut obj = obj.clone();
    obj.entry("trendPeriod").or_insert_with(|| Value::String("classic".into()));
    sanitize_tags(&mut obj, "tags");
    let t: TrendingItem = serde_json::from_value(Value::Object(obj)).map_err(|e| e.to_string())?;
    if t.id.trim().is_empty() || t.title.trim().is_empty() || t.source_id.trim().is_empty() {
        return Err("empty id, title or sourceId".into());
    }
    match url::Url::parse(&t.url) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => Ok(t),
        _ => Err(format!("{}: url is not an http(s) link", t.id)),
    }
}

/// Keep only stored facet keys; coerce a single string value into a one-element list; drop
/// non-string and empty values.
fn sanitize_tags(obj: &mut Map<String, Value>, key: &str) {
    let cleaned: Map<String, Value> = match obj.get(key) {
        Some(Value::Object(tags)) => tags
            .iter()
            .filter(|(k, _)| Facet::from_key(k).is_some_and(|f| !f.is_derived()))
            .filter_map(|(k, v)| {
                let values: Vec<Value> = match v {
                    Value::String(s) => vec![Value::String(s.trim().to_string())],
                    Value::Array(items) => items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|s| Value::String(s.trim().to_string()))
                        .collect(),
                    _ => Vec::new(),
                };
                let values: Vec<Value> = values.into_iter().filter(|v| v.as_str().is_some_and(|s| !s.is_empty())).collect();
                (!values.is_empty()).then(|| (k.clone(), Value::Array(values)))
            })
            .collect(),
        _ => Map::new(),
    };
    obj.insert(key.to_string(), Value::Object(cleaned));
}

fn bundled_doc(cell: &'static OnceLock<FeedDocument>, text: &str, name: &str) -> &'static FeedDocument {
    cell.get_or_init(|| match parse_with_base(text, &[]) {
        Ok(doc) => doc,
        Err(e) => {
            tracing::error!("bundled {name} is invalid: {e}");
            FeedDocument::default()
        }
    })
}

fn sources_doc() -> &'static FeedDocument {
    static CELL: OnceLock<FeedDocument> = OnceLock::new();
    bundled_doc(&CELL, SOURCES_YAML, "sources.yaml")
}

fn trending_doc() -> &'static FeedDocument {
    static CELL: OnceLock<FeedDocument> = OnceLock::new();
    bundled_doc(&CELL, TRENDING_YAML, "trending.yaml")
}

/// Bundled source registry.
pub(crate) fn bundled_sources() -> &'static [SourceInfo] {
    &sources_doc().sources
}

/// Bundled trending feed (unfiltered).
pub(crate) fn bundled_trending() -> &'static [TrendingItem] {
    &trending_doc().trending
}

/// `updatedAt` of the bundled trending feed.
pub(crate) fn bundled_updated_at() -> &'static str {
    trending_doc()
        .updated_at
        .as_deref()
        .or(sources_doc().updated_at.as_deref())
        .unwrap_or(FALLBACK_UPDATED_AT)
}

/// Bundled Valorant agents (`data/agents.json`).
pub(crate) fn bundled_agents() -> &'static [ValorantAgent] {
    static CELL: OnceLock<Vec<ValorantAgent>> = OnceLock::new();
    CELL.get_or_init(|| match serde_json::from_str::<Vec<ValorantAgent>>(AGENTS_JSON) {
        Ok(list) => list,
        Err(e) => {
            tracing::error!("bundled agents.json is invalid: {e}");
            Vec::new()
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_files_parse_completely() {
        // Every entry must survive the lenient parser (no silently skipped items).
        let raw: serde_yaml_ng::Value = serde_yaml_ng::from_str(SOURCES_YAML).unwrap();
        let n = raw.get("sources").and_then(|v| v.as_sequence()).map_or(0, |s| s.len());
        assert_eq!(bundled_sources().len(), n);
        assert!(n >= 25);
        let raw: serde_yaml_ng::Value = serde_yaml_ng::from_str(TRENDING_YAML).unwrap();
        let n = raw.get("trending").and_then(|v| v.as_sequence()).map_or(0, |s| s.len());
        assert_eq!(bundled_trending().len(), n);
        assert!(n >= 40);
        assert_eq!(bundled_agents().len(), sounder_model::VALORANT_AGENTS.len());
        assert_eq!(bundled_updated_at(), "2026-12-28");
    }

    #[test]
    fn lenient_parser_skips_bad_entries() {
        let doc = parse_feed_document(
            r#"{
              "updatedAt": "2027-01-04",
              "sources": [
                {"id": "tiktok", "name": "TikTok", "url": "https://www.tiktok.com/", "mode": "urlImport",
                 "license": "personalUse", "enabled": false, "defaultTags": {"category": "memes", "source": ["x"], "bogus": ["y"]}},
                {"id": "broken", "name": "Broken", "mode": "notAMode"},
                {"id": "tiktok", "name": "Dup", "url": "", "mode": "api", "license": "unknown"},
                42
              ],
              "trending": [
                {"id": "a", "title": "A", "sourceId": "myinstants", "url": "javascript:alert(1)"},
                {"id": "b", "title": "B", "sourceId": "myinstants", "url": "https://www.myinstants.com/en/search/?name=b"}
              ]
            }"#,
        )
        .unwrap();
        assert_eq!(doc.updated_at.as_deref(), Some("2027-01-04"));
        assert_eq!(doc.sources.len(), 1);
        let s = &doc.sources[0];
        assert!(!s.enabled);
        assert_eq!(s.name, "TikTok");
        assert_eq!(s.default_tags.get(&Facet::Category), Some(&vec!["memes".to_string()]));
        assert!(!s.default_tags.contains_key(&Facet::Source));
        assert_eq!(doc.trending.len(), 1);
        assert_eq!(doc.trending[0].id, "b");
        assert_eq!(doc.trending[0].trend_period, "classic");
    }

    #[test]
    fn parser_rejects_documents_without_lists() {
        assert!(parse_feed_document("{}").is_err());
        assert!(parse_feed_document("[1, 2]").is_err());
        assert!(parse_feed_document("just text").is_err());
        assert!(parse_feed_document("{not json").is_err());
        assert!(parse_feed_document("sources: []").is_ok());
    }

    #[test]
    fn partial_entries_inherit_bundled_fields() {
        let doc = parse_feed_document("sources:\n  - id: tiktok\n    enabled: false\n  - id: unknown-site\n    enabled: false\n").unwrap();
        assert_eq!(doc.sources.len(), 1, "a partial entry for an unknown id is skipped");
        let bundled = bundled_sources().iter().find(|s| s.id == "tiktok").unwrap();
        assert_eq!(doc.sources[0], SourceInfo { enabled: false, ..bundled.clone() });
    }
}
