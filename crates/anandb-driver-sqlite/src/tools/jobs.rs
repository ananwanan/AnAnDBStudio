use std::collections::VecDeque;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

const MAX_ACTIVE: usize = 4;
const MAX_HISTORY: usize = 40;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Queued,
    Running,
    Completed,
    Cancelled,
    TimedOut,
    Failed,
}

impl Status {
    fn active(self) -> bool {
        matches!(self, Self::Queued | Self::Running)
    }
}

#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskOutput {
    pub rows: u64,
    pub skipped: u64,
    pub details: Vec<Vec<String>>,
    pub columns: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskSnapshot {
    pub id: String,
    pub connection_id: String,
    pub kind: &'static str,
    pub status: Status,
    pub processed: u64,
    pub total: Option<u64>,
    pub unit: &'static str,
    pub output: Option<TaskOutput>,
    pub error: Option<ToolError>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ToolErrorCode {
    Invalid,
    Io,
    Database,
    Busy,
    Cancelled,
    TimedOut,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ToolError {
    pub code: ToolErrorCode,
    pub message: String,
    pub row: Option<u64>,
    pub byte_offset: Option<u64>,
}

impl ToolError {
    pub fn new(code: ToolErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            row: None,
            byte_offset: None,
        }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(ToolErrorCode::Invalid, message)
    }

    pub(super) fn at_row(mut self, row: u64) -> Self {
        self.row = Some(row);
        self
    }

    pub(super) fn at_byte(mut self, offset: u64) -> Self {
        self.byte_offset = Some(offset);
        self
    }
}

impl From<std::io::Error> for ToolError {
    fn from(error: std::io::Error) -> Self {
        Self::new(
            ToolErrorCode::Io,
            format!("Local file operation failed ({})", error.kind()),
        )
    }
}

impl From<rusqlite::Error> for ToolError {
    fn from(error: rusqlite::Error) -> Self {
        let message = error.sqlite_error().map_or_else(
            || "SQLite operation failed".into(),
            |error| format!("SQLite operation failed: {error}"),
        );
        Self::new(ToolErrorCode::Database, message)
    }
}

#[derive(Default)]
pub struct TaskRegistry {
    next_id: AtomicU64,
    entries: Mutex<VecDeque<Arc<Task>>>,
}

pub(crate) struct Task {
    state: Mutex<TaskSnapshot>,
    cancelled: AtomicBool,
    closed: Arc<AtomicBool>,
    deadline: Instant,
}

impl TaskRegistry {
    pub fn list(&self) -> Result<Vec<TaskSnapshot>, ToolError> {
        let entries = self.entries.lock().map_err(|_| registry_error())?;
        entries
            .iter()
            .rev()
            .map(|task| {
                task.state
                    .lock()
                    .map(|state| state.clone())
                    .map_err(|_| registry_error())
            })
            .collect()
    }

    pub fn is_active(&self, id: &str) -> Result<bool, ToolError> {
        let entries = self.entries.lock().map_err(|_| registry_error())?;
        for entry in entries.iter() {
            let state = entry.state.lock().map_err(|_| registry_error())?;
            if state.id == id {
                return Ok(state.status.active());
            }
        }
        Ok(false)
    }

    pub fn cancel(&self, id: &str) -> Result<(), ToolError> {
        let entries = self.entries.lock().map_err(|_| registry_error())?;
        for entry in entries.iter() {
            if entry.state.lock().map_err(|_| registry_error())?.id == id {
                entry.cancelled.store(true, Ordering::Relaxed);
                return Ok(());
            }
        }
        Err(ToolError::invalid(
            "SQLite task is no longer in the task history",
        ))
    }

    pub(crate) fn register(
        &self,
        connection_id: String,
        kind: &'static str,
        timeout_ms: u64,
        closed: Arc<AtomicBool>,
    ) -> Result<(String, Arc<Task>), ToolError> {
        if !(100..=3_600_000).contains(&timeout_ms) {
            return Err(ToolError::invalid("Task timeout must be 100–3600000 ms"));
        }
        let mut entries = self.entries.lock().map_err(|_| registry_error())?;
        let mut active_count = 0;
        let mut oldest_finished = None;
        for (index, entry) in entries.iter().enumerate() {
            if entry
                .state
                .lock()
                .map_err(|_| registry_error())?
                .status
                .active()
            {
                active_count += 1;
            } else if oldest_finished.is_none() {
                oldest_finished = Some(index);
            }
        }
        if active_count >= MAX_ACTIVE {
            return Err(ToolError::new(
                ToolErrorCode::Busy,
                "Four SQLite tools are already running",
            ));
        }
        if entries.len() >= MAX_HISTORY {
            entries.remove(oldest_finished.ok_or_else(registry_error)?);
        }
        let id = self.next_id.fetch_add(1, Ordering::Relaxed).to_string();
        let task = Arc::new(Task {
            state: Mutex::new(TaskSnapshot {
                id: id.clone(),
                connection_id,
                kind,
                status: Status::Queued,
                processed: 0,
                total: None,
                unit: "rows",
                output: None,
                error: None,
            }),
            cancelled: AtomicBool::new(false),
            closed,
            deadline: Instant::now() + Duration::from_millis(timeout_ms),
        });
        entries.push_back(Arc::clone(&task));
        Ok((id, task))
    }
}

impl Task {
    pub(crate) fn check(&self) -> Result<(), ToolError> {
        if self.cancelled.load(Ordering::Relaxed) || self.closed.load(Ordering::Relaxed) {
            return Err(ToolError::new(
                ToolErrorCode::Cancelled,
                "SQLite task was cancelled",
            ));
        }
        if Instant::now() >= self.deadline {
            return Err(ToolError::new(
                ToolErrorCode::TimedOut,
                "SQLite task reached its timeout",
            ));
        }
        Ok(())
    }

    pub(crate) fn running(&self) {
        if let Ok(mut state) = self.state.lock() {
            state.status = Status::Running;
        }
    }

    pub(super) fn progress(&self, processed: u64, total: Option<u64>, unit: &'static str) {
        if let Ok(mut state) = self.state.lock() {
            state.processed = processed;
            state.total = total;
            state.unit = unit;
        }
    }

    pub(crate) fn finish(&self, result: Result<TaskOutput, ToolError>) {
        if let Ok(mut state) = self.state.lock() {
            match result {
                Ok(output) => {
                    state.status = Status::Completed;
                    state.output = Some(output);
                }
                Err(error) => {
                    state.status = match error.code {
                        ToolErrorCode::Cancelled => Status::Cancelled,
                        ToolErrorCode::TimedOut => Status::TimedOut,
                        _ => Status::Failed,
                    };
                    state.error = Some(error);
                }
            }
        }
    }
}

pub(crate) fn registry_error() -> ToolError {
    ToolError::new(ToolErrorCode::Busy, "SQLite task service unavailable")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounded_history_distinguishes_cancellation_timeout_and_success() {
        let registry = TaskRegistry::default();
        let alive = Arc::new(AtomicBool::new(false));
        let (id, cancelled) = registry
            .register("sqlite-1".into(), "backup", 100, Arc::clone(&alive))
            .unwrap();
        let queued = registry.list().unwrap();
        assert_eq!(queued[0].status, Status::Queued);
        registry.cancel(&id).unwrap();
        cancelled.finish(cancelled.check().map(|()| TaskOutput::default()));
        assert_eq!(registry.list().unwrap()[0].status, Status::Cancelled);

        let (id, mut timed) = registry
            .register("sqlite-1".into(), "restore", 100, Arc::clone(&alive))
            .unwrap();
        let entry = registry.entries.lock().unwrap().pop_back().unwrap();
        drop(entry);
        Arc::get_mut(&mut timed).unwrap().deadline = Instant::now();
        timed.finish(timed.check().map(|()| TaskOutput::default()));
        assert_eq!(timed.state.lock().unwrap().status, Status::TimedOut);
        assert!(!registry.is_active(&id).unwrap());

        for _ in 0..MAX_HISTORY + 3 {
            let (id, finished) = registry
                .register("sqlite-1".into(), "maintenance", 100, Arc::clone(&alive))
                .unwrap();
            registry.cancel(&id).unwrap();
            finished.finish(Ok(TaskOutput::default()));
        }
        let history = registry.list().unwrap();
        assert_eq!(history.len(), MAX_HISTORY);
        assert!(history.iter().all(|task| task.status == Status::Completed));
    }
}
