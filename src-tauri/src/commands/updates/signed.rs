use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use reqwest::{Client, Response, StatusCode, Url, redirect::Policy};
use tauri::{AppHandle, Manager, ipc::Channel, utils::platform::bundle_type};
use tauri_plugin_updater::{Update, UpdaterExt};

use super::{AppError, AvailableUpdate, UpdateProgress, disabled, update_error};
use crate::{connections::ConnectionManager, diagnostics};

const MAX_MANIFEST: usize = 256 * 1024;
const MAX_PACKAGE: usize = 128 * 1024 * 1024;
const CHECK_TIMEOUT: Duration = Duration::from_secs(20);
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(600);

pub(super) struct Config {
    endpoint: Url,
    pubkey: &'static str,
}

pub(super) fn config() -> Option<Config> {
    use tauri::utils::config::BundleType;
    let supported = matches!(
        bundle_type(),
        Some(BundleType::AppImage | BundleType::App | BundleType::Msi | BundleType::Nsis)
    );
    if !supported {
        return None;
    }
    let endpoint = Url::parse(option_env!("ANANDB_UPDATE_URL")?).ok()?;
    let pubkey = option_env!("ANANDB_UPDATE_PUBLIC_KEY")?.trim();
    if !is_https(&endpoint) || pubkey.is_empty() {
        return None;
    }
    Some(Config { endpoint, pubkey })
}

fn is_https(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

fn permitted_url(endpoint: &Url, url: &Url) -> bool {
    is_https(url)
        && (endpoint.host() == url.host()
            || (endpoint.host_str() == Some("github.com")
                && matches!(
                    url.host_str(),
                    Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com")
                )))
}

fn client(endpoint: Url) -> Result<Client, AppError> {
    Client::builder()
        .https_only(true)
        .connect_timeout(CHECK_TIMEOUT)
        .redirect(Policy::custom(move |attempt| {
            if attempt.previous().len() < 5 && permitted_url(&endpoint, attempt.url()) {
                attempt.follow()
            } else {
                attempt.error("Unexpected update endpoint redirect")
            }
        }))
        .build()
        .map_err(|_| update_error("Unable to initialize the update network client"))
}

enum PendingUpdate {
    Available(Update),
    Ready(Update, Vec<u8>),
}

#[derive(Default)]
pub(super) struct UpdateState {
    busy: AtomicBool,
    pending: Mutex<Option<PendingUpdate>>,
}

struct Operation<'a>(&'a AtomicBool);

impl Drop for Operation<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

impl UpdateState {
    fn begin(&self) -> Result<Operation<'_>, AppError> {
        self.busy
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| update_error("Another update operation is running"))?;
        Ok(Operation(&self.busy))
    }

    fn take(&self) -> Result<Option<PendingUpdate>, AppError> {
        Ok(self.pending.lock().map_err(|_| state_error())?.take())
    }

    fn set(&self, update: PendingUpdate) -> Result<(), AppError> {
        *self.pending.lock().map_err(|_| state_error())? = Some(update);
        Ok(())
    }
}

fn state_error() -> AppError {
    update_error("Unable to access the update session")
}

async fn read_body(
    mut response: Response,
    limit: usize,
    mut on_chunk: impl FnMut(u64, Option<u64>) -> Result<(), AppError>,
) -> Result<Vec<u8>, AppError> {
    let total = response.content_length();
    if total.is_some_and(|size| size > limit as u64) {
        return Err(update_error("Update response exceeds the size limit"));
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| update_error("The update download was interrupted"))?
    {
        if chunk.len() > limit - bytes.len() {
            return Err(update_error("Update response exceeds the size limit"));
        }
        bytes.extend_from_slice(&chunk);
        on_chunk(bytes.len() as u64, total)?;
    }
    Ok(bytes)
}

pub(super) async fn check(
    app: &AppHandle,
    state: &UpdateState,
) -> Result<Option<AvailableUpdate>, AppError> {
    let config = config().ok_or_else(disabled)?;
    let _operation = state.begin()?;
    state.take()?;
    let response = client(config.endpoint.clone())?
        .get(config.endpoint.clone())
        .timeout(CHECK_TIMEOUT)
        .send()
        .await
        .and_then(Response::error_for_status)
        .map_err(|_| update_error("Unable to retrieve the update manifest"))?;
    if response.status() == StatusCode::NO_CONTENT {
        return Ok(None);
    }
    let manifest = read_body(response, MAX_MANIFEST, |_, _| Ok(())).await?;
    let manifest =
        serde_json::from_slice(&manifest).map_err(|_| update_error("Invalid update manifest"))?;
    let handle = app.clone();
    let updater = app
        .updater_builder()
        .endpoints(vec![config.endpoint.clone()])
        .and_then(|builder| {
            builder
                .pubkey(config.pubkey)
                .version_comparator(|current, release| {
                    release.version > current && release.version.pre.is_empty()
                })
                .on_before_exit(move || {
                    if !handle.state::<Arc<ConnectionManager>>().close_all() {
                        diagnostics::record(diagnostics::Event::CleanupFailed);
                    }
                    handle.cleanup_before_exit();
                })
                .build()
        })
        .map_err(|_| update_error("Invalid update configuration"))?;
    // Restoring an update requires the signature to authenticate the announced version.
    let Some(update) = updater
        .restore_update(manifest)
        .map_err(|_| update_error("The manifest has no valid update for this installation"))?
    else {
        return Ok(None);
    };
    if !permitted_url(&config.endpoint, &update.download_url) || update.signature.is_empty() {
        return Err(update_error(
            "The update manifest announced an invalid package",
        ));
    }
    let available = AvailableUpdate {
        version: update.version.clone(),
        notes: update.body.clone(),
    };
    state.set(PendingUpdate::Available(update))?;
    Ok(Some(available))
}

pub(super) async fn download(
    state: &UpdateState,
    version: &str,
    progress: Channel<UpdateProgress>,
) -> Result<(), AppError> {
    let config = config().ok_or_else(disabled)?;
    let _operation = state.begin()?;
    let pending = state.take()?.ok_or_else(state_error)?;
    let update = match pending {
        PendingUpdate::Available(update) if update.version == version => update,
        other => {
            state.set(other)?;
            return Err(state_error());
        }
    };
    let result = fetch_package(&config, &update, progress).await;
    match result {
        Ok(bytes) => state.set(PendingUpdate::Ready(update, bytes)),
        Err(error) => {
            state.set(PendingUpdate::Available(update))?;
            Err(error)
        }
    }
}

async fn fetch_package(
    config: &Config,
    update: &Update,
    progress: Channel<UpdateProgress>,
) -> Result<Vec<u8>, AppError> {
    let response = client(config.endpoint.clone())?
        .get(update.download_url.clone())
        .timeout(DOWNLOAD_TIMEOUT)
        .send()
        .await
        .and_then(Response::error_for_status)
        .map_err(|_| update_error("Unable to download the announced update"))?;
    let mut last_report = 0;
    let bytes = read_body(response, MAX_PACKAGE, |downloaded, total| {
        if downloaded - last_report >= 256 * 1024 || Some(downloaded) == total {
            last_report = downloaded;
            progress
                .send(UpdateProgress { downloaded, total })
                .map_err(|_| update_error("The update dialog was disconnected"))?;
        }
        Ok(())
    })
    .await?;
    let update = update.clone();
    tauri::async_runtime::spawn_blocking(move || {
        update
            .verify(&bytes)
            .map_err(|_| update_error("Update signature or version verification failed"))?;
        Ok(bytes)
    })
    .await
    .map_err(|_| update_error("Unable to verify the downloaded update"))?
}

pub(super) async fn install(
    app: &AppHandle,
    state: &UpdateState,
    version: &str,
) -> Result<(), AppError> {
    config().ok_or_else(disabled)?;
    let _operation = state.begin()?;
    let pending = state.take()?.ok_or_else(state_error)?;
    let (update, bytes) = match pending {
        PendingUpdate::Ready(update, bytes) if update.version == version => (update, bytes),
        other => {
            state.set(other)?;
            return Err(state_error());
        }
    };
    let updater = update.clone();
    tauri::async_runtime::spawn_blocking(move || updater.install(bytes))
        .await
        .map_err(|_| update_error("Unable to start the update installer"))?
        .map_err(|_| update_error("The update installer failed to replace the application"))?;
    app.request_restart();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prohibits_plaintext_and_unrelated_hosts() {
        let endpoint =
            Url::parse("https://github.com/project/releases/latest/download/latest.json").unwrap();
        for rejected in [
            "http://github.com/pkg",
            "https://example.net/pkg",
            "https://user@github.com/pkg",
            "https://github.com:1443/pkg",
            "https://github.com/pkg#secret",
        ] {
            assert!(!permitted_url(&endpoint, &Url::parse(rejected).unwrap()));
        }
        assert!(permitted_url(
            &endpoint,
            &Url::parse("https://release-assets.githubusercontent.com/pkg").unwrap()
        ));
    }

    #[test]
    fn serializes_update_operations() {
        let state = UpdateState::default();
        let operation = state.begin().unwrap();
        assert!(state.begin().is_err());
        drop(operation);
        assert!(state.begin().is_ok());
    }
}
