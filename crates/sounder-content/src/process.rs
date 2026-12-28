//! Child-process helpers: no console window on Windows, killed when dropped, bounded run time.

use std::ffi::OsStr;
use std::path::Path;
use std::process::{ExitStatus, Stdio};
use std::time::Duration;

use tokio::process::Command;

/// A command for `program` with stdin closed, `kill_on_drop` and (Windows) `CREATE_NO_WINDOW`.
pub(crate) fn command(program: &Path) -> Command {
    let mut cmd = Command::new(program);
    cmd.stdin(Stdio::null()).kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Output of [`run_capture`].
#[derive(Debug)]
pub(crate) struct Captured {
    pub status: ExitStatus,
    pub stdout: String,
    pub stderr: String,
}

/// Why [`run_capture`] failed.
#[derive(Debug)]
pub(crate) enum RunError {
    /// The program couldn't be started.
    Spawn(std::io::Error),
    /// It didn't finish in time (it was killed).
    Timeout,
}

impl std::fmt::Display for RunError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RunError::Spawn(e) => write!(f, "couldn't start: {e}"),
            RunError::Timeout => write!(f, "timed out"),
        }
    }
}

/// Run `program args…` to completion, capturing stdout/stderr (lossy UTF-8).
pub(crate) async fn run_capture<I, S>(program: &Path, args: I, timeout: Duration) -> Result<Captured, RunError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<OsStr>,
{
    let mut cmd = command(program);
    cmd.args(args).stdout(Stdio::piped()).stderr(Stdio::piped());
    cmd.env("PYTHONIOENCODING", "utf-8").env("PYTHONUTF8", "1");
    let child = cmd.spawn().map_err(RunError::Spawn)?;
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(out)) => Ok(Captured {
            status: out.status,
            stdout: String::from_utf8_lossy(&out.stdout).into_owned(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }),
        Ok(Err(e)) => Err(RunError::Spawn(e)),
        // Dropping the future drops the child, which kills it (kill_on_drop).
        Err(_) => Err(RunError::Timeout),
    }
}

/// The last `n` non-empty lines of tool output, joined with " / " (for error messages).
pub(crate) fn tail_lines(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let start = lines.len().saturating_sub(n);
    let joined = lines[start..].join(" / ");
    if joined.chars().count() > 400 { joined.chars().take(400).collect::<String>() + "…" } else { joined }
}
