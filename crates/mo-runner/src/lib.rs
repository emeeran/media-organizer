//! Run pipeline + tool sessions — port of `backend/infra/jobs.py`.
//!
//! Tauri-free: progress flows out through the [`EventSink`] trait; the app
//! crate bridges it to `app_handle.emit(...)`. Phase vocabulary preserved:
//! scanning | detecting | planning | executing | previewed (FR-39).

use mo_domain::model::ProgressEvent;

/// Where the pipeline sends progress/state events. Implemented by the Tauri
/// shell (rate-limited emit) and by tests (collector).
pub trait EventSink: Send + Sync {
    fn progress(&self, event: ProgressEvent);
}
