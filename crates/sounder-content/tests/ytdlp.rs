//! yt-dlp output parsing (fixtures; no yt-dlp binary needed).

mod common;

use sounder_content::ContentError;
use sounder_content::ytdlp::{VideoInfo, parse_info_json, parse_progress_line};

#[test]
fn progress_lines_from_a_real_run() {
    let updates: Vec<(Option<f32>, String)> = common::fixture("ytdlp_output.txt").lines().filter_map(parse_progress_line).collect();
    let messages: Vec<&str> = updates.iter().map(|(_, m)| m.as_str()).collect();
    assert_eq!(
        messages,
        [
            "Fetching video info…",
            "Fetching video info…",
            "Fetching video info…",
            "Fetching video info…",
            "Fetching video info…",
            "Downloading…",
            "Downloading… 0%",
            "Downloading… 45%",
            "Downloading… 100%",
            "Downloading… 100%",
            "Post-processing…",
            "Converting to WAV…",
        ]
    );
    let fractions: Vec<f32> = updates.iter().filter_map(|(f, _)| *f).collect();
    assert_eq!(fractions.len(), 4);
    assert!((fractions[1] - 0.453).abs() < 1e-6);
    assert!(fractions.windows(2).all(|w| w[0] <= w[1]));
}

#[test]
fn odd_progress_lines() {
    assert_eq!(parse_progress_line(""), None);
    assert_eq!(parse_progress_line("[download]"), None);
    assert_eq!(parse_progress_line("[download] abc%"), None);
    assert_eq!(parse_progress_line("WARNING: something"), None);
    assert_eq!(parse_progress_line("[download] 250% of 1MiB").map(|(f, _)| f), Some(Some(1.0)));
    assert_eq!(parse_progress_line("  [FixupStretched] Fixing  ").map(|(_, m)| m).as_deref(), Some("Post-processing…"));
}

#[test]
fn info_json() {
    let info = parse_info_json(&common::fixture("ytdlp_info.json")).unwrap();
    assert_eq!(
        info,
        VideoInfo {
            title: Some("VINE BOOM SOUND EFFECT (HD)".into()),
            duration_s: Some(3.0),
            extractor: Some("Youtube".into()),
            is_live: false,
        }
    );

    let playlist = r#"{"_type": "playlist", "title": "List", "entries": [{"title": "First", "duration": 75.5, "extractor": "generic"}]}"#;
    let info = parse_info_json(playlist).unwrap();
    assert_eq!((info.title.as_deref(), info.duration_s, info.extractor.as_deref()), (Some("First"), Some(75.5), Some("generic")));

    let live = r#"{"title": "  ", "fulltitle": "Live now", "is_live": true, "duration": null}"#;
    let info = parse_info_json(live).unwrap();
    assert_eq!((info.title.as_deref(), info.duration_s, info.is_live), (Some("Live now"), None, true));

    assert!(matches!(parse_info_json("not json"), Err(ContentError::Parse(_))));
    assert_eq!(parse_info_json("{}").unwrap(), VideoInfo::default());
}
