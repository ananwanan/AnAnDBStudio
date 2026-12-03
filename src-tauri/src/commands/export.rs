use std::{
    fs::File,
    io::{BufWriter, Write},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

use anandb_extensions::Capability;
use anandb_query::ExportFormat as RemoteExportFormat;

use serde::Deserialize;
use tauri::{State, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

use crate::{
    error::{AppError, AppErrorCode},
    remote_connections::{RemoteManager, driver_error},
};

use super::remote::authorized_worker;

const MAX_EXPORT_BYTES: usize = 4 * 1024 * 1024;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExportFormat {
    Csv,
    Tsv,
}

impl ExportFormat {
    fn extension(self) -> &'static str {
        match self {
            Self::Csv => "csv",
            Self::Tsv => "tsv",
        }
    }
}

#[tauri::command]
pub async fn export_sqlite_selection(
    window: WebviewWindow,
    format: ExportFormat,
    data: String,
) -> Result<bool, AppError> {
    if data.len() > MAX_EXPORT_BYTES {
        return Err(AppError::new(
            AppErrorCode::InvalidArgument,
            "Selection exceeds 4 MiB",
        ));
    }
    tauri::async_runtime::spawn_blocking(move || {
        let extension = format.extension();
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("保存数据选区")
            .set_file_name(format!("selection.{extension}"))
            .add_filter(extension.to_uppercase(), &[extension])
            .blocking_save_file();
        let Some(path) = selected else {
            return Ok(false);
        };
        let path = path
            .into_path()
            .map_err(|_| export_error("Choose a local file"))?;
        save_new_file(&path, extension, data.as_bytes())?;
        Ok(true)
    })
    .await
    .map_err(|_| export_error("Selection export task failed"))?
}

static REMOTE_EXPORT_IN_PROGRESS: AtomicBool = AtomicBool::new(false);

struct RemoteExportSlot;

impl RemoteExportSlot {
    fn reserve() -> Result<Self, AppError> {
        REMOTE_EXPORT_IN_PROGRESS
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| export_error("Another remote export is in progress"))?;
        Ok(Self)
    }
}

impl Drop for RemoteExportSlot {
    fn drop(&mut self) {
        REMOTE_EXPORT_IN_PROGRESS.store(false, Ordering::Release);
    }
}

#[tauri::command]
pub async fn export_remote_result(
    window: WebviewWindow,
    state: State<'_, Arc<RemoteManager>>,
    id: String,
    job: String,
    set: usize,
    format: RemoteExportFormat,
    spreadsheet_safe: bool,
) -> Result<Option<usize>, AppError> {
    let slot = RemoteExportSlot::reserve()?;
    let manager = Arc::clone(state.inner());
    tauri::async_runtime::spawn_blocking(move || {
        let _slot = slot;
        let worker = authorized_worker(&manager, &id, Capability::Query)?;
        worker.validate_export(&job, set).map_err(driver_error)?;
        let extension = format.extension();
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("保存远程查询结果")
            .set_file_name(format!("result.{extension}"))
            .add_filter(extension.to_uppercase(), &[extension])
            .blocking_save_file();
        let Some(path) = selected else {
            return Ok(None);
        };
        let path = path
            .into_path()
            .map_err(|_| export_error("Choose a local file"))?;
        save_generated_file(&path, extension, |file| {
            let mut output = BufWriter::new(file);
            worker
                .export(&job, set, format, spreadsheet_safe, &mut output)
                .map_err(driver_error)
        })
        .map(Some)
    })
    .await
    .map_err(|_| export_error("Remote export operation failed"))?
}

pub(super) fn save_new_file(path: &Path, extension: &str, data: &[u8]) -> Result<(), AppError> {
    save_generated_file(path, extension, |file| {
        file.write_all(data)
            .map_err(|_| export_error("Could not write the file"))
    })
}

fn save_generated_file<T>(
    path: &Path,
    extension: &str,
    generate: impl FnOnce(&mut File) -> Result<T, AppError>,
) -> Result<T, AppError> {
    if !path
        .extension()
        .and_then(|value| value.to_str())
        .is_some_and(|value| value.eq_ignore_ascii_case(extension))
    {
        return Err(export_error("Save the file with the selected extension"));
    }
    let directory = path
        .parent()
        .ok_or_else(|| export_error("Choose a local file"))?;
    let mut file = tempfile::NamedTempFile::new_in(directory)
        .map_err(|_| export_error("Could not create the temporary file"))?;
    let result = generate(file.as_file_mut())?;
    file.as_file()
        .sync_all()
        .map_err(|_| export_error("Could not write the file"))?;
    file.persist_noclobber(path).map_err(|error| {
        if error.error.kind() == std::io::ErrorKind::AlreadyExists {
            export_error("The file already exists. Choose a new filename.")
        } else {
            export_error("Could not save the file")
        }
    })?;
    Ok(result)
}

fn export_error(message: &'static str) -> AppError {
    AppError::new(AppErrorCode::ExportFailed, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discards_failed_streams_without_publishing_the_destination() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("result.csv");
        let result: Result<(), AppError> = save_generated_file(&path, "csv", |file| {
            file.write_all(b"header").unwrap();
            Err(export_error("Result expired while streaming"))
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read_dir(temp.path()).unwrap().count(), 0);
    }

    #[test]
    fn saves_exact_utf8_and_preserves_existing_files() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("selection.csv");
        let data = "9223372036854775807,\"猫,\"\"😀\"\r\nNULL,\"\"";
        save_new_file(&path, "csv", data.as_bytes()).unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), data.as_bytes());
        assert_eq!(
            save_new_file(&path, "csv", b"replace").unwrap_err().code,
            AppErrorCode::ExportFailed
        );
        assert_eq!(std::fs::read(&path).unwrap(), data.as_bytes());
        let bad = temp.path().join("existing.sqlite");
        assert!(save_new_file(&bad, "csv", b"replace").is_err());
        assert!(!bad.exists());
    }
}
