//! Valorant agents from valorant-api.com (unofficial, community-run), cached for 24 h in
//! `cache_dir/valorant-agents.json`, with the bundled list as the final fallback.
//!
//! Only names, roles, UUIDs, icon URLs and ability names are used. The API's per-agent
//! `voiceLine` field is `null` for every agent, so no audio is fetched from it.

use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sounder_model::{AgentAbility, VALORANT_AGENTS, ValorantAgent, agent_id_from_name};

use crate::files::{now_ms, write_atomic};
use crate::{ContentError, ContentService, Result, data, http};

const CACHE_FILE: &str = "valorant-agents.json";
const CACHE_TTL_MS: i64 = 24 * 60 * 60 * 1000;
const MAX_API_BYTES: u64 = 8 * 1024 * 1024;
const API_TIMEOUT: Duration = Duration::from_secs(20);
const SOURCE_ID: &str = "valorant-api";
const ROLES: &[&str] = &["duelist", "initiator", "controller", "sentinel"];
const SLOT_ORDER: &[&str] = &["Ability1", "Ability2", "Grenade", "Ultimate", "Passive"];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CachedAgents {
    fetched_at_ms: i64,
    source_url: String,
    agents: Vec<ValorantAgent>,
}

fn cache_path(cache_dir: &Path) -> PathBuf {
    cache_dir.join(CACHE_FILE)
}

fn slot_rank(slot: &str) -> usize {
    SLOT_ORDER.iter().position(|s| s.eq_ignore_ascii_case(slot)).unwrap_or(SLOT_ORDER.len())
}

fn agent_from_json(v: &Value) -> Option<ValorantAgent> {
    if v.get("isPlayableCharacter").and_then(Value::as_bool) == Some(false) {
        return None;
    }
    let name = v.get("displayName").and_then(Value::as_str).map(str::trim).filter(|n| !n.is_empty())?;
    let id = agent_id_from_name(name);
    if id.is_empty() {
        return None;
    }
    let api_role = v
        .get("role")
        .and_then(|r| r.get("displayName"))
        .and_then(Value::as_str)
        .map(|r| r.trim().to_ascii_lowercase())
        .filter(|r| ROLES.contains(&r.as_str()));
    let known_role = VALORANT_AGENTS.iter().find(|(aid, _, _)| *aid == id).map(|(_, _, role)| role.to_string());
    let role = api_role.or(known_role)?;
    let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    let icon_url = text("displayIcon").filter(|u| u.starts_with("https://") || u.starts_with("http://"));
    let mut abilities: Vec<AgentAbility> = v
        .get("abilities")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|a| {
                    let slot = a.get("slot").and_then(Value::as_str)?.trim().to_string();
                    let name = a.get("displayName").and_then(Value::as_str)?.trim().to_string();
                    (!slot.is_empty() && !name.is_empty()).then_some(AgentAbility { slot, name })
                })
                .collect()
        })
        .unwrap_or_default();
    abilities.sort_by_key(|a| slot_rank(&a.slot));
    Some(ValorantAgent { id, name: name.to_string(), role, uuid: text("uuid"), icon_url, abilities })
}

/// Parse a valorant-api.com `/v1/agents` response: playable agents, sorted by id, deduplicated.
/// Entries that lack a name or a known role are skipped; an empty result is an error.
pub(crate) fn parse_agents_response(json: &str) -> Result<Vec<ValorantAgent>> {
    let v: Value = serde_json::from_str(json).map_err(|e| ContentError::Parse(format!("valorant-api.com: {e}")))?;
    let list = v
        .get("data")
        .and_then(Value::as_array)
        .ok_or_else(|| ContentError::Parse("valorant-api.com: no `data` array".into()))?;
    let mut agents: Vec<ValorantAgent> = list.iter().filter_map(agent_from_json).collect();
    agents.sort_by(|a, b| a.id.cmp(&b.id));
    agents.dedup_by(|a, b| a.id == b.id);
    if agents.is_empty() {
        return Err(ContentError::Parse("valorant-api.com returned no playable agents".into()));
    }
    Ok(agents)
}

impl ContentService {
    pub(crate) async fn valorant_agents_impl(&self, use_api: bool) -> Vec<ValorantAgent> {
        let bundled = || data::bundled_agents().to_vec();
        if !use_api {
            return bundled();
        }
        if self.source(SOURCE_ID).is_some_and(|s| !s.enabled) {
            tracing::info!("valorant-api source disabled; using the bundled agent list");
            return bundled();
        }
        let url = self.endpoints.valorant_agents.clone();
        let cached = self.read_agents_cache(&url).await;
        if let Some(c) = &cached
            && (0..CACHE_TTL_MS).contains(&(now_ms() - c.fetched_at_ms))
        {
            return c.agents.clone();
        }
        match self.fetch_agents(&url).await {
            Ok(agents) => {
                self.write_agents_cache(&url, &agents).await;
                agents
            }
            Err(e) => {
                tracing::warn!("valorant-api.com unavailable: {e}");
                match cached {
                    Some(c) => c.agents,
                    None => bundled(),
                }
            }
        }
    }

    async fn fetch_agents(&self, url: &str) -> Result<Vec<ValorantAgent>> {
        let text = http::get_text(&self.client, url, MAX_API_BYTES, API_TIMEOUT, &[("Accept", "application/json")]).await?;
        parse_agents_response(&text)
    }

    async fn read_agents_cache(&self, url: &str) -> Option<CachedAgents> {
        let text = tokio::fs::read_to_string(cache_path(&self.config.cache_dir)).await.ok()?;
        let cached: CachedAgents = serde_json::from_str(&text).map_err(|e| tracing::warn!("agents cache unreadable: {e}")).ok()?;
        (cached.source_url == url && !cached.agents.is_empty()).then_some(cached)
    }

    async fn write_agents_cache(&self, url: &str, agents: &[ValorantAgent]) {
        let cached = CachedAgents { fetched_at_ms: now_ms(), source_url: url.to_string(), agents: agents.to_vec() };
        match serde_json::to_vec_pretty(&cached) {
            Ok(bytes) => {
                if let Err(e) = write_atomic(&cache_path(&self.config.cache_dir), &bytes).await {
                    tracing::warn!("couldn't write agents cache: {e}");
                }
            }
            Err(e) => tracing::warn!("couldn't serialize agents cache: {e}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FIXTURE: &str = include_str!("../tests/fixtures/valorant_api_agents.json");

    #[test]
    fn parses_fixture() {
        let agents = parse_agents_response(FIXTURE).unwrap();
        let ids: Vec<&str> = agents.iter().map(|a| a.id.as_str()).collect();
        assert!(ids.windows(2).all(|w| w[0] < w[1]), "sorted: {ids:?}");
        let kayo = agents.iter().find(|a| a.id == "kay-o").expect("KAY/O");
        assert_eq!(kayo.name, "KAY/O");
        assert_eq!(kayo.role, "initiator");
        let slots: Vec<&str> = kayo.abilities.iter().map(|a| a.slot.as_str()).collect();
        assert_eq!(slots, ["Ability1", "Ability2", "Grenade", "Ultimate"]);
        assert_eq!(kayo.abilities[3].name, "NULL/cmd");
        assert!(kayo.icon_url.as_deref().is_some_and(|u| u.starts_with("https://media.valorant-api.com/")));
    }

    #[test]
    fn rejects_empty_and_skips_bad_entries() {
        assert!(parse_agents_response(r#"{"status":200,"data":[]}"#).is_err());
        assert!(parse_agents_response("<html>").is_err());
        let json = r#"{"data":[
            {"displayName":"Sova","isPlayableCharacter":false,"role":{"displayName":"Initiator"}},
            {"displayName":"","role":{"displayName":"Duelist"}},
            {"displayName":"Newagent","role":{"displayName":"Wizard"}},
            {"displayName":"Jett","role":null,"abilities":[{"slot":"Ultimate","displayName":"Blade Storm"},{"slot":"Passive","displayName":""}]}
        ]}"#;
        let agents = parse_agents_response(json).unwrap();
        assert_eq!(agents.len(), 1);
        assert_eq!(agents[0].role, "duelist", "role falls back to the built-in table");
        assert_eq!(agents[0].abilities.len(), 1);
    }
}
