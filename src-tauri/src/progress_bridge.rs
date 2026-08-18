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

    pub fn register(&self, id: &str, label: &str) -> Arc<OpHandle> {
        let handle = Arc::new(OpHandle {
            stop: Arc::new(AtomicBool::new(false)),
            pause: Arc::new(AtomicBool::new(false)),
            label: label.to_string(),
        });
        self.ops
            .lock()
            .unwrap()
            .insert(id.to_string(), handle.clone());
        handle
    }

    pub fn cancel(&self, id: &str) -> bool {
        match self.ops.lock().unwrap().get(id) {
            Some(h) => {
                h.stop.store(true, std::sync::atomic::Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    /// Set pause state; returns Some(paused) when the op exists.
    pub fn set_paused(&self, id: &str, paused: bool) -> Option<bool> {
        self.ops.lock().unwrap().get(id).map(|h| {
            h.pause.store(paused, std::sync::atomic::Ordering::Relaxed);
            paused
        })
    }

    pub fn finish(&self, id: &str) {
        self.ops.lock().unwrap().remove(id);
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
        let mut last_emit = std::time::Instant::now() - EMIT_INTERVAL;
        while let Ok(pd) = rx.recv() {
            let now = std::time::Instant::now();
            if now - last_emit < EMIT_INTERVAL {
                continue;
            }
            last_emit = now;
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
