//! Logging: `RUST_LOG`-style filter (default `info`), to stderr and `<data dir>/logs/sounder.log`.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use tracing_subscriber::EnvFilter;
use tracing_subscriber::fmt::writer::MakeWriterExt;

/// Log files larger than this are rotated to `sounder.log.1` at startup.
pub const MAX_LOG_BYTES: u64 = 5 * 1024 * 1024;

/// Path of the log file under `data_dir`.
pub fn log_path(data_dir: &Path) -> PathBuf {
    data_dir.join("logs").join("sounder.log")
}

/// Open (rotating once if too large) the log file.
fn open_log(path: &Path) -> std::io::Result<File> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > MAX_LOG_BYTES) {
        let _ = std::fs::rename(path, path.with_extension("log.1"));
    }
    OpenOptions::new().create(true).append(true).open(path)
}

fn filter() -> EnvFilter {
    EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"))
}

/// Install the global subscriber. Safe to call more than once (later calls do nothing).
pub fn init(data_dir: &Path) {
    let builder = tracing_subscriber::fmt().with_env_filter(filter()).with_ansi(false).with_target(true);
    let path = log_path(data_dir);
    let installed = match open_log(&path) {
        Ok(file) => builder.with_writer(std::io::stderr.and(Mutex::new(file))).try_init(),
        Err(e) => {
            eprintln!("could not open the log file {}: {e}", path.display());
            builder.with_writer(std::io::stderr).try_init()
        }
    };
    if installed.is_ok() {
        tracing::info!("Sounder {} starting; log: {}", env!("CARGO_PKG_VERSION"), path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn log_file_is_created_and_rotated() {
        let dir = tempfile::tempdir().unwrap_or_else(|e| panic!("{e}"));
        let path = log_path(dir.path());
        drop(open_log(&path).unwrap_or_else(|e| panic!("{e}")));
        assert!(path.exists());
        let big = vec![b'x'; (MAX_LOG_BYTES + 1) as usize];
        std::fs::write(&path, big).unwrap_or_else(|e| panic!("{e}"));
        drop(open_log(&path).unwrap_or_else(|e| panic!("{e}")));
        assert!(path.with_extension("log.1").exists());
        assert_eq!(std::fs::metadata(&path).map(|m| m.len()).unwrap_or(1), 0);
    }
}
