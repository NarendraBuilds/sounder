//! whisper.cpp transcription (`whisper-cli`).

use std::path::Path;
use std::time::Duration;

use crate::files::{PartGuard, unique_suffix};
use crate::process::{RunError, run_capture, tail_lines};
use crate::tools::{Tool, find_whisper_model};
use crate::{ContentError, ContentService, Result, ToolPaths};

const TRANSCRIBE_TIMEOUT: Duration = Duration::from_secs(180);

/// Clean whisper.cpp text output: drop `[BLANK_AUDIO]` and similar markers, join lines.
pub(crate) fn clean_transcript(raw: &str) -> String {
    let mut text = raw.to_string();
    for marker in ["[BLANK_AUDIO]", "[ Silence ]", "[silence]", "(silence)", "[MUSIC]", "[Music]", "(music)"] {
        text = text.replace(marker, " ");
    }
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl ContentService {
    pub(crate) async fn transcribe_impl(&self, wav_16k: &Path, tools: &ToolPaths) -> Result<String> {
        if !wav_16k.is_file() {
            return Err(ContentError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                format!("{} not found", wav_16k.display()),
            )));
        }
        let cli = self
            .locate(Tool::WhisperCli, tools.whisper_cli.as_deref())
            .ok_or_else(|| ContentError::ToolMissing("whisper-cli (whisper.cpp): set its path in Settings → Tools".into()))?;
        let model = find_whisper_model(tools.whisper_model.as_deref(), &self.config.tools_dir).ok_or_else(|| {
            ContentError::ToolMissing("whisper model (ggml-*.bin): set its path in Settings → Tools".into())
        })?;

        tokio::fs::create_dir_all(&self.config.cache_dir).await?;
        let out_base = self.config.cache_dir.join(format!("whisper-{}", unique_suffix()));
        let txt = out_base.with_extension("txt");
        let _guard = PartGuard::new(txt.clone());
        let args: Vec<std::ffi::OsString> = vec![
            "-m".into(),
            model.into_os_string(),
            "-f".into(),
            wav_16k.as_os_str().to_owned(),
            "-l".into(),
            "auto".into(),
            "-nt".into(),
            "-np".into(),
            "-otxt".into(),
            "-of".into(),
            out_base.into_os_string(),
        ];
        let out = run_capture(&cli, &args, TRANSCRIBE_TIMEOUT).await.map_err(|e| match e {
            RunError::Spawn(e) => ContentError::ToolFailed(format!("whisper-cli couldn't start: {e}")),
            RunError::Timeout => ContentError::ToolFailed("whisper-cli timed out".into()),
        })?;
        if !out.status.success() {
            return Err(ContentError::ToolFailed(format!("whisper-cli failed: {}", tail_lines(&out.stderr, 3))));
        }
        let raw = match tokio::fs::read_to_string(&txt).await {
            Ok(t) => t,
            // Older builds ignore -otxt with -np; the text is also on stdout.
            Err(_) => out.stdout,
        };
        Ok(clean_transcript(&raw))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transcript_cleanup() {
        assert_eq!(clean_transcript(" [BLANK_AUDIO]\n"), "");
        assert_eq!(clean_transcript(" Oh no,\n oh no, oh no no no.\n[BLANK_AUDIO]"), "Oh no, oh no, oh no no no.");
    }
}
