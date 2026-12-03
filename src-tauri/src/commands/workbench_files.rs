use std::{io::Read, path::Path};

use base64::{Engine, engine::general_purpose::STANDARD};
use serde::Deserialize;
use tauri::WebviewWindow;
use tauri_plugin_dialog::DialogExt;

use crate::error::{AppError, AppErrorCode};

use super::export::save_new_file;

const MAX_SQL_BYTES: usize = 256 * 1024;
const MAX_DIAGRAM_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum WorkbenchFileFormat {
    Sql,
    Svg,
    Png,
}

impl WorkbenchFileFormat {
    fn details(self) -> (&'static str, &'static str, usize) {
        match self {
            Self::Sql => ("sql", "query.sql", MAX_SQL_BYTES),
            Self::Svg => ("svg", "diagram.svg", MAX_DIAGRAM_BYTES),
            Self::Png => ("png", "diagram.png", MAX_DIAGRAM_BYTES),
        }
    }

    fn into_bytes(self, text: String) -> Result<Vec<u8>, AppError> {
        let (_, _, limit) = self.details();
        match self {
            Self::Png if text.len() <= limit.div_ceil(3) * 4 => {
                let data = STANDARD
                    .decode(text)
                    .map_err(|_| invalid("Invalid PNG data"))?;
                if data.len() <= limit && data.starts_with(b"\x89PNG\r\n\x1a\n") {
                    return Ok(data);
                }
                Err(invalid("Invalid or oversized PNG"))
            }
            Self::Png => Err(invalid("PNG exceeds 8 MiB")),
            _ if text.len() > limit || text.contains('\0') => {
                Err(invalid("Invalid or oversized file contents"))
            }
            Self::Svg if !text.starts_with("<svg ") => Err(invalid("Invalid SVG document")),
            _ => Ok(text.into_bytes()),
        }
    }
}

#[tauri::command]
pub async fn save_workbench_file(
    window: WebviewWindow,
    format: WorkbenchFileFormat,
    data: String,
) -> Result<bool, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = format.into_bytes(data)?;
        let (extension, suggested_name, _) = format.details();
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("保存工作台文件")
            .set_file_name(suggested_name)
            .add_filter(extension.to_uppercase(), &[extension])
            .blocking_save_file();
        let Some(path) = selected else {
            return Ok(false);
        };
        let path = path
            .into_path()
            .map_err(|_| invalid("Choose a local file"))?;
        save_new_file(&path, extension, &bytes)?;
        Ok(true)
    })
    .await
    .map_err(|_| invalid("File save task failed"))?
}

#[tauri::command]
pub async fn open_sql_document(window: WebviewWindow) -> Result<Option<String>, AppError> {
    tauri::async_runtime::spawn_blocking(move || {
        let selected = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_title("打开 SQL 文件")
            .add_filter("SQL", &["sql"])
            .blocking_pick_file();
        selected
            .map(|path| {
                let path = path
                    .into_path()
                    .map_err(|_| invalid("Choose a local file"))?;
                read_sql_document(&path)
            })
            .transpose()
    })
    .await
    .map_err(|_| invalid("File open task failed"))?
}

fn read_sql_document(path: &Path) -> Result<String, AppError> {
    if !path
        .extension()
        .and_then(|name| name.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("sql"))
    {
        return Err(invalid("Choose a .sql file"));
    }
    let metadata = path
        .metadata()
        .map_err(|_| invalid("Could not read SQL file"))?;
    if !metadata.is_file() || metadata.len() > MAX_SQL_BYTES as u64 {
        return Err(invalid(
            "SQL files must be regular files of at most 256 KiB",
        ));
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| invalid("Could not open SQL file"))?
        .take((MAX_SQL_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid("Could not read SQL file"))?;
    if bytes.len() > MAX_SQL_BYTES || bytes.contains(&0) {
        return Err(invalid("Invalid or oversized SQL file"));
    }
    let text = String::from_utf8(bytes).map_err(|_| invalid("SQL file must use UTF-8"))?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
}

fn invalid(message: &'static str) -> AppError {
    AppError::new(AppErrorCode::InvalidArgument, message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_bounded_utf8_sql_and_refuses_other_files() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("query.SQL");
        std::fs::write(&path, "\u{feff}SELECT '猫';").unwrap();
        assert_eq!(read_sql_document(&path).unwrap(), "SELECT '猫';");
        std::fs::write(&path, vec![0xff]).unwrap();
        assert!(read_sql_document(&path).is_err());
        std::fs::write(&path, vec![b'x'; MAX_SQL_BYTES + 1]).unwrap();
        assert!(read_sql_document(&path).is_err());
        assert!(read_sql_document(&directory.path().join("outside.db")).is_err());
    }

    #[test]
    fn validates_export_type_and_byte_bounds() {
        assert!(
            WorkbenchFileFormat::Png
                .into_bytes(STANDARD.encode(b"not a png"))
                .is_err()
        );
        let bytes = b"\x89PNG\r\n\x1a\n";
        assert_eq!(
            WorkbenchFileFormat::Png
                .into_bytes(STANDARD.encode(bytes))
                .unwrap(),
            bytes
        );
        assert!(
            WorkbenchFileFormat::Svg
                .into_bytes(String::from("invalid"))
                .is_err()
        );
        assert!(
            WorkbenchFileFormat::Sql
                .into_bytes("x".repeat(MAX_SQL_BYTES + 1))
                .is_err()
        );
    }
}
