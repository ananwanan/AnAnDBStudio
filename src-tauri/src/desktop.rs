//! Startup settings shared by packaged desktop builds.

use std::sync::Arc;
use tauri::{App, AppHandle, Manager, WebviewWindowBuilder};

use crate::{connections::ConnectionManager, diagnostics, remote_connections::RemoteManager};

#[cfg(any(target_os = "linux", target_os = "windows"))]
use std::path::{Path, PathBuf};

#[cfg(any(target_os = "linux", target_os = "windows"))]
const LEGACY_IDENTIFIER: &str = "com.ananwanan.anandbstudio";

/// The legacy WebView profile already holds local preferences and SQL drafts.
/// Reuse it in place, without reading, copying, or rewriting browser databases.
#[cfg(any(target_os = "linux", target_os = "windows"))]
fn legacy_profile(base: &Path) -> Option<PathBuf> {
    let path = base.join(LEGACY_IDENTIFIER);
    path.is_dir().then_some(path)
}

pub(crate) fn setup(app: &mut App) -> Result<(), Box<dyn std::error::Error>> {
    if let Ok(log_dir) = app.path().app_log_dir() {
        crate::diagnostics::set_log_directory(log_dir);
    }

    let window = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .ok_or("Missing main window configuration")?;
    let builder = WebviewWindowBuilder::from_config(app, window)?;
    #[cfg(any(target_os = "linux", target_os = "windows"))]
    let builder = match app
        .path()
        .local_data_dir()
        .ok()
        .as_deref()
        .and_then(legacy_profile)
    {
        Some(path) => builder.data_directory(path),
        None => builder,
    };
    builder.build()?;
    crate::diagnostics::record(crate::diagnostics::Event::Started);
    Ok(())
}

/// The Windows installer exits the process directly, so both exit paths use the same cleanup.
pub(crate) fn close_database_connections(app: &AppHandle) {
    let remote_closed = app.state::<Arc<RemoteManager>>().close_all();
    let sqlite_closed = app.state::<Arc<ConnectionManager>>().close_all();
    if !remote_closed || !sqlite_closed {
        diagnostics::record(diagnostics::Event::CleanupFailed);
    }
}

#[cfg(all(test, any(target_os = "linux", target_os = "windows")))]
mod tests {
    use super::*;

    #[test]
    fn opts_into_an_existing_legacy_profile_without_creating_one() {
        let temp = tempfile::tempdir().unwrap();
        let legacy = temp.path().join(LEGACY_IDENTIFIER);
        assert_eq!(legacy_profile(temp.path()), None);
        assert!(!legacy.exists());
        std::fs::create_dir(&legacy).unwrap();
        assert_eq!(legacy_profile(temp.path()), Some(legacy));
    }
}
