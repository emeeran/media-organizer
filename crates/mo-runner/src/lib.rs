//! Run pipeline + tool sessions — port of `backend/infra/jobs.py`.
//!
//! Tauri-free: progress flows out through the [`EventSink`] trait; the app
//! crate bridges it to `app_handle.emit(...)`. Phase vocabulary preserved:
//! scanning | detecting | planning | executing | previewed (FR-39).
pub mod fs_gateway;
pub mod manager;
pub mod pipeline;

pub use manager::{replan, validate_overrides, RunManager};
pub use pipeline::{
    build_summary, confirm_execute, group_preview, items_from_checkpoint, plan, save_checkpoint,
    scan, EventSink, PipelineDeps, RunSnapshot, RunStateLite,
};

pub use fs_gateway::FsGateway;
