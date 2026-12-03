//! Narrow IPC for checking, downloading and applying a signed desktop update.

use serde::Serialize;
use tauri::{AppHandle, State, ipc::Channel};

use crate::error::{AppError, AppErrorCode};

#[cfg(feature = "signed-updater")]
#[path = "updates/signed.rs"]
mod signed;

#[derive(Default)]
pub struct UpdateState {
    #[cfg(feature = "signed-updater")]
    signed: signed::UpdateState,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    enabled: bool,
    channel: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AvailableUpdate {
    version: String,
    notes: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateProgress {
    downloaded: u64,
    total: Option<u64>,
}

fn update_error(message: &'static str) -> AppError {
    AppError::new(AppErrorCode::UpdateFailed, message)
}

fn disabled() -> AppError {
    update_error("Signed updates are disabled in this build or installation format")
}

#[cfg(feature = "signed-updater")]
pub(crate) fn updates_enabled() -> bool {
    signed::config().is_some()
}

#[tauri::command]
pub fn get_app_update_status() -> UpdateStatus {
    #[cfg(feature = "signed-updater")]
    let enabled = updates_enabled();
    #[cfg(not(feature = "signed-updater"))]
    let enabled = false;
    UpdateStatus {
        enabled,
        channel: "stable",
    }
}

#[tauri::command]
pub async fn check_app_update(
    app: AppHandle,
    state: State<'_, UpdateState>,
) -> Result<Option<AvailableUpdate>, AppError> {
    #[cfg(feature = "signed-updater")]
    {
        signed::check(&app, &state.signed).await
    }
    #[cfg(not(feature = "signed-updater"))]
    {
        let _ = (app, state);
        Err(disabled())
    }
}

#[tauri::command]
pub async fn download_app_update(
    state: State<'_, UpdateState>,
    version: String,
    progress: Channel<UpdateProgress>,
) -> Result<(), AppError> {
    #[cfg(feature = "signed-updater")]
    {
        signed::download(&state.signed, &version, progress).await
    }
    #[cfg(not(feature = "signed-updater"))]
    {
        let _ = (state, version, progress);
        Err(disabled())
    }
}

#[tauri::command]
pub async fn install_app_update(
    app: AppHandle,
    state: State<'_, UpdateState>,
    version: String,
) -> Result<(), AppError> {
    #[cfg(feature = "signed-updater")]
    {
        signed::install(&app, &state.signed, &version).await
    }
    #[cfg(not(feature = "signed-updater"))]
    {
        let _ = (app, state, version);
        Err(disabled())
    }
}

#[cfg(all(test, not(feature = "signed-updater")))]
mod tests {
    #[test]
    fn default_build_has_no_network_update_path() {
        let status = super::get_app_update_status();
        assert!(!status.enabled);
        assert_eq!(status.channel, "stable");
    }
}
