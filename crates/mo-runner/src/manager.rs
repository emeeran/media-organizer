//! Run manager — port of `JobManager` (§9). Owns live RunSnapshots and drives
//! the pipeline phases sequentially on a blocking task. One run at a time.

use crate::pipeline::{self, PipelineDeps, RunSnapshot};
use mo_domain::item::DuplicateGroup;
use mo_domain::model::*;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

pub struct RunManager {
    runs: Mutex<HashMap<String, Arc<RunSnapshot>>>,
}

impl Default for RunManager {
    fn default() -> Self {
        Self {
            runs: Mutex::new(HashMap::new()),
        }
    }
}

impl RunManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn snapshot(&self, run_id: &str) -> Option<Arc<RunSnapshot>> {
        self.runs.lock().unwrap().get(run_id).cloned()
    }

    /// Request cancellation of a running scan (#12). The pipeline notices the
    /// flag at the next item boundary and finalizes as DISCARDED.
    pub fn cancel(&self, run_id: &str) -> bool {
        match self.snapshot(run_id) {
            Some(snap) => {
                snap.cancel_requested
                    .store(true, std::sync::atomic::Ordering::Relaxed);
                true
            }
            None => false,
        }
    }

    /// Signal every live run to stop (app shutdown) — the drain used to skip
    /// runs entirely, the one path that actually moves files, so quitting
    /// mid-execute killed the process mid-batch.
    pub fn cancel_all(&self) -> usize {
        let runs: Vec<Arc<RunSnapshot>> = self.runs.lock().unwrap().values().cloned().collect();
        for r in &runs {
            r.cancel_requested
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        runs.len()
    }

    /// Live (registered, not yet dropped) runs — the shutdown drain's wait
    /// predicate includes this.
    pub fn live_count(&self) -> usize {
        self.runs.lock().unwrap().len()
    }

    /// Register a run and spawn its pipeline (organize-only in M3; detection
    /// stages arrive in M4/M5). `deps` and `sink` are moved onto the task.
    pub fn submit<F, Fut>(&self, run_id: &str, config: RunConfig, drive: F) -> Arc<RunSnapshot>
    where
        F: FnOnce(Arc<RunSnapshot>, RunConfig) -> Fut + Send + 'static,
        Fut: std::future::Future<Output = ()> + Send + 'static,
    {
        let snap = Arc::new(RunSnapshot::new(
            run_id,
            config
                .source_trees
                .first()
                .map(String::as_str)
                .unwrap_or(""),
        ));
        self.runs
            .lock()
            .unwrap()
            .insert(run_id.into(), snap.clone());
        let snap_task = snap.clone();
        tauri_async_spawn(Box::pin(async move {
            drive(snap_task, config).await;
        }));
        snap
    }

    pub fn drop_run(&self, run_id: &str) {
        self.runs.lock().unwrap().remove(run_id);
    }
}

/// Spawn helper decoupled from Tauri: the app crate wires this to
/// `tauri::async_runtime::spawn` via a boxed future; tests use plain threads.
pub type SpawnFn = fn(fut: BoxFuture);

/// A boxed, sendable future — the unit of work the spawn hook accepts.
pub type BoxFuture = std::pin::Pin<Box<dyn std::future::Future<Output = ()> + Send + 'static>>;

static SPAWN_HOOK: Mutex<Option<SpawnFn>> = Mutex::new(None);

pub fn set_spawn_hook(f: SpawnFn) {
    *SPAWN_HOOK.lock().unwrap() = Some(f);
}

fn tauri_async_spawn(fut: BoxFuture) {
    let hook = SPAWN_HOOK.lock().unwrap();
    match *hook {
        Some(spawn) => spawn(fut),
        None => {
            drop(hook);
            std::thread::spawn(move || block_on(fut));
        }
    }
}

/// Minimal std-only executor for the no-runtime path (tests, non-Tauri
/// binaries). The old noop-waker busy-poll burned a full core per pending
/// future; this parks the thread and is woken by the future's real waker.
fn block_on(mut fut: BoxFuture) {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::{Wake, Waker};

    /// Wakes the executor thread. `thread::park`/`unpark` only pair on the
    /// SAME thread, and `wake` runs on whichever thread the future was woken
    /// from — so the executor's handle must be captured up front.
    struct Parker {
        unparker: std::thread::Thread,
        flagged: AtomicBool,
    }
    impl Wake for Parker {
        fn wake(self: Arc<Self>) {
            // Flag first so a wake landing before park isn't lost.
            self.flagged.store(true, Ordering::Release);
            self.unparker.unpark();
        }
    }

    let parked = Arc::new(Parker {
        unparker: std::thread::current(),
        flagged: AtomicBool::new(false),
    });
    let waker = Waker::from(parked.clone());
    let mut cx = std::task::Context::from_waker(&waker);
    loop {
        if fut.as_mut().poll(&mut cx).is_ready() {
            return;
        }
        while !parked.flagged.swap(false, Ordering::Acquire) {
            std::thread::park();
        }
    }
}

/// Replan with per-group forced keepers (UI #8) — recomputes operations from
/// the retained snapshot inputs and replaces the persisted preview.
pub fn replan(
    snap: &RunSnapshot,
    run_id: &str,
    overrides: &HashMap<String, String>,
    deps: &PipelineDeps<'_>,
) -> Result<RunPreview, OrganizerError> {
    let config =
        snap.config
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| OrganizerError::RunNotInMemory {
                message: "run is no longer in memory".into(),
            })?;
    let items =
        snap.items
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| OrganizerError::RunNotInMemory {
                message: "run is no longer in memory".into(),
            })?;
    let groups =
        snap.groups
            .lock()
            .unwrap()
            .clone()
            .ok_or_else(|| OrganizerError::RunNotInMemory {
                message: "run is no longer in memory".into(),
            })?;
    let root = std::path::PathBuf::from(
        config
            .destination_root
            .clone()
            .or_else(|| config.source_trees.first().cloned())
            .unwrap_or_default(),
    );
    let operations = mo_domain::disposition::plan_operations(
        &items,
        &groups,
        &config,
        &root,
        deps.gateway,
        deps.geocoder,
        Some(overrides),
    );
    mo_domain::batch::validate_batch(&operations, &root, &deps.allowed_roots, deps.gateway)?;
    let group_previews: Vec<DuplicateGroupPreview> = groups
        .iter()
        .map(|g| {
            pipeline::group_preview(
                g,
                config.retention_strategy,
                overrides.get(&g.group_id).map(String::as_str),
            )
        })
        .collect();
    let summary = pipeline::build_summary(&items, &groups, &operations, &config);
    deps.store
        .lock()
        .persist_preview(run_id, &group_previews, &operations)?;
    let preview = RunPreview {
        run_id: run_id.into(),
        state: RunState::Previewed,
        source_tree: config.source_trees.first().cloned().unwrap_or_default(),
        source_trees: config.source_trees.clone(),
        inventory_count: items.len(),
        skipped: snap.skipped.lock().unwrap().clone(),
        groups: group_previews,
        operations,
        summary,
    };
    deps.store.lock().set_preview(run_id, &preview)?;
    *snap.preview.lock().unwrap() = Some(preview.clone());
    Ok(preview)
}

/// Validate keeper overrides against group membership (UI #8 preconditions).
pub fn validate_overrides(
    overrides: &HashMap<String, String>,
    groups: &[DuplicateGroup],
) -> Result<(), OrganizerError> {
    for (gid, path) in overrides {
        let Some(g) = groups.iter().find(|g| &g.group_id == gid) else {
            return Err(OrganizerError::NotFound {
                message: format!("unknown group {gid}"),
            });
        };
        if !g.members.iter().any(|m| &m.path == path) {
            return Err(OrganizerError::InvalidKeeper {
                message: "keeper path is not a member of the group".into(),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// A future that goes Pending once, hands its waker out, and completes on
    /// the next poll — the shape that used to spin a core forever under the
    /// noop-waker executor.
    #[test]
    fn block_on_parks_until_woken() {
        struct Shared {
            waker: Mutex<Option<std::task::Waker>>,
            ready: AtomicBool,
        }
        let shared = Arc::new(Shared {
            waker: Mutex::new(None),
            ready: AtomicBool::new(false),
        });
        let fut_shared = shared.clone();
        let fut: BoxFuture = Box::pin(async move {
            std::future::poll_fn(move |cx| {
                if fut_shared.ready.load(Ordering::Acquire) {
                    std::task::Poll::Ready(())
                } else {
                    *fut_shared.waker.lock().unwrap() = Some(cx.waker().clone());
                    std::task::Poll::Pending
                }
            })
            .await
        });
        let wake_shared = shared.clone();
        let handle = std::thread::spawn(move || {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            loop {
                if let Some(w) = wake_shared.waker.lock().unwrap().take() {
                    wake_shared.ready.store(true, Ordering::Release);
                    w.wake();
                    break;
                }
                assert!(
                    std::time::Instant::now() < deadline,
                    "waker never handed out"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
        });
        // Returns (rather than hanging or spinning) only if the executor
        // parks and wakes correctly.
        block_on(fut);
        handle.join().unwrap();
    }
}
