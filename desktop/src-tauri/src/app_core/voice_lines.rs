//! Valorant voice lines from the Valorant Wiki: list an agent's lines (with their library state),
//! preview one, and import lines through the regular import pipeline.
//!
//! The webview only ever sends an agent id and line ids; the agent is resolved here and the
//! content service maps line ids to the audio URLs it extracted from the wiki page.
//!
//! Imports run at most [`MAX_PARALLEL_DOWNLOADS`] at a time across all calls, emit
//! `app://voice-line-import` per finished line and can be cancelled with
//! [`AppCore::cancel_voice_line_import`]. A line whose audio URL is already in the library (or is
//! being imported by another call) is skipped.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use parking_lot::Mutex;
use sounder_content::{ContentError, ContentService, DownloadedAudio, voice_line_key, voice_line_misleading, voice_line_tags};
use sounder_model::{
    AgentVoiceLines, ClipPatch, Facet, ImportOptions, ValorantAgent, VoiceLine, VoiceLineImportSummary, VoiceLineProgress,
    VoiceLineResult, VoiceLineStatus,
};
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinSet;

use super::imports::{ScratchDir, merge_download_options};
use super::{AppCore, CoreError, CoreResult};
use crate::events::{EV_VOICE_LINE_IMPORT, emit};

/// Downloads running at the same time (all calls together): gentle on the wiki's CDN.
pub const MAX_PARALLEL_DOWNLOADS: usize = 2;
/// Most lines one `import_voice_lines` call accepts (agents have ~500).
pub const MAX_LINES_PER_IMPORT: usize = 2_000;

/// Start of the error shown when the wiki can't be reached (the UI keys its offline state on it).
pub const WIKI_OFFLINE: &str = "Couldn't reach the Valorant Wiki";
/// Start of the error shown when the page no longer has the expected layout.
pub const WIKI_CHANGED: &str = "The Valorant Wiki page changed";
/// Part of the error shown when the source is switched off in the registry.
pub const WIKI_DISABLED: &str = "switched off";

/// Facets an imported line's tags replace outright (the auto-tagger guesses them from the
/// transcript, e.g. another agent's name in an interaction line).
const REPLACED_FACETS: &[Facet] = &[Facet::Category, Facet::Agent, Facet::Role, Facet::LineType, Facet::Language, Facet::MemeType];

/// Shared state of voice-line imports.
pub(super) struct VoiceLineJobs {
    permits: Arc<Semaphore>,
    /// Bumped by every cancel; a job stops when the value differs from the one it started with.
    cancel: watch::Sender<u64>,
    /// Audio URL keys being imported right now.
    in_flight: Mutex<HashSet<String>>,
    /// Audio URL key → clip id of the lines imported since start (by any call): a call checks
    /// these besides the library snapshot it took when it started.
    added: Mutex<HashMap<String, String>>,
}

impl Default for VoiceLineJobs {
    fn default() -> Self {
        Self {
            permits: Arc::new(Semaphore::new(MAX_PARALLEL_DOWNLOADS)),
            cancel: watch::Sender::new(0),
            in_flight: Mutex::new(HashSet::new()),
            added: Mutex::new(HashMap::new()),
        }
    }
}

/// Removes its key from the in-flight set when dropped.
struct InFlight<'a> {
    jobs: &'a VoiceLineJobs,
    key: String,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.jobs.in_flight.lock().remove(&self.key);
    }
}

/// The message for a content error, phrased for the voice-line panel.
pub(super) fn wiki_error(e: ContentError) -> CoreError {
    match e {
        ContentError::SourceDisabled(name) => CoreError::Invalid(format!(
            "{name} is {WIKI_DISABLED} in Sounder's source list (kill-switch), so voice lines can't be listed or imported right now."
        )),
        ContentError::Network(m) => CoreError::Failed(format!("{WIKI_OFFLINE} ({m}). Check your connection and try again.")),
        ContentError::Parse(m) => CoreError::Failed(format!("{WIKI_CHANGED} and Sounder can't read it right now ({m}).")),
        ContentError::Unsupported(m) => CoreError::Failed(format!("Can't use this voice line: {m}.")),
        other => CoreError::Failed(other.to_string()),
    }
}

/// Import options for a downloaded line: its name, provenance and tags, auto-tagging on (content
/// rating, loudness), silence trimmed when Settings → Library says so (like every other import).
pub(super) fn voice_line_options(download: &DownloadedAudio, trim_silence: bool) -> ImportOptions {
    merge_download_options(ImportOptions { auto_tag: true, trim_silence, ..ImportOptions::default() }, download)
}

/// What the import sets before the clip is stored (one write): the full transcript, the line's
/// own tags instead of the auto-tagger's guesses for [`REPLACED_FACETS`] (cleared where the line
/// has no value), and the fair-play `misleading` flag for lines that sound like real game
/// callouts (spike, pings).
pub(super) fn voice_line_patch(agent: &ValorantAgent, line: &VoiceLine) -> ClipPatch {
    let mut tags: BTreeMap<Facet, Vec<String>> = voice_line_tags(agent, line);
    for facet in REPLACED_FACETS {
        tags.entry(*facet).or_default();
    }
    let misleading = voice_line_misleading(agent, line).then_some(true);
    ClipPatch { transcript: line.transcript.clone(), tags: Some(tags), misleading, ..ClipPatch::default() }
}

fn line_result(line_id: &str, status: VoiceLineStatus, clip_id: Option<String>, error: Option<String>) -> VoiceLineResult {
    VoiceLineResult { line_id: line_id.to_string(), status, clip_id, error }
}

/// Request ids, trimmed, without blanks and repeats, in order.
fn unique_ids(ids: Vec<String>) -> Vec<String> {
    let mut seen = HashSet::new();
    ids.into_iter().map(|id| id.trim().to_string()).filter(|id| !id.is_empty() && seen.insert(id.clone())).collect()
}

impl AppCore {
    /// The agent `agent_id` from the current agent list (bundled, or valorant-api.com when enabled).
    async fn voice_line_agent(&self, content: &ContentService, agent_id: &str) -> CoreResult<ValorantAgent> {
        let use_api = self.settings.read().integrations.valorant_api_enabled;
        content
            .valorant_agents(use_api)
            .await
            .into_iter()
            .find(|a| a.id == agent_id.trim())
            .ok_or_else(|| CoreError::NotFound(format!("Unknown agent: {agent_id}")))
    }

    /// Library clips by voice-line key (source URL without query/fragment).
    fn voice_line_clips(&self) -> CoreResult<HashMap<String, String>> {
        Ok(self
            .library
            .all_clips()?
            .into_iter()
            .filter_map(|c| {
                let url = c.provenance.as_ref()?.source_url.as_deref()?.trim().to_string();
                (!url.is_empty()).then(|| (voice_line_key(&url), c.id))
            })
            .collect())
    }

    /// An agent's voice lines from the wiki (cached 30 min; `refresh` refetches), each with the
    /// id of the library clip that already has its audio.
    pub async fn agent_voice_lines(&self, agent_id: &str, refresh: bool) -> CoreResult<AgentVoiceLines> {
        let content = self.content()?;
        let agent = self.voice_line_agent(&content, agent_id).await?;
        let mut page = content.agent_voice_lines(&agent, refresh).await.map_err(wiki_error)?;
        let in_library = self.run_blocking(|core| core.voice_line_clips()).await??;
        for line in &mut page.lines {
            line.clip_id = in_library.get(&voice_line_key(&line.audio_url)).cloned();
        }
        Ok(page)
    }

    /// The audio bytes of one line, for previews (the UI plays them from a blob URL).
    pub async fn voice_line_audio(&self, agent_id: &str, line_id: &str) -> CoreResult<Vec<u8>> {
        let content = self.content()?;
        let agent = self.voice_line_agent(&content, agent_id).await?;
        content.voice_line_audio(&agent, line_id).await.map_err(wiki_error)
    }

    /// Stop every running voice-line import: lines not yet downloaded end as `cancelled`.
    pub fn cancel_voice_line_import(&self) {
        self.voice_lines.cancel.send_modify(|g| *g = g.wrapping_add(1));
    }

    /// Import `line_ids` of `agent_id` (at most two downloads at a time), emitting
    /// `app://voice-line-import` per line. Results are in request order (repeated ids once).
    pub async fn import_voice_lines(&self, agent_id: &str, line_ids: Vec<String>) -> CoreResult<VoiceLineImportSummary> {
        let content = self.content()?;
        let ids = unique_ids(line_ids);
        if ids.is_empty() {
            return Err(CoreError::Invalid("Pick at least one voice line to add.".into()));
        }
        if ids.len() > MAX_LINES_PER_IMPORT {
            return Err(CoreError::Invalid(format!("Add at most {MAX_LINES_PER_IMPORT} voice lines at a time.")));
        }
        let generation = *self.voice_lines.cancel.borrow();
        let agent = Arc::new(self.voice_line_agent(&content, agent_id).await?);
        // The page is read once: each line is downloaded from the URL found here, without
        // looking the page up again (it may expire from the cache during a long import).
        let page = content.agent_voice_lines(&agent, false).await.map_err(wiki_error)?;
        // One library scan per call, not per line.
        let known = Arc::new(self.run_blocking(|core| core.voice_line_clips()).await??);
        let trim_silence = self.settings.read().library.auto_trim_silence;
        let me = self.arc().ok_or_else(|| CoreError::Failed("Sounder is shutting down".into()))?;
        let total = ids.len() as u32;
        let done = Arc::new(AtomicU32::new(0));

        let mut tasks = JoinSet::new();
        for (index, id) in ids.iter().enumerate() {
            let line = page.lines.iter().find(|l| l.id == *id).cloned();
            let (me, content, agent, known, done, id) = (me.clone(), content.clone(), agent.clone(), known.clone(), done.clone(), id.clone());
            tasks.spawn(async move {
                let result = match line {
                    Some(line) => {
                        let job = LineJob { agent: &agent, line, known: &known, trim_silence, generation };
                        me.import_voice_line(&content, job).await
                    }
                    None => line_result(&id, VoiceLineStatus::Failed, None, Some("This line is no longer on the wiki page. Refresh the list.".into())),
                };
                let progress = VoiceLineProgress { agent_id: agent.id.clone(), result: result.clone(), done: done.fetch_add(1, Ordering::SeqCst) + 1, total };
                emit(&*me.sink, EV_VOICE_LINE_IMPORT, &progress);
                (index, result)
            });
        }
        let mut results: Vec<Option<VoiceLineResult>> = vec![None; ids.len()];
        while let Some(joined) = tasks.join_next().await {
            match joined {
                Ok((index, result)) => results[index] = Some(result),
                Err(e) => tracing::warn!("voice-line import task failed: {e}"),
            }
        }
        let results: Vec<VoiceLineResult> = results
            .into_iter()
            .zip(&ids)
            .map(|(r, id)| r.unwrap_or_else(|| line_result(id, VoiceLineStatus::Failed, None, Some("The import task stopped unexpectedly.".into()))))
            .collect();
        let count = |s: VoiceLineStatus| results.iter().filter(|r| r.status == s).count() as u32;
        Ok(VoiceLineImportSummary {
            agent_id: agent.id.clone(),
            imported: count(VoiceLineStatus::Imported),
            skipped: count(VoiceLineStatus::Skipped),
            failed: count(VoiceLineStatus::Failed),
            cancelled: count(VoiceLineStatus::Cancelled) > 0,
            results,
        })
    }

    /// The clip that already has the audio of `key`: from this call's library snapshot or an
    /// import since, when that clip still exists.
    async fn existing_voice_line_clip(&self, key: &str, known: &HashMap<String, String>) -> CoreResult<Option<String>> {
        let candidate = self.voice_lines.added.lock().get(key).cloned().or_else(|| known.get(key).cloned());
        let Some(clip_id) = candidate else { return Ok(None) };
        let exists = self.run_blocking(move |core| core.library.get_clip(&clip_id).map(|c| c.map(|c| c.id))).await??;
        Ok(exists)
    }

    /// Download and import one line (waits for a download slot; cancellable until the file is
    /// downloaded).
    async fn import_voice_line(&self, content: &ContentService, job: LineJob<'_>) -> VoiceLineResult {
        let LineJob { agent, line, known, trim_silence, generation } = job;
        let id = line.id.clone();
        let cancelled = || line_result(&id, VoiceLineStatus::Cancelled, None, None);
        let mut cancel = self.voice_lines.cancel.subscribe();
        let mut stop = cancel.clone();
        let stopped = async move {
            let _ = stop.wait_for(|g| *g != generation).await;
        };
        let _permit = tokio::select! {
            biased;
            () = stopped => return cancelled(),
            permit = self.voice_lines.permits.clone().acquire_owned() => match permit {
                Ok(p) => p,
                Err(_) => return line_result(&id, VoiceLineStatus::Failed, None, Some("Sounder is shutting down.".into())),
            },
        };
        if *cancel.borrow_and_update() != generation || self.is_shutting_down() {
            return cancelled();
        }

        let key = voice_line_key(&line.audio_url);
        if !self.voice_lines.in_flight.lock().insert(key.clone()) {
            return line_result(&id, VoiceLineStatus::Skipped, None, Some("Already being added.".into()));
        }
        let _in_flight = InFlight { jobs: &self.voice_lines, key: key.clone() };
        match self.existing_voice_line_clip(&key, known).await {
            Ok(Some(existing)) => return line_result(&id, VoiceLineStatus::Skipped, Some(existing), None),
            Ok(None) => {}
            Err(e) => return line_result(&id, VoiceLineStatus::Failed, None, Some(e.to_string())),
        }

        let scratch = match ScratchDir::new(&self.data_dir) {
            Ok(s) => s,
            Err(e) => return line_result(&id, VoiceLineStatus::Failed, None, Some(format!("Could not create a temp folder: {e}"))),
        };
        let downloaded = tokio::select! {
            biased;
            _ = cancel.wait_for(|g| *g != generation) => return cancelled(),
            d = content.download_voice_line(agent, &line, &scratch.0) => d,
        };
        let download = match downloaded {
            Ok(d) => d,
            Err(e) => return line_result(&id, VoiceLineStatus::Failed, None, Some(wiki_error(e).to_string())),
        };
        let opts = voice_line_options(&download, trim_silence);
        let patch = voice_line_patch(agent, &line);
        let path = download.path.clone();
        // Tags, transcript and the misleading flag go in with the clip: one write, one change.
        let imported = self
            .run_blocking(move |core| -> CoreResult<String> {
                let result = core.library.import_file_with_patch(&path, &opts, &patch);
                match (result.clip, result.error) {
                    (Some(clip), None) => Ok(clip.id),
                    (_, error) => Err(CoreError::Failed(error.unwrap_or_else(|| "The import failed.".into()))),
                }
            })
            .await;
        drop(scratch);
        match imported {
            Ok(Ok(clip_id)) => {
                self.voice_lines.added.lock().insert(key, clip_id.clone());
                line_result(&id, VoiceLineStatus::Imported, Some(clip_id), None)
            }
            Ok(Err(e)) | Err(e) => line_result(&id, VoiceLineStatus::Failed, None, Some(e.to_string())),
        }
    }
}

/// One line to import, with what its call shares.
struct LineJob<'a> {
    agent: &'a ValorantAgent,
    line: VoiceLine,
    /// The library's clips by voice-line key when the call started.
    known: &'a HashMap<String, String>,
    trim_silence: bool,
    generation: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use sounder_model::{AgentAbility, License};
    use std::path::PathBuf;

    fn agent() -> ValorantAgent {
        ValorantAgent {
            id: "jett".into(),
            name: "Jett".into(),
            role: "duelist".into(),
            uuid: None,
            icon_url: None,
            abilities: vec![AgentAbility { slot: "Ultimate".into(), name: "Blade Storm".into() }],
        }
    }

    fn line(line_type: Option<&str>) -> VoiceLine {
        VoiceLine {
            id: "TestLine.mp3".into(),
            name: "Invented line".into(),
            transcript: Some("Invented line".into()),
            section: vec!["Kill".into()],
            line_type: line_type.map(str::to_string),
            audio_url: "https://static.wikia.nocookie.net/valorant/images/a/ab/TestLine.mp3/revision/latest".into(),
            file_page_url: None,
            take: None,
            speaker_id: None,
            clip_id: None,
        }
    }

    #[test]
    fn patch_replaces_guessed_facets() {
        let patch = voice_line_patch(&agent(), &line(Some("kill")));
        let tags = patch.tags.unwrap_or_default();
        assert_eq!(tags[&Facet::Category], ["valorant"]);
        assert_eq!(tags[&Facet::Agent], ["jett"]);
        assert_eq!(tags[&Facet::Role], ["duelist"]);
        assert_eq!(tags[&Facet::LineType], ["kill"]);
        assert_eq!(tags[&Facet::Language], ["en"]);
        assert!(tags[&Facet::MemeType].is_empty());
        assert!(!tags.contains_key(&Facet::Mood), "mood keeps the auto-tagger's guess");
        assert_eq!(patch.transcript.as_deref(), Some("Invented line"));
        let untyped = voice_line_patch(&agent(), &line(None)).tags.unwrap_or_default();
        assert!(untyped[&Facet::LineType].is_empty(), "no section type clears the guess");
        assert_eq!(patch.misleading, None, "a kill line isn't a game callout");
    }

    #[test]
    fn spike_lines_are_flagged_misleading() {
        let spike = VoiceLine { section: vec!["Spike".into(), "Planted".into()], ..line(Some("spike")) };
        assert_eq!(voice_line_patch(&agent(), &spike).misleading, Some(true));
        let ping = VoiceLine { section: vec!["Pings".into(), "Enemy spotted".into()], ..line(None) };
        assert_eq!(voice_line_patch(&agent(), &ping).misleading, Some(true));
    }

    #[test]
    fn another_agents_reply_is_tagged_with_that_agent() {
        let reply = VoiceLine { speaker_id: Some("sage".into()), ..line(Some("agent-interaction")) };
        let tags = voice_line_patch(&agent(), &reply).tags.unwrap_or_default();
        assert_eq!(tags[&Facet::Agent], ["sage"]);
        assert_eq!(tags[&Facet::Role], ["sentinel"]);
    }

    #[test]
    fn options_carry_provenance() {
        let download = DownloadedAudio {
            path: PathBuf::from("/tmp/x.mp3"),
            title: Some("Invented line".into()),
            source_id: "valorant-wiki".into(),
            source_url: "https://static.wikia.nocookie.net/valorant/images/a/ab/TestLine.mp3/revision/latest".into(),
            license: License::PersonalUse,
            attribution: Some("Jett voice line. VALORANT © Riot Games.".into()),
            suggested_tags: voice_line_tags(&agent(), &line(Some("kill"))),
        };
        let opts = voice_line_options(&download, true);
        assert!(opts.auto_tag);
        assert!(opts.trim_silence);
        assert!(!voice_line_options(&download, false).trim_silence, "Settings → Library: trim silence off");
        assert_eq!(opts.name.as_deref(), Some("Invented line"));
        assert_eq!(opts.source_id, "valorant-wiki");
        assert_eq!(opts.license, License::PersonalUse);
        assert_eq!(opts.tags[&Facet::Agent], ["jett"]);
    }

    #[test]
    fn errors_are_phrased_for_the_panel() {
        let msg = |e| wiki_error(e).to_string();
        assert!(msg(ContentError::Network("couldn't connect".into())).starts_with(WIKI_OFFLINE));
        assert!(msg(ContentError::Parse("x".into())).starts_with(WIKI_CHANGED));
        assert!(msg(ContentError::SourceDisabled("Valorant Wiki".into())).contains(WIKI_DISABLED));
    }

    #[test]
    fn ids_are_deduplicated_in_order() {
        let ids = unique_ids(vec![" b ".into(), "a".into(), "b".into(), "".into(), "c".into()]);
        assert_eq!(ids, ["b", "a", "c"]);
    }
}
