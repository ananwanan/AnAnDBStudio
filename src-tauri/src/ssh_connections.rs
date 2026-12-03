use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anandb_ssh::{DatabaseEndpoint, SshAuthentication, SshConfig, Tunnel};
use serde::{Deserialize, Serialize};
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use uuid::Uuid;
use zeroize::Zeroizing;

use crate::error::{AppError, AppErrorCode};

const SELECTION_TTL: Duration = Duration::from_secs(15 * 60);
const MAX_SELECTED_FILES: usize = 32;
const MAX_SSH_HANDSHAKES: usize = 4;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SshFileKind {
    KnownHosts,
    PrivateKey,
}

impl SshFileKind {
    fn title(self) -> &'static str {
        match self {
            Self::KnownHosts => "Select SSH known_hosts",
            Self::PrivateKey => "Select SSH private key",
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SelectedSshFile {
    token: String,
    name: String,
}

struct SelectedPath {
    kind: SshFileKind,
    path: PathBuf,
    expires_at: Instant,
}

#[derive(Default)]
pub struct SshFiles {
    selected: Mutex<HashMap<String, SelectedPath>>,
    pending: AtomicUsize,
}

struct HandshakeReservation<'a>(&'a AtomicUsize);

impl Drop for HandshakeReservation<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

impl SshFiles {
    fn reserve_handshake(&self) -> Result<HandshakeReservation<'_>, AppError> {
        self.pending
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |pending| {
                (pending < MAX_SSH_HANDSHAKES).then_some(pending + 1)
            })
            .map_err(|_| {
                AppError::new(
                    AppErrorCode::ConnectionLimitReached,
                    "Too many SSH handshakes in progress",
                )
            })?;
        Ok(HandshakeReservation(&self.pending))
    }

    fn remember(&self, kind: SshFileKind, path: PathBuf) -> Result<SelectedSshFile, AppError> {
        if !path.is_file() {
            return Err(ssh_input_error("Select a regular local SSH file"));
        }
        let name = path
            .file_name()
            .map(|value| value.to_string_lossy().into_owned())
            .ok_or_else(|| ssh_input_error("Select a named SSH file"))?;
        let mut paths = self.selected.lock().map_err(|_| internal_error())?;
        let now = Instant::now();
        paths.retain(|_, item| item.expires_at > now);
        if paths.len() >= MAX_SELECTED_FILES
            && let Some(expiring) = paths
                .iter()
                .min_by_key(|(_, item)| item.expires_at)
                .map(|(token, _)| token.clone())
        {
            paths.remove(&expiring);
        }
        let token = Uuid::new_v4().to_string();
        paths.insert(
            token.clone(),
            SelectedPath {
                kind,
                path,
                expires_at: now + SELECTION_TTL,
            },
        );
        Ok(SelectedSshFile { token, name })
    }

    fn resolve(&self, kind: SshFileKind, token: &str) -> Result<PathBuf, AppError> {
        if token.len() != 36 {
            return Err(ssh_input_error("Select the SSH file again"));
        }
        let mut paths = self.selected.lock().map_err(|_| internal_error())?;
        let now = Instant::now();
        paths.retain(|_, item| item.expires_at > now);
        paths
            .get(token)
            .filter(|item| item.kind == kind)
            .map(|item| item.path.clone())
            .ok_or_else(|| ssh_input_error("Select the SSH file again"))
    }
}

#[tauri::command]
pub async fn choose_ssh_file(
    window: WebviewWindow,
    files: State<'_, Arc<SshFiles>>,
    kind: SshFileKind,
) -> Result<Option<SelectedSshFile>, AppError> {
    let files = files.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title(kind.title())
            .blocking_pick_file();
        selected
            .map(|path| {
                let path = path
                    .into_path()
                    .map_err(|_| ssh_input_error("Select a local SSH file"))?;
                files.remember(kind, path)
            })
            .transpose()
    })
    .await
    .map_err(|_| internal_error())?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SshRequest {
    host: String,
    port: u16,
    username: String,
    known_hosts_token: Option<String>,
    authentication: SshAuthRequest,
}

#[derive(Deserialize)]
#[serde(
    tag = "type",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum SshAuthRequest {
    Password {
        password: String,
    },
    PrivateKey {
        key_token: String,
        passphrase: Option<String>,
    },
}

impl SshRequest {
    pub(crate) async fn connect(
        self,
        files: &SshFiles,
        db_host: String,
        db_port: u16,
        timeout_ms: u64,
    ) -> Result<Tunnel, AppError> {
        let authentication = match self.authentication {
            SshAuthRequest::Password { password } => {
                SshAuthentication::Password(Zeroizing::new(password))
            }
            SshAuthRequest::PrivateKey {
                key_token,
                passphrase,
            } => {
                let passphrase = passphrase.map(Zeroizing::new);
                let path = files.resolve(SshFileKind::PrivateKey, &key_token)?;
                SshAuthentication::PrivateKey { path, passphrase }
            }
        };
        let known_hosts = match self.known_hosts_token {
            Some(token) => files.resolve(SshFileKind::KnownHosts, &token)?,
            None => std::env::home_dir()
                .map(|home| home.join(".ssh").join("known_hosts"))
                .ok_or_else(|| ssh_input_error("Select an SSH known_hosts file"))?,
        };
        let _reservation = files.reserve_handshake()?;
        Tunnel::connect(
            SshConfig {
                host: self.host,
                port: self.port,
                username: self.username,
                known_hosts,
                authentication,
                connect_timeout: Duration::from_millis(timeout_ms),
            },
            DatabaseEndpoint {
                host: db_host,
                port: db_port,
            },
        )
        .await
        .map_err(|error| AppError::new(AppErrorCode::DatabaseOpenFailed, error.to_string()))
    }
}

fn ssh_input_error(message: &'static str) -> AppError {
    AppError::new(AppErrorCode::InvalidArgument, message)
}

fn internal_error() -> AppError {
    AppError::new(
        AppErrorCode::Internal,
        "Unable to access SSH file selections",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selections_are_scoped_to_kind_and_lifetime() {
        let key = tempfile::NamedTempFile::new().unwrap();
        let files = SshFiles::default();
        let selected = files
            .remember(SshFileKind::PrivateKey, key.path().into())
            .unwrap();
        assert_eq!(
            files
                .resolve(SshFileKind::PrivateKey, &selected.token)
                .unwrap(),
            key.path()
        );
        assert!(
            files
                .resolve(SshFileKind::KnownHosts, &selected.token)
                .is_err()
        );
        files
            .selected
            .lock()
            .unwrap()
            .get_mut(&selected.token)
            .unwrap()
            .expires_at = Instant::now();
        assert!(
            files
                .resolve(SshFileKind::PrivateKey, &selected.token)
                .is_err()
        );
    }

    #[test]
    fn concurrent_handshakes_are_bounded_and_release_capacity() {
        let files = SshFiles::default();
        let mut reservations: Vec<_> = (0..MAX_SSH_HANDSHAKES)
            .map(|_| files.reserve_handshake().unwrap())
            .collect();
        assert!(files.reserve_handshake().is_err());
        drop(reservations.pop());
        assert!(files.reserve_handshake().is_ok());
    }

    #[test]
    fn ssh_requests_reject_paths_and_unrecognized_fields() {
        let payload = r#"{
          "host": "host.example.org",
          "port": 22,
          "username": "user",
          "authentication": { "type": "privateKey", "keyToken": "file-token" }
        }"#;
        assert!(serde_json::from_str::<SshRequest>(payload).is_ok());
        assert!(serde_json::from_str::<SshRequest>(&payload.replace("keyToken", "path")).is_err());
    }
}
