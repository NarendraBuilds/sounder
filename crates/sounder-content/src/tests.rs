//! Crate-level compile-time checks.

use std::path::Path;

use crate::{ContentService, ToolPaths};

fn assert_send<T: Send>(_: &T) {}
fn assert_send_sync<T: Send + Sync>() {}

/// The Tauri layer spawns these futures on a multi-threaded runtime: they must be `Send`, and the
/// service must be shareable behind an `Arc`.
#[allow(dead_code, clippy::let_underscore_future)]
fn service_futures_are_send(
    svc: &ContentService,
    tools: &ToolPaths,
    dir: &Path,
    agent: &sounder_model::ValorantAgent,
    line: &sounder_model::VoiceLine,
) {
    assert_send_sync::<ContentService>();
    assert_send(&svc.agent_voice_lines(agent, false));
    assert_send(&svc.voice_line_audio(agent, "x"));
    assert_send(&svc.download_voice_line(agent, line, dir));
    assert_send(&svc.explore_feed(false));
    assert_send(&svc.valorant_agents(true));
    assert_send(&svc.freesound_search("key", "boom", 1));
    assert_send(&svc.freesound_download("key", 1, dir));
    assert_send(&svc.inspect_url("https://youtu.be/x", tools));
    assert_send(&svc.download_url("https://youtu.be/x", tools, dir, None));
    assert_send(&svc.tool_status(tools));
    assert_send(&svc.install_ytdlp());
    assert_send(&svc.transcribe(dir, tools));
}

#[test]
fn service_is_send_and_sync() {
    assert_send_sync::<ContentService>();
}
