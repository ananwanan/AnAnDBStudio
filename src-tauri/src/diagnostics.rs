//! Bounded, local-only process lifecycle diagnostics.

use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
    time::{SystemTime, UNIX_EPOCH},
};

use serde::Serialize;

const MAX_LOG_SIZE: u64 = 256 * 1024;
const ACTIVE_LOG: &str = "lifecycle.jsonl";
const PREVIOUS_LOG: &str = "lifecycle.previous.jsonl";
static LOG_DIRECTORY: OnceLock<Mutex<PathBuf>> = OnceLock::new();

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Event {
    Started,
    Stopped,
    StartupFailed,
    Panic,
    CleanupFailed,
}

pub(crate) fn set_log_directory(dir: PathBuf) {
    let _ = LOG_DIRECTORY.set(Mutex::new(dir));
}

pub(crate) fn install_panic_hook() {
    // The panic payload or backtrace may contain connection details or SQL.
    std::panic::set_hook(Box::new(|_| {
        record(Event::Panic);
        eprintln!("AnAnDB Studio encountered an internal error.");
    }));
}

pub(crate) fn record(event: Event) {
    // Never wait on the logger from a panic handler.
    if let Some(lock) = LOG_DIRECTORY.get()
        && let Ok(dir) = lock.try_lock()
    {
        let _ = append(&dir, event);
    }
}

fn append(dir: &Path, event: Event) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    let path = dir.join(ACTIVE_LOG);
    let previous = dir.join(PREVIOUS_LOG);
    let time = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let mut bytes = serde_json::to_vec(&serde_json::json!({
        "schema": 1,
        "timeUnix": time,
        "version": env!("CARGO_PKG_VERSION"),
        "event": event,
    }))?;
    bytes.push(b'\n');
    if let Ok(metadata) = fs::symlink_metadata(&path) {
        if !metadata.is_file() {
            return Err(std::io::Error::other(
                "Diagnostics log is not a regular file",
            ));
        }
        if metadata.len() + bytes.len() as u64 > MAX_LOG_SIZE {
            if previous.exists() {
                fs::remove_file(&previous)?;
            }
            fs::rename(&path, previous)?;
        }
    }
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?
        .write_all(&bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rotates_and_records_only_an_allowlisted_event() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(ACTIVE_LOG), vec![0; MAX_LOG_SIZE as usize]).unwrap();
        append(dir.path(), Event::Panic).unwrap();
        let previous = fs::metadata(dir.path().join(PREVIOUS_LOG)).unwrap();
        assert_eq!(previous.len(), MAX_LOG_SIZE);
        let text = fs::read_to_string(dir.path().join(ACTIVE_LOG)).unwrap();
        let entry: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(entry["event"], "panic");
        assert_eq!(entry.as_object().unwrap().len(), 4);
    }
}
