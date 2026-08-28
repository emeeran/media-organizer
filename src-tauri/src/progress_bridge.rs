//! Progress bridge: czkawka's crossbeam `ProgressData` → rate-limited Tauri
//! events, plus the shared cancel registry for long-running operations
//! (utility ops as well as tool scans).

use crossbeam_channel::{unbounded, Receiver, Sender};
use czkawka_core::common::progress_data::{ProgressData, ToolStage};
use std::collections::HashMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter};

/// Minimum interval between emitted progress events per operation.
const EMIT_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);

/// A live, cancellable, pausable operation: the stop + pause flags plus a
/// display label.
#[allow(dead_code)] // label kept for debugging/future op introspection
pub struct OpHandle {
    pub stop: Arc<AtomicBool>,
    pub pause: Arc<AtomicBool>,
    pub label: String,
}

impl OpHandle {
    /// Block while paused (cheap spin with sleep). Returns early when
    /// cancelled so a paused op can still be stopped.
    pub fn wait_if_paused(&self) {
        while self.pause.load(std::sync::atomic::Ordering::Relaxed)
            && !self.stop.load(std::sync::atomic::Ordering::Relaxed)
        {
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
    }
}

/// Registry of cancellable operations keyed by op id (tool tickets, op ids).
#[derive(Default)]
pub struct OpRegistry {
    ops: Mutex<HashMap<String, Arc<OpHandle>>>,
}

impl OpRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// The map holds only cancel/pause flags, so a panic elsewhere must not
    /// poison it: losing this lock would make every *other* operation
    /// uncontrollable, turning one bad thread into an app-wide freeze.
    fn ops(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<OpHandle>>> {
        self.ops
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn register(&self, id: &str, label: &str) -> Arc<OpHandle> {
        let handle = Arc::new(OpHandle {
            stop: Arc::new(AtomicBool::new(false)),
            pause: Arc::new(AtomicBool::new(false)),
            label: label.to_string(),
        });
        self.ops().insert(id.to_string(), handle.clone());
        handle
    }

    pub fn cancel(&self, id: &str) -> bool {
        match self.ops().get(id) {
            Some(h) => {
                h.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    /// Signal every live operation to stop (app shutdown).
    pub fn cancel_all(&self) -> usize {
        let handles: Vec<Arc<OpHandle>> = self.ops().values().cloned().collect();
        for h in &handles {
            h.pause.store(false, std::sync::atomic::Ordering::Relaxed);
            h.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        handles.len()
    }

    /// Set pause state; returns Some(paused) when the op exists.
    pub fn set_paused(&self, id: &str, paused: bool) -> Option<bool> {
        self.ops().get(id).map(|h| {
            h.pause.store(paused, std::sync::atomic::Ordering::Relaxed);
            paused
        })
    }

    pub fn finish(&self, id: &str) {
        self.ops().remove(id);
    }

    pub fn live_count(&self) -> usize {
        self.ops().len()
    }
}

fn stage_label(stage: &ToolStage) -> &'static str {
    use ToolStage::*;
    match stage {
        Duplicate(..) => "hashing",
        SimilarImages(..) => "hashing images",
        SimilarVideos(..) => "fingerprinting videos",
        SameMusic(..) => "reading tags",
        CollectingFiles(..) | CollectingFolders => "collecting files",
        BrokenFilesChecking
        | BadExtensionsChecking
        | BadNamesChecking
        | EmptyFilesCheckingContent => "scanning",
        _ => "working",
    }
}

/// Spawn the bridge: returns the sender to hand czkawka. The drain thread
/// converts each ProgressData into one `tool://progress` event, rate-limited
/// per operation id, and exits when the sender is dropped (scan finished).
pub fn spawn_bridge(app: &AppHandle, op_id: &str, label: &str) -> Sender<ProgressData> {
    let (tx, rx): (Sender<ProgressData>, Receiver<ProgressData>) = unbounded();
    let app = app.clone();
    let op_id = op_id.to_string();
    let label = label.to_string();
    std::thread::spawn(move || {
        let emit = |pd: &ProgressData| {
            let _ = app.emit(
                "tool://progress",
                serde_json::json!({
                    "op_id": op_id,
                    "label": label,
                    "stage": stage_label(&pd.stage),
                    "current": pd.entries_checked,
                    "total": if pd.entries_to_check > 0 { Some(pd.entries_to_check) } else { None },
                    "bytes": pd.bytes_checked,
                    "bytes_total": pd.bytes_to_check,
                }),
            );
        };
        let mut last_emit = std::time::Instant::now() - EMIT_INTERVAL;
        // Newest event held back by the rate limiter. Without replaying it when
        // the channel closes, the final progress tick of a fast tail is dropped
        // and the bar stalls just short of 100%.
        let mut deferred: Option<ProgressData> = None;
        while let Ok(pd) = rx.recv() {
            let now = std::time::Instant::now();
            if now - last_emit < EMIT_INTERVAL {
                deferred = Some(pd);
                continue;
            }
            last_emit = now;
            deferred = None;
            emit(&pd);
        }
        if let Some(pd) = deferred {
            emit(&pd);
        }
        // Channel closed (scan done) — no terminal event here; tool://state
        // carries the outcome.
    });
    tx
}

/// Emit one `op://progress` event for non-czkawka operations (convert,
/// sanitize, exif), rate-limited by the caller passing a &mut Instant.
pub fn emit_op_progress(
    app: &AppHandle,
    op_id: &str,
    label: &str,
    current: u64,
    total: u64,
    last_emit: &mut std::time::Instant,
) {
    let now = std::time::Instant::now();
    if now - *last_emit < EMIT_INTERVAL && current != total {
        return;
    }
    *last_emit = now;
    let _ = app.emit(
        "op://progress",
        serde_json::json!({
            "op_id": op_id,
            "label": label,
            "current": current,
            "total": total,
        }),
    );
}

/// Spawn the standard op thread: run `body` to a summary, mark the op
/// finished, and emit exactly one `op://done` — even when the body panics.
///
/// A lost done event used to leave the UI awaiting forever in "running" with
/// no cancel path (`runOp` resolves only on the event), so the panic case is
/// converted into a summary carrying an `error` field (additive; the success
/// payloads are unchanged).
pub fn spawn_op<F>(app: AppHandle, op_id: String, finish: impl FnOnce() + Send + 'static, body: F)
where
    F: FnOnce() -> serde_json::Value + Send + 'static,
{
    let app2 = app;
    let op_id2 = op_id;
    std::thread::spawn(move || {
        let summary =
            std::panic::catch_unwind(std::panic::AssertUnwindSafe(body)).unwrap_or_else(|p| {
                let detail = p
                    .downcast_ref::<&str>()
                    .map(|s| s.to_string())
                    .or_else(|| p.downcast_ref::<String>().cloned())
                    .unwrap_or_else(|| "panic".to_string());
                log::error!("op {op_id2} panicked: {detail}");
                serde_json::json!({ "error": format!("operation failed unexpectedly: {detail}") })
            });
        finish();
        let _ = app2.emit(
            "op://done",
            serde_json::json!({ "op_id": op_id2, "summary": summary }),
        );
    });
}
