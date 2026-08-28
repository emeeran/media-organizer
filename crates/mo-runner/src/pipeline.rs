//! Run pipeline — port of `backend/infra/jobs.py` (§9). Tauri-free: progress
//! flows out through the [`EventSink`] trait.

use mo_domain::batch::{execute_batch_atomic, validate_batch};
use mo_domain::disposition::plan_operations;
use mo_domain::gateway::{Clock, FilesystemGateway, Geocoder, MetadataReader};
use mo_domain::item::{DuplicateGroup, Item};
use mo_domain::model::*;
use mo_domain::selection::elect_keeper;
use mo_store::Store;
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

/// Where the pipeline sends progress/state events. Implemented by the Tauri
/// shell (rate-limited emit) and by tests (collector).
pub trait EventSink: Send + Sync {
    fn progress(&self, event: ProgressEvent);
}

/// In-memory view of a Run (FR-39) — polling + events.
pub struct RunSnapshot {
    pub run_id: String,
    pub source_tree: String,
    pub state: Mutex<RunStateLite>,
    pub phase: Mutex<RunStateLite>,
    pub current: Mutex<u64>,
    pub total: Mutex<Option<u64>>,
    pub message: Mutex<Option<String>>,
    pub preview: Mutex<Option<RunPreview>>,
    pub error: Mutex<Option<ApiError>>,
    /// Retained for in-memory keeper-override replan (UI #8).
    pub items: Mutex<Option<Vec<Item>>>,
    pub groups: Mutex<Option<Vec<DuplicateGroup>>>,
    pub config: Mutex<Option<RunConfig>>,
    pub skipped: Mutex<Vec<SkippedItem>>,
    pub cancel_requested: Arc<AtomicBool>,
}

/// Mirror of RunState that is trivially copyable under a Mutex.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RunStateLite {
    Created,
    Scanning,
    Detecting,
    Planning,
    Previewed,
    Executing,
    Executed,
    Failed,
    Discarded,
}

impl From<RunStateLite> for RunState {
    fn from(v: RunStateLite) -> Self {
        match v {
            RunStateLite::Created => RunState::Created,
            RunStateLite::Scanning => RunState::Scanning,
            RunStateLite::Detecting => RunState::Detecting,
            RunStateLite::Planning => RunState::Planning,
            RunStateLite::Previewed => RunState::Previewed,
            RunStateLite::Executing => RunState::Executing,
            RunStateLite::Executed => RunState::Executed,
            RunStateLite::Failed => RunState::Failed,
            RunStateLite::Discarded => RunState::Discarded,
        }
    }
}

impl RunStateLite {
    pub fn as_str(&self) -> &'static str {
        match self {
            RunStateLite::Created => "created",
            RunStateLite::Scanning => "scanning",
            RunStateLite::Detecting => "detecting",
            RunStateLite::Planning => "planning",
            RunStateLite::Previewed => "previewed",
            RunStateLite::Executing => "executing",
            RunStateLite::Executed => "executed",
            RunStateLite::Failed => "failed",
            RunStateLite::Discarded => "discarded",
        }
    }
}

impl RunSnapshot {
    pub fn new(run_id: &str, source_tree: &str) -> Self {
        Self {
            run_id: run_id.into(),
            source_tree: source_tree.into(),
            state: Mutex::new(RunStateLite::Created),
            phase: Mutex::new(RunStateLite::Created),
            current: Mutex::new(0),
            total: Mutex::new(None),
            message: Mutex::new(None),
            preview: Mutex::new(None),
            error: Mutex::new(None),
            items: Mutex::new(None),
            groups: Mutex::new(None),
            config: Mutex::new(None),
            skipped: Mutex::new(Vec::new()),
            cancel_requested: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn emit(
        &self,
        phase: RunStateLite,
        current: u64,
        total: Option<u64>,
        message: &str,
        sink: &dyn EventSink,
    ) {
        *self.phase.lock().unwrap() = phase;
        *self.current.lock().unwrap() = current;
        *self.total.lock().unwrap() = total;
        *self.message.lock().unwrap() = Some(message.into());
        sink.progress(ProgressEvent {
            run_id: self.run_id.clone(),
            phase: phase.into(),
            current,
            total,
            message: Some(message.into()),
        });
    }

    /// Polling payload: ProgressEvent-style while in flight (FR-39).
    pub fn status_payload(&self) -> serde_json::Value {
        serde_json::json!({
            "run_id": self.run_id,
            "state": self.state.lock().unwrap().as_str(),
            "phase": self.phase.lock().unwrap().as_str(),
            "current": *self.current.lock().unwrap(),
            "total": *self.total.lock().unwrap(),
            "message": *self.message.lock().unwrap(),
        })
    }

    pub fn state(&self) -> RunStateLite {
        *self.state.lock().unwrap()
    }

    /// The cancellation flag — shareable with czkawka scans so STOP
    /// interrupts mid-hash instead of at the next item boundary.
    pub fn stop_flag(&self) -> std::sync::Arc<std::sync::atomic::AtomicBool> {
        self.cancel_requested.clone()
    }
}

/// Owned, poison-recovering handle to the run store.
///
/// `PipelineDeps` used to hold a `&Store` borrowed from a `MutexGuard`, which
/// structurally forced every caller to keep the store lock across the whole
/// scan/plan/execute — freezing every other command behind a minutes-long
/// hold. An owned handle makes the lock scope per-call: pipeline code locks
/// only at its write points and nothing can hold the lock across a phase.
#[derive(Clone)]
pub struct StoreHandle(pub Arc<Mutex<Store>>);

impl StoreHandle {
    pub fn new(store: Store) -> Self {
        Self(Arc::new(Mutex::new(store)))
    }

    /// Lock with poison recovery: a panic in one command must not brick every
    /// history/preset/undo command for the rest of the session (the store's
    /// own invariants survive a caller panic — same posture as ToolRegistry).
    pub fn lock(&self) -> std::sync::MutexGuard<'_, Store> {
        self.0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Pipeline dependencies (all trait objects except the store handle).
pub struct PipelineDeps<'a> {
    pub store: StoreHandle,
    pub gateway: &'a dyn FilesystemGateway,
    pub geocoder: &'a dyn Geocoder,
    pub metadata: &'a dyn MetadataReader,
    pub clock: &'a dyn Clock,
    pub allowed_roots: Vec<String>,
}

fn cancelled(snap: &RunSnapshot) -> bool {
    snap.cancel_requested.load(Ordering::Relaxed)
}

/// Walk source trees, admit media by extension, read metadata (FR-1/2/3/6/7).
/// Skipped items (unsupported/unreadable) are appended to snap.skipped.
pub fn scan(
    snap: &RunSnapshot,
    config: &RunConfig,
    deps: &PipelineDeps<'_>,
    sink: &dyn EventSink,
) -> Result<Vec<Item>, OrganizerError> {
    let photo_exts: HashSet<String> = config
        .photo_formats
        .iter()
        .map(|e| e.to_lowercase())
        .collect();
    let video_exts: HashSet<String> = config
        .video_formats
        .iter()
        .map(|e| e.to_lowercase())
        .collect();
    let raw_exts: HashSet<String> = if config.include_raw {
        config
            .raw_formats
            .iter()
            .map(|e| e.to_lowercase())
            .collect()
    } else {
        HashSet::new()
    };
    let dupes_dir = config.dupes_found_dir.to_lowercase();

    let mut entries: Vec<(String, MediaKind)> = Vec::new();
    let mut visited: HashSet<String> = HashSet::new();
    for source in &config.source_trees {
        for (dirpath, names) in deps.gateway.walk(source) {
            let dir_path = Path::new(&dirpath);
            // bound symlink loops (NFR-14)
            let real_dir = std::fs::canonicalize(dir_path)
                .map(|p| p.to_string_lossy().to_string())
                .unwrap_or_else(|_| dirpath.clone());
            if !visited.insert(real_dir) {
                continue;
            }
            for name in names {
                // FR-4 / A14: skip the dupes-found folder
                if config.exclude_dupes_found
                    && !dupes_dir.is_empty()
                    && dir_path
                        .components()
                        .any(|c| c.as_os_str().to_string_lossy().to_lowercase() == dupes_dir)
                {
                    continue;
                }
                let ext = name.rsplit('.').next().unwrap_or("").to_lowercase();
                let full = dir_path.join(&name).to_string_lossy().to_string();
                if photo_exts.contains(&ext) || raw_exts.contains(&ext) {
                    entries.push((full, MediaKind::Photo));
                } else if video_exts.contains(&ext) {
                    entries.push((full, MediaKind::Video));
                }
            }
        }
    }
    snap.emit(
        RunStateLite::Scanning,
        entries.len() as u64,
        Some(entries.len() as u64),
        "scan complete",
        sink,
    );

    // Read metadata per entry; per-entry failures become SkippedItems.
    let mut items = Vec::new();
    let total = entries.len() as u64;
    for (i, (path, kind)) in entries.into_iter().enumerate() {
        if cancelled(snap) {
            return Err(OrganizerError::ValidationFailed {
                message: "cancelled".into(),
                details: serde_json::Value::Null,
            });
        }
        let meta = deps.metadata.read(&path, kind);
        if meta.size_bytes == 0 && std::fs::metadata(&path).is_err() {
            snap.skipped.lock().unwrap().push(SkippedItem {
                path,
                reason: "unreadable".into(),
            });
            continue;
        }
        items.push(Item {
            path,
            media_kind: kind,
            size_bytes: meta.size_bytes,
            capture_date: meta.capture_date,
            mtime: meta.mtime,
            latitude: meta.geo.latitude,
            longitude: meta.geo.longitude,
            signature: String::new(),
            fingerprint: ContentFingerprint::default(),
        });
        if (i as u64).is_multiple_of(25) || i as u64 + 1 == total {
            snap.emit(
                RunStateLite::Scanning,
                i as u64 + 1,
                Some(total),
                "reading metadata",
                sink,
            );
        }
    }
    snap.emit(
        RunStateLite::Scanning,
        items.len() as u64,
        Some(total),
        "metadata complete",
        sink,
    );
    Ok(items)
}

/// Build the plan: keeper election + organization + quarantine (§8.4/8.5).
pub fn plan(
    snap: &RunSnapshot,
    config: &RunConfig,
    items: Vec<Item>,
    groups: Vec<DuplicateGroup>,
    deps: &PipelineDeps<'_>,
) -> Result<(Vec<Operation>, RunSummary, Vec<DuplicateGroupPreview>), OrganizerError> {
    let root = PathBuf::from(
        config
            .destination_root
            .clone()
            .or_else(|| config.source_trees.first().cloned())
            .unwrap_or_default(),
    );
    // Planning walks every retained item and can stat the tree repeatedly; on a
    // large library it is long enough that STOP has to be honoured here too.
    if cancelled(snap) {
        return Err(OrganizerError::ValidationFailed {
            message: "cancelled".into(),
            details: serde_json::Value::Null,
        });
    }
    let operations = plan_operations(
        &items,
        &groups,
        config,
        &root,
        deps.gateway,
        deps.geocoder,
        None,
    );
    validate_batch(&operations, &root, &deps.allowed_roots, deps.gateway)?;

    let group_previews: Vec<DuplicateGroupPreview> = groups
        .iter()
        .map(|g| group_preview(g, config.retention_strategy, None))
        .collect();
    let summary = build_summary(&items, &groups, &operations, config);
    // Retain plan inputs for in-memory keeper-override replan (UI #8).
    *snap.items.lock().unwrap() = Some(items);
    *snap.groups.lock().unwrap() = Some(groups);
    *snap.config.lock().unwrap() = Some(config.clone());
    Ok((operations, summary, group_previews))
}

pub fn group_preview(
    g: &DuplicateGroup,
    strategy: RetentionStrategy,
    forced_keeper_path: Option<&str>,
) -> DuplicateGroupPreview {
    let keeper = elect_keeper(g, strategy, forced_keeper_path);
    DuplicateGroupPreview {
        group_id: g.group_id.clone(),
        fingerprint: g.signature.clone(),
        member_paths: g.members.iter().map(|m| m.path.clone()).collect(),
        keeper_path: keeper.path.clone(),
        dupes: g
            .members
            .iter()
            .filter(|m| m.path != keeper.path)
            .map(|m| m.path.clone())
            .collect(),
        members: g
            .members
            .iter()
            .map(|m| GroupMember {
                path: m.path.clone(),
                media_kind: m.media_kind,
                size_bytes: m.size_bytes,
                capture_date: m.capture_date.clone(),
            })
            .collect(),
    }
}

pub fn build_summary(
    items: &[Item],
    groups: &[DuplicateGroup],
    operations: &[Operation],
    config: &RunConfig,
) -> RunSummary {
    let dupe_count: usize = groups
        .iter()
        .map(|g| g.members.len().saturating_sub(1))
        .sum();
    let sidecar_exts: HashSet<String> = config
        .sidecar_formats
        .iter()
        .map(|e| e.to_lowercase())
        .collect();
    let sidecar_count = operations
        .iter()
        .filter(|op| {
            op.kind == OperationKind::Move
                && Path::new(&op.source)
                    .extension()
                    .map(|e| e.to_string_lossy().to_lowercase())
                    .map(|e| sidecar_exts.contains(&e))
                    .unwrap_or(false)
        })
        .count();
    RunSummary {
        duplicate_groups: groups.len(),
        dupes_to_quarantine: dupe_count,
        keepers: groups.len(),
        unique_files: items.len().saturating_sub(dupe_count),
        moves_planned: operations
            .iter()
            .filter(|o| o.kind == OperationKind::Move)
            .count(),
        sidecars_planned: sidecar_count,
    }
}

/// Execute a persisted preview atomically + append History (FR-31/29/32).
/// Live move progress flows through `sink` (EXECUTING phase, FR-39).
pub fn confirm_execute(
    run_id: &str,
    operations: Vec<Operation>,
    config: &RunConfig,
    deps: &PipelineDeps<'_>,
    sink: &dyn EventSink,
    snap: Option<&RunSnapshot>,
) -> Result<BatchRecord, OrganizerError> {
    let root = PathBuf::from(
        config
            .destination_root
            .clone()
            .or_else(|| config.source_trees.first().cloned())
            .unwrap_or_default(),
    );
    // Re-resolve destinations that appeared since planning (NFR-3).
    let operations = mo_domain::batch::resolve_existing_destinations(operations, deps.gateway);
    // Re-validate before side effects (FR-28 AC1).
    validate_batch(&operations, &root, &deps.allowed_roots, deps.gateway)?;

    let last_emit = Mutex::new(std::time::Instant::now());
    let sink_emitter = |done: u64, total: u64| {
        let mut le = last_emit.lock().unwrap();
        if le.elapsed() >= std::time::Duration::from_millis(250) || done == total {
            *le = std::time::Instant::now();
            if let Some(s) = snap {
                s.emit(
                    RunStateLite::Executing,
                    done,
                    Some(total),
                    "moving files",
                    sink,
                );
            } else {
                sink.progress(ProgressEvent {
                    run_id: run_id.into(),
                    phase: RunState::Executing,
                    current: done,
                    total: Some(total),
                    message: Some("moving files".into()),
                });
            }
        }
    };
    // Record intent BEFORE any side effect. The row exists — carrying the
    // planned inverses — from the first move onward, so a crash mid-execute
    // leaves evidence and a record to undo from, instead of files that moved
    // with nothing to put them back. `begin_batch` reserves the LIFO seq in the
    // same transaction, which also removes the concurrent-confirm UNIQUE
    // collision the old `next_batch_seq()` + `append_batch()` pair allowed.
    let batch_id = uuid::Uuid::new_v4().to_string();
    let mut batch = BatchRecord {
        batch_id: batch_id.clone(),
        run_id: run_id.into(),
        seq: 0,
        state: BatchState::Pending,
        created_at: deps.clock.now_utc_iso(),
        executed_at: None,
        undone_at: None,
        operations: operations.clone(),
    };
    batch.seq = deps.store.lock().begin_batch(&batch)?;

    // STOP has to reach the move loop itself, not just the scan before it.
    let cancel_flag = snap.map(|s| s.stop_flag());
    let cancelled_now = || {
        cancel_flag
            .as_ref()
            .is_some_and(|f| f.load(Ordering::Relaxed))
    };
    let executed = match execute_batch_atomic(
        &operations,
        deps.gateway,
        &mut |d, t| sink_emitter(d, t),
        &cancelled_now,
    ) {
        Ok(executed) => executed,
        Err(failure) => {
            // A clean unwind put every applied move back at its source, so
            // the pending row now describes work that did not happen —
            // drop it. A dirty unwind means some files are still sitting
            // at their destinations and this row is the only record of
            // them: leave it `pending` (it stays out of the LIFO chain
            // either way, and startup warns about it for exactly this).
            if failure.rollback_clean() {
                let _ = deps.store.lock().abandon_batch(&batch_id);
            }
            return Err(failure.err);
        }
    };

    let now = deps.clock.now_utc_iso();
    batch.state = BatchState::Executed;
    batch.executed_at = Some(now.clone());
    batch.operations = executed;
    deps.store
        .lock()
        .finalize_batch(&batch_id, &batch.operations, &now)?;
    deps.store
        .lock()
        .set_run_state(run_id, RunState::Executed, None, None, Some(&now))?;
    Ok(batch)
}

/// Persist a fingerprint-phase checkpoint so a crashed scan can resume (#9).
/// Checkpointing must never fail the run.
pub fn save_checkpoint(
    store: &Store,
    run_id: &str,
    config: &RunConfig,
    items: &[Item],
    skipped: &[SkippedItem],
) {
    let payload = serde_json::json!({
        "config": config,
        "skipped": skipped,
        "items": items.iter().map(|it| serde_json::json!({
            "path": it.path,
            "media_kind": match it.media_kind { MediaKind::Photo => "photo", MediaKind::Video => "video" },
            "size_bytes": it.size_bytes,
            "capture_date": it.capture_date,
            "mtime": it.mtime,
            "latitude": it.latitude,
            "longitude": it.longitude,
            "signature": it.signature,
            "fingerprint": it.fingerprint,
        })).collect::<Vec<_>>(),
    });
    let _ = store.save_checkpoint(run_id, &payload);
}

/// Rehydrate items from a checkpoint payload (resume path, #9).
pub fn items_from_checkpoint(
    payload: &serde_json::Value,
) -> Option<(RunConfig, Vec<Item>, Vec<SkippedItem>)> {
    let config: RunConfig = serde_json::from_value(payload.get("config")?.clone()).ok()?;
    let skipped: Vec<SkippedItem> =
        serde_json::from_value(payload.get("skipped")?.clone()).unwrap_or_default();
    let mut items = Vec::new();
    for i in payload.get("items")?.as_array()? {
        items.push(Item {
            path: i.get("path")?.as_str()?.into(),
            media_kind: if i.get("media_kind")?.as_str()? == "video" {
                MediaKind::Video
            } else {
                MediaKind::Photo
            },
            size_bytes: i.get("size_bytes")?.as_u64()?,
            capture_date: i
                .get("capture_date")
                .and_then(|v| v.as_str())
                .map(String::from),
            mtime: i.get("mtime").and_then(|v| v.as_str()).map(String::from),
            latitude: i.get("latitude").and_then(|v| v.as_f64()),
            longitude: i.get("longitude").and_then(|v| v.as_f64()),
            signature: i
                .get("signature")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .into(),
            // save_checkpoint persists this; restoring a default discarded the
            // decomposed matcher values a resumed run still needs.
            fingerprint: i
                .get("fingerprint")
                .and_then(|v| serde_json::from_value::<ContentFingerprint>(v.clone()).ok())
                .unwrap_or_default(),
        });
    }
    Some((config, items, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Structural guard: `PipelineDeps` must stay `Send` so Phase-3 command
    /// offloading can move it onto blocking threads. This fails to compile the
    /// moment a borrowed `MutexGuard` (or any `!Send` field) sneaks back in.
    #[test]
    fn pipeline_deps_is_send() {
        fn assert_send<T: Send>() {}
        assert_send::<PipelineDeps<'static>>();
        assert_send::<StoreHandle>();
    }

    #[test]
    fn store_handle_recovers_from_poison() {
        // A panic under the lock must not brick every later store access.
        let dir = std::env::temp_dir().join(format!("mo-storehandle-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let handle = StoreHandle::new(Store::open(&dir.join("t.db")).unwrap());
        let for_panic = handle.clone();
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {
            let _guard = for_panic.lock();
            panic!("poison the store mutex");
        }));
        let guard = handle.lock();
        // Any store call proving the handle is usable again.
        assert_eq!(
            guard.total_batches(None).unwrap_or(0),
            0,
            "store usable after a poisoned lock"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
