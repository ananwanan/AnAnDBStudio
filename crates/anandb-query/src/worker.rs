//! A bounded one-owner session queue with cancellable query jobs.

use std::io::Write;
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

use anandb_core::{
    BrowseRequest, DatabaseConnection, DatabaseError, DatabaseInfo, ErrorKind, QueryCancellation,
    QueryColumn, QueryRequest, SchemaObjectKind, SchemaSnapshot,
};
use serde::Serialize;

use crate::{ExportFormat, QueryCapture, ResultPage, ResultSummary, export};

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobStatus {
    pub id: String,
    pub running: bool,
    pub elapsed_ms: u64,
    pub results: Vec<ResultSummary>,
    pub error: Option<DatabaseError>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TablePage {
    pub columns: Vec<QueryColumn>,
    pub result: ResultPage,
}

#[derive(Default)]
struct State {
    closed: bool,
    disconnected: bool,
    busy: bool,
    next_id: u64,
    status: Option<JobStatus>,
    capture: Option<QueryCapture>,
}

type Action = Box<dyn FnOnce(&mut dyn DatabaseConnection) + Send>;

enum Message {
    Query(String, QueryRequest),
    Call(Action),
    Close,
}

pub struct SessionWorker {
    sender: mpsc::Sender<Message>,
    state: Arc<Mutex<State>>,
    cancellation: Box<dyn QueryCancellation>,
    pub info: DatabaseInfo,
}

impl SessionWorker {
    /// Factory runs on the thread that owns the driver and its I/O runtime.
    pub fn connect(
        factory: impl FnOnce() -> Result<Box<dyn DatabaseConnection>, DatabaseError> + Send + 'static,
    ) -> Result<Self, DatabaseError> {
        Self::connect_guarded(factory, ())
    }

    pub fn connect_guarded<T: Send + 'static>(
        factory: impl FnOnce() -> Result<Box<dyn DatabaseConnection>, DatabaseError> + Send + 'static,
        guard: T,
    ) -> Result<Self, DatabaseError> {
        let (sender, receiver) = mpsc::channel();
        let (ready, startup) = mpsc::sync_channel(1);
        let state = Arc::new(Mutex::new(State::default()));
        let thread_state = Arc::clone(&state);
        std::thread::Builder::new()
            .name("anandb-remote-session".into())
            .spawn(move || {
                let _guard = guard;
                let mut driver = match factory() {
                    Ok(driver) => driver,
                    Err(error) => {
                        let _ = ready.send(Err(error));
                        return;
                    }
                };
                if ready
                    .send(Ok((driver.info(), driver.cancellation())))
                    .is_err()
                {
                    return;
                }
                while let Ok(message) = receiver.recv() {
                    match message {
                        Message::Close => break,
                        Message::Query(id, request) => {
                            let started = Instant::now();
                            let (capture, error) = match QueryCapture::new() {
                                Ok(mut capture) => {
                                    let result = driver.query(&request, &mut capture);
                                    (Some(capture), result.err())
                                }
                                Err(error) => (None, Some(error)),
                            };
                            let Ok(mut state) = thread_state.lock() else {
                                break;
                            };
                            state.status = Some(JobStatus {
                                id,
                                running: false,
                                elapsed_ms: u64::try_from(started.elapsed().as_millis())
                                    .unwrap_or(u64::MAX),
                                results: capture
                                    .as_ref()
                                    .map(|capture| capture.summaries())
                                    .unwrap_or_default(),
                                error,
                            });
                            state.capture = capture;
                            state.disconnected = driver.is_closed();
                            state.busy = false;
                        }
                        Message::Call(action) => {
                            action(driver.as_mut());
                        }
                    }
                }
            })
            .map_err(|_| worker_error())?;
        let (info, cancellation) = startup.recv().map_err(|_| worker_error())??;
        Ok(Self {
            sender,
            state,
            cancellation,
            info,
        })
    }

    pub fn is_connected(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| !state.closed && !state.disconnected)
    }

    pub fn start(&self, request: QueryRequest) -> Result<String, DatabaseError> {
        request.validate()?;
        let mut state = self.state.lock().map_err(|_| worker_error())?;
        ensure_idle(&state)?;
        state.next_id = state.next_id.checked_add(1).ok_or_else(worker_error)?;
        let id = state.next_id.to_string();
        self.sender
            .send(Message::Query(id.clone(), request))
            .map_err(|_| worker_error())?;
        state.status = Some(JobStatus {
            id: id.clone(),
            running: true,
            elapsed_ms: 0,
            results: Vec::new(),
            error: None,
        });
        state.capture = None;
        state.busy = true;
        Ok(id)
    }

    pub fn status(&self, id: &str) -> Result<JobStatus, DatabaseError> {
        self.state
            .lock()
            .map_err(|_| worker_error())?
            .status
            .as_ref()
            .filter(|status| status.id == id)
            .cloned()
            .ok_or_else(result_error)
    }

    pub fn page(
        &self,
        id: &str,
        set: usize,
        offset: usize,
        limit: u16,
    ) -> Result<ResultPage, DatabaseError> {
        let mut state = self.state.lock().map_err(|_| worker_error())?;
        if state
            .status
            .as_ref()
            .is_none_or(|status| status.id != id || status.running)
        {
            return Err(result_error());
        }
        state
            .capture
            .as_mut()
            .ok_or_else(result_error)?
            .page(set, offset, limit)
    }

    pub fn validate_export(&self, id: &str, set: usize) -> Result<ResultSummary, DatabaseError> {
        let state = self.state.lock().map_err(|_| worker_error())?;
        state
            .status
            .as_ref()
            .filter(|status| status.id == id && !status.running && !state.closed)
            .and_then(|status| status.results.get(set))
            .filter(|result| result.complete && !result.columns.is_empty())
            .cloned()
            .ok_or_else(|| DatabaseError::invalid("Export requires a completed row result"))
    }

    pub fn export(
        &self,
        id: &str,
        set: usize,
        format: ExportFormat,
        spreadsheet_safe: bool,
        output: &mut impl Write,
    ) -> Result<usize, DatabaseError> {
        let result = self.validate_export(id, set)?;
        export::write_result(output, format, spreadsheet_safe, &result, |offset| {
            self.page(id, set, offset, anandb_core::MAX_PAGE_ROWS)
        })
    }

    pub fn cancel(&self, id: &str) -> Result<(), DatabaseError> {
        let state = self.state.lock().map_err(|_| worker_error())?;
        if state
            .status
            .as_ref()
            .is_some_and(|status| status.id == id && status.running)
        {
            // Synchronizes with completion to keep an unrelated next job from starting
            // while the engine is still receiving the cancellation request.
            self.cancellation.cancel()?;
        }
        Ok(())
    }

    pub fn close(&self) {
        if let Ok(mut state) = self.state.lock() {
            if state.closed {
                return;
            }
            state.closed = true;
            state.capture = None;
            if state.busy {
                let _ = self.cancellation.cancel();
            }
            let _ = self.sender.send(Message::Close);
        }
    }

    pub fn schema(&self) -> Result<SchemaSnapshot, DatabaseError> {
        self.call(|driver| driver.schema())
    }

    pub fn definition(
        &self,
        namespace: String,
        kind: SchemaObjectKind,
        name: String,
    ) -> Result<Option<String>, DatabaseError> {
        if [&namespace, &name]
            .into_iter()
            .any(|value| value.len() > 4096 || value.contains('\0'))
        {
            return Err(DatabaseError::invalid("Invalid schema object name"));
        }
        self.call(move |driver| driver.definition(&namespace, kind, &name))
    }

    pub fn browse(&self, request: BrowseRequest) -> Result<TablePage, DatabaseError> {
        request.validate()?;
        self.call(move |driver| {
            let mut capture = QueryCapture::new()?;
            driver.browse(&request, &mut capture)?;
            let mut summaries = capture.summaries();
            if summaries.len() != 1 {
                return Err(DatabaseError::new(
                    ErrorKind::QueryFailed,
                    "Unexpected table result count",
                ));
            }
            Ok(TablePage {
                columns: summaries.remove(0).columns,
                result: capture.page(0, 0, request.limit)?,
            })
        })
    }

    pub fn call<T: Send + 'static>(
        &self,
        run: impl FnOnce(&mut dyn DatabaseConnection) -> Result<T, DatabaseError> + Send + 'static,
    ) -> Result<T, DatabaseError> {
        let (sender, receiver) = mpsc::sync_channel(1);
        {
            let mut state = self.state.lock().map_err(|_| worker_error())?;
            ensure_idle(&state)?;
            let thread_state = Arc::clone(&self.state);
            self.sender
                .send(Message::Call(Box::new(move |driver| {
                    let result = run(driver);
                    if let Ok(mut state) = thread_state.lock() {
                        state.disconnected = driver.is_closed();
                        state.busy = false;
                    }
                    let _ = sender.send(result);
                })))
                .map_err(|_| worker_error())?;
            state.busy = true;
        }
        receiver.recv().map_err(|_| worker_error())?
    }
}

impl Drop for SessionWorker {
    fn drop(&mut self) {
        self.close();
    }
}

fn ensure_idle(state: &State) -> Result<(), DatabaseError> {
    if state.closed || state.disconnected {
        return Err(worker_error());
    }
    if state.busy {
        return Err(DatabaseError::new(
            ErrorKind::Busy,
            "Database session is busy",
        ));
    }
    Ok(())
}

fn worker_error() -> DatabaseError {
    DatabaseError::new(ErrorKind::Disconnected, "Database session is closed")
}

fn result_error() -> DatabaseError {
    DatabaseError::invalid("The requested query result is unavailable")
}
