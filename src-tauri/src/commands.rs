//! Tauri commands — the 31-route REST surface ported to IPC (ADR-11).
//! Path allowlist enforced here (ADR-15); every mutation flows through the
//! Operation-batch pipeline (ADR-16).

use mo_domain::gateway::Clock;
use mo_domain::model::*;
use mo_domain::organize::is_within;
use mo_runner::pipeline::{self, EventSink, PipelineDeps, RunStateLite};
use mo_runner::{replan, validate_overrides, RunManager};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

pub struct ClockImpl;
impl Clock for ClockImpl {
    fn now_utc_iso(&self) -> String {
        chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
    }
}

/// Event bridge: RunSnapshot emissions → `run://progress` (rate-limited by the
/// pipeline itself) + `run://state` on terminal transitions.
pub struct TauriSink {
    pub app: AppHandle,
}

impl EventSink for TauriSink {
    fn progress(&self, event: ProgressEvent) {
        let _ = self.app.emit("run://progress", &event);
    }
}

pub fn api_err(e: &OrganizerError) -> serde_json::Value {
    serde_json::to_value(ApiError::from(e)).unwrap_or_default()
}

/// Await a blocking job off the UI thread. Sync Tauri commands run on the main
/// thread (Tauri v2), so anything that scans, hashes, walks, or moves files
/// has to be offloaded — a minutes-long scan otherwise freezes the window.
pub(crate) async fn run_blocking<T, F>(f: F) -> Result<T, serde_json::Value>
where
    T: Send + 'static,
    F: FnOnce() -> Result<T, serde_json::Value> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| {
        serde_json::json!({
            "code": "internal_error",
            "message": format!("background task failed: {e}"),
        })
    })?
}

/// Path allowlist decision (ADR-15).
///
/// An unconfigured allowlist is a dev convenience, not a shipping policy: in a
/// debug build empty roots means "everything" so `cargo tauri dev` works with no
/// setup, but in a release build it means "nothing". A packaged app that a user
/// launches without `MEDIA_ORG_ALLOWED_ROOTS` must not hand an injected webview
/// the whole filesystem — the failure has to be a visible error, not silence.
pub fn under_allowed_root(path: &Path, allowed_roots: &[String]) -> bool {
    if allowed_roots.is_empty() {
        return cfg!(debug_assertions);
    }
    allowed_roots
        .iter()
        .any(|allowed| is_within(path, Path::new(allowed)))
}

pub fn validate_source_trees(
    config: &RunConfig,
    allowed_roots: &[String],
) -> Result<PathBuf, OrganizerError> {
    if config.source_trees.is_empty() {
        return Err(OrganizerError::InvalidSourceTree {
            message: "source_trees must contain at least one directory".into(),
        });
    }
    for raw in &config.source_trees {
        let src = Path::new(raw);
        if !src.is_absolute() {
            return Err(OrganizerError::InvalidSourceTree {
                message: format!("source_tree must be an absolute path: {raw}"),
            });
        }
        if !src.is_dir() {
            return Err(OrganizerError::InvalidSourceTree {
                message: format!("source_tree is not an existing directory: {raw}"),
            });
        }
        if !under_allowed_root(src, allowed_roots) {
            return Err(OrganizerError::PathNotAllowed {
                message: format!("source_tree outside allowed roots: {raw}"),
            });
        }
    }
    let dest = config
        .destination_root
        .clone()
        .unwrap_or_else(|| config.source_trees.first().cloned().unwrap_or_default());
    let dest_path = Path::new(&dest);
    if !dest_path.is_absolute() {
        return Err(OrganizerError::InvalidSourceTree {
            message: format!("destination_root must be an absolute path: {dest}"),
        });
    }
    if !under_allowed_root(dest_path, allowed_roots) {
        return Err(OrganizerError::PathNotAllowed {
            message: format!("destination_root outside allowed roots: {dest}"),
        });
    }
    Ok(dest_path.to_path_buf())
}

/// Drive a full run pipeline (scan → [detect] → plan → preview). Organize-only
/// in M3; detection stages wire in at M4/M5 behind the same driver.
async fn drive_run(
    app: AppHandle,
    state: Arc<AppStateInner>,
    snap: Arc<mo_runner::RunSnapshot>,
    config: RunConfig,
) {
    let sink = TauriSink { app: app.clone() };
    let result: Result<(), OrganizerError> = {
        let deps = state.deps();
        *snap.state.lock().unwrap() = RunStateLite::Scanning;
        snap.emit(
            RunStateLite::Scanning,
            0,
            None,
            "scanning source tree",
            &sink,
        );
        let items = match pipeline::scan(&snap, &config, &deps, &sink) {
            Ok(items) => items,
            Err(e) => return finalize_failed(&app, &snap, &e, &state),
        };

        // Detection stages (M4): exact dupes (Blake3+cache) + perceptual photos.
        // Video similarity arrives with M5 (similario).
        let mut groups: Option<Vec<mo_domain::item::DuplicateGroup>> = None;
        if config.run_mode != mo_domain::model::RunMode::Organize {
            *snap.state.lock().unwrap() = RunStateLite::Detecting;
            snap.emit(
                RunStateLite::Detecting,
                0,
                None,
                "detecting exact duplicates",
                &sink,
            );
            let tool_params = mo_tools::ToolParams {
                included_directories: config.source_trees.clone(),
                excluded_directories: if config.exclude_dupes_found {
                    config
                        .source_trees
                        .iter()
                        .map(|t| format!("{t}/{}", config.dupes_found_dir))
                        .collect()
                } else {
                    vec![]
                },
                allowed_extensions: config.allowed_extensions(),
                minimal_file_size: 1,
                sensitivity: Some(config.sensitivity),
                ..Default::default()
            };
            let stop_flag = snap.stop_flag();
            let progress_tx = crate::progress_bridge::spawn_bridge(&app, &snap.run_id, "dedupe");
            let exact = match mo_tools::duplicates::scan_exact_duplicates(
                &tool_params,
                &stop_flag,
                Some(&progress_tx),
            ) {
                Ok(r) => r,
                Err(e) => return finalize_failed(&app, &snap, &e, &state),
            };
            let mut all_groups = exact.groups.clone();
            snap.emit(
                RunStateLite::Detecting,
                0,
                None,
                "detecting similar photos",
                &sink,
            );
            let similar = match mo_tools::duplicates::scan_similar_images(
                &tool_params,
                config.sensitivity,
                &stop_flag,
                Some(&progress_tx),
            ) {
                Ok(r) => r,
                Err(e) => return finalize_failed(&app, &snap, &e, &state),
            };
            // A byte-identical pair is also a perceptual match: drop perceptual
            // groups whose members are all already claimed by an exact group,
            // and drop any member already claimed (prevents one file being
            // keeper in one group and dupe in another → two moves for one
            // source, which would fail validation and roll back the batch).
            let claimed = mo_tools::duplicates::exact_group_paths(&exact);
            for g in similar.groups {
                let fresh: Vec<_> = g
                    .members
                    .into_iter()
                    .filter(|m| !claimed.contains(&m.path))
                    .collect();
                if fresh.len() >= 2 {
                    all_groups.push(mo_domain::item::DuplicateGroup {
                        members: fresh,
                        ..g
                    });
                }
            }
            snap.emit(
                RunStateLite::Detecting,
                0,
                None,
                "detecting similar videos",
                &sink,
            );
            let vids = match mo_tools::files_scans::scan_similar_videos(
                &tool_params,
                &stop_flag,
                Some(&progress_tx),
            ) {
                Ok(r) => r,
                Err(e) => return finalize_failed(&app, &snap, &e, &state),
            };
            all_groups.extend(vids.groups);
            all_groups.sort_by(|a, b| a.members[0].path.cmp(&b.members[0].path));
            // Enrich members with EXIF metadata for keeper election + UI.
            for g in &mut all_groups {
                for m in &mut g.members {
                    let meta = deps.metadata.read(&m.path, m.media_kind);
                    m.capture_date = meta.capture_date;
                    m.size_bytes = meta.size_bytes;
                }
            }
            groups = Some(all_groups);
        }

        *snap.state.lock().unwrap() = RunStateLite::Planning;
        snap.emit(
            RunStateLite::Planning,
            0,
            None,
            "planning disposition",
            &sink,
        );
        // Organize-only runs never entered the detection block above — they
        // plan with zero groups (every file retained + organized).
        let groups = groups.unwrap_or_default();
        let (operations, summary, group_previews) =
            match pipeline::plan(&snap, &config, items, groups, &deps) {
                Ok(v) => v,
                Err(e) => return finalize_failed(&app, &snap, &e, &state),
            };
        if let Err(e) =
            deps.store
                .lock()
                .persist_preview(&snap.run_id, &group_previews, &operations)
        {
            return finalize_failed(&app, &snap, &e, &state);
        }
        let skipped = snap.skipped.lock().unwrap().clone();
        let preview = RunPreview {
            run_id: snap.run_id.clone(),
            state: RunState::Previewed,
            source_tree: config.source_trees.first().cloned().unwrap_or_default(),
            source_trees: config.source_trees.clone(),
            inventory_count: snap
                .items
                .lock()
                .unwrap()
                .as_ref()
                .map(|v| v.len())
                .unwrap_or(0),
            skipped,
            groups: group_previews,
            operations,
            summary,
        };
        if let Err(e) = deps.store.lock().set_preview(&snap.run_id, &preview) {
            return finalize_failed(&app, &snap, &e, &state);
        }
        let _ =
            deps.store
                .lock()
                .set_run_state(&snap.run_id, RunState::Previewed, None, None, None);
        *snap.preview.lock().unwrap() = Some(preview);
        *snap.state.lock().unwrap() = RunStateLite::Previewed;
        let _ = deps.store.lock().delete_checkpoint(&snap.run_id);
        snap.emit(RunStateLite::Previewed, 1, Some(1), "preview ready", &sink);
        let _ = app.emit(
            "run://state",
            serde_json::json!({"run_id": snap.run_id, "state": "previewed"}),
        );
        Ok(())
    };
    let _ = result;
}

fn finalize_failed(
    app: &AppHandle,
    snap: &Arc<mo_runner::RunSnapshot>,
    e: &OrganizerError,
    state: &AppStateInner,
) {
    if e.is_cancelled() {
        *snap.state.lock().unwrap() = RunStateLite::Discarded;
        let _ = state
            .with_store(|s| s.set_run_state(&snap.run_id, RunState::Discarded, None, None, None));
        let _ = app.emit(
            "run://state",
            serde_json::json!({"run_id": snap.run_id, "state": "discarded"}),
        );
        return;
    }
    *snap.error.lock().unwrap() = Some(ApiError::from(e));
    *snap.state.lock().unwrap() = RunStateLite::Failed;
    let _ = state.with_store(|s| {
        s.set_run_state(
            &snap.run_id,
            RunState::Failed,
            None,
            Some(&serde_json::to_string(&api_err(e)).unwrap_or_default()),
            None,
        )
    });
    let _ = app.emit(
        "run://state",
        serde_json::json!({"run_id": snap.run_id, "state": "failed", "error": api_err(e)}),
    );
}

// The shared inner state type (kept private shape, public Arc wrapper below).
pub struct AppStateInner {
    pub settings: crate::settings::AppSettings,
    pub thumbnails: crate::thumbnail::ThumbnailService,
    /// rusqlite Connection is Send but not Sync (ADR-13): one Mutex-guarded
    /// conn. Arc'd so pipelines clone a poison-recovering handle instead of
    /// holding the guard across a whole scan/execute.
    pub store: std::sync::Arc<std::sync::Mutex<mo_store::Store>>,
    pub gateway: mo_runner::FsGateway,
    pub geocoder: mo_media::GeocodeAdapter,
    pub metadata: mo_media::ExifMetadataReader,
    pub clock: ClockImpl,
    pub runs: RunManager,
    pub tools: crate::tool_sessions::ToolRegistry,
    pub ops: crate::progress_bridge::OpRegistry,
}

impl AppStateInner {
    /// Pipeline deps with an owned store handle: pipeline code locks only at
    /// its write points, so no caller can hold the store across a phase.
    pub fn deps(&self) -> PipelineDeps<'_> {
        PipelineDeps {
            store: mo_runner::pipeline::StoreHandle(self.store.clone()),
            gateway: &self.gateway,
            geocoder: &self.geocoder,
            metadata: &self.metadata,
            clock: &self.clock,
            allowed_roots: self.settings.allowed_roots.clone(),
        }
    }

    pub fn with_store<R>(&self, f: impl FnOnce(&mo_store::Store) -> R) -> R {
        // Poison recovery: a panic in one command must not brick every
        // history/preset/undo command for the rest of the session.
        f(&self
            .store
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner()))
    }
}

pub type SharedAppState = Arc<AppStateInner>;

// ---- commands ------------------------------------------------------------ //

#[tauri::command(async)]
pub fn app_health() -> serde_json::Value {
    serde_json::json!({ "status": "ok", "version": env!("CARGO_PKG_VERSION"), "engine": "rust-native" })
}

#[tauri::command(async)]
pub fn get_settings(state: State<'_, SharedAppState>) -> crate::settings::AppSettingsView {
    crate::settings::AppSettingsView {
        allowed_roots: state.settings.allowed_roots.clone(),
        thumbnail_size: state.settings.thumbnail_size,
        db_path: state.settings.history_db_path.to_string_lossy().to_string(),
        engine: "rust-native",
    }
}

#[tauri::command(async)]
pub fn create_run(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    config: RunConfig,
) -> Result<RunCreated, serde_json::Value> {
    validate_source_trees(&config, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let run_id = uuid::Uuid::new_v4().to_string();
    let config_json = serde_json::to_string(&config).unwrap();
    state
        .with_store(|s| {
            s.create_run(
                &run_id,
                config
                    .source_trees
                    .first()
                    .map(String::as_str)
                    .unwrap_or(""),
                &config_json,
                &state.clock.now_utc_iso(),
            )
        })
        .map_err(|e| api_err(&e))?;
    let inner: SharedAppState = state.inner().clone();
    let source_tree = config.source_trees.first().cloned().unwrap_or_default();
    let source_trees = config.source_trees.clone();
    let cfg_task = config.clone();
    state.runs.submit(&run_id, config, move |snap, _config| {
        drive_run(app.clone(), inner.clone(), snap, cfg_task)
    });
    Ok(RunCreated {
        run_id,
        state: RunState::Created,
        source_tree,
        source_trees,
    })
}

#[tauri::command(async)]
pub fn get_run(
    state: State<'_, SharedAppState>,
    run_id: String,
) -> Result<serde_json::Value, serde_json::Value> {
    if let Some(snap) = state.runs.snapshot(&run_id) {
        let st = snap.state();
        if let Some(preview) = snap.preview.lock().unwrap().clone() {
            if matches!(
                st,
                RunStateLite::Previewed
                    | RunStateLite::Executing
                    | RunStateLite::Executed
                    | RunStateLite::Failed
            ) {
                let mut v = serde_json::to_value(&preview).unwrap();
                v["state"] = serde_json::json!(st.as_str());
                return Ok(v);
            }
        }
        let mut payload = snap.status_payload();
        if st == RunStateLite::Failed {
            if let Some(err) = snap.error.lock().unwrap().clone() {
                payload["error"] = serde_json::to_value(err).unwrap_or_default();
            }
        }
        return Ok(payload);
    }
    // Snapshot gone (app restart) — reconstruct from the durable plan.
    let Ok(Some(row_state)) = state.with_store(|st| st.get_run_state(&run_id)) else {
        return Err(api_err(&OrganizerError::NotFound {
            message: format!("unknown run {run_id}"),
        }));
    };
    if let Ok(Some(preview)) = state.with_store(|st| st.get_preview(&run_id)) {
        let mut v = serde_json::to_value(&preview).unwrap();
        v["state"] = serde_json::json!(row_state);
        return Ok(v);
    }
    Ok(serde_json::json!({ "run_id": run_id, "state": row_state }))
}

#[tauri::command(async)]
pub fn cancel_run(state: State<'_, SharedAppState>, run_id: String) -> bool {
    state.runs.cancel(&run_id)
}

#[tauri::command]
pub async fn confirm_run(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    run_id: String,
) -> Result<BatchRecord, serde_json::Value> {
    let state = state.inner().clone();
    run_blocking(move || confirm_run_inner(app, state, run_id)).await
}

fn confirm_run_inner(
    app: AppHandle,
    state: SharedAppState,
    run_id: String,
) -> Result<BatchRecord, serde_json::Value> {
    let run_state = state
        .with_store(|s| s.get_run_state(&run_id))
        .map_err(|e| api_err(&e))?
        .ok_or_else(|| {
            api_err(&OrganizerError::NotFound {
                message: format!("unknown run {run_id}"),
            })
        })?;
    if run_state == "executed" {
        return Err(api_err(&OrganizerError::AlreadyExecuted {
            message: "run already executed; use undo to revert".into(),
        }));
    }
    if run_state != "previewed" {
        return Err(api_err(&OrganizerError::NotPreviewed {
            message: format!("run is not in the previewed state (state={run_state})"),
        }));
    }
    let snap = state.runs.snapshot(&run_id);
    if let Some(s) = &snap {
        *s.state.lock().unwrap() = RunStateLite::Executing;
    }
    state
        .with_store(|s| s.set_run_state(&run_id, RunState::Executing, None, None, None))
        .map_err(|e| api_err(&e))?;

    let operations = state
        .with_store(|s| s.load_operations(&run_id))
        .map_err(|e| api_err(&e))?;
    let config_json: String = state
        .with_store(|s| {
            s.conn().query_row(
                "SELECT config_json FROM runs WHERE run_id=?1",
                [&run_id],
                |r| r.get(0),
            )
        })
        .map_err(|e| {
            api_err(&OrganizerError::NotFound {
                message: format!("run row gone: {e}"),
            })
        })?;
    let config: RunConfig = serde_json::from_str(&config_json).map_err(|e| {
        api_err(&OrganizerError::ValidationFailed {
            message: format!("bad config: {e}"),
            details: serde_json::Value::Null,
        })
    })?;

    let sink = TauriSink { app: app.clone() };
    let result = pipeline::confirm_execute(
        &run_id,
        operations,
        &config,
        &state.deps(),
        &sink,
        snap.as_deref(),
    );
    match result {
        Ok(batch) => {
            if let Some(s) = &snap {
                *s.state.lock().unwrap() = RunStateLite::Executed;
            }
            let _ = app.emit(
                "run://state",
                serde_json::json!({"run_id": run_id, "state": "executed"}),
            );
            Ok(batch)
        }
        Err(e) => {
            // A cancelled execute rolled back to the pre-execute state, so the
            // run is still previewed and must stay re-confirmable — mapping it
            // to Failed would brick it behind the `previewed`-only guard above
            // and force a full rescan to retry.
            let (run_state, lite, wire_state, message) = if e.is_cancelled() {
                (
                    RunState::Previewed,
                    RunStateLite::Previewed,
                    "previewed",
                    None,
                )
            } else {
                (
                    RunState::Failed,
                    RunStateLite::Failed,
                    "failed",
                    Some(e.to_string()),
                )
            };
            state
                .with_store(|s| s.set_run_state(&run_id, run_state, None, message.as_deref(), None))
                .ok();
            if let Some(s) = &snap {
                *s.state.lock().unwrap() = lite;
            }
            let _ = app.emit(
                "run://state",
                serde_json::json!({"run_id": run_id, "state": wire_state}),
            );
            Err(api_err(&e))
        }
    }
}

#[tauri::command]
pub async fn override_keepers(
    state: State<'_, SharedAppState>,
    run_id: String,
    overrides: std::collections::HashMap<String, String>,
) -> Result<RunPreview, serde_json::Value> {
    let state = state.inner().clone();
    run_blocking(move || override_keepers_inner(state, run_id, overrides)).await
}

fn override_keepers_inner(
    state: SharedAppState,
    run_id: String,
    overrides: std::collections::HashMap<String, String>,
) -> Result<RunPreview, serde_json::Value> {
    let run_state = state
        .with_store(|s| s.get_run_state(&run_id))
        .map_err(|e| api_err(&e))?
        .ok_or_else(|| {
            api_err(&OrganizerError::NotFound {
                message: format!("unknown run {run_id}"),
            })
        })?;
    if run_state != "previewed" {
        return Err(api_err(&OrganizerError::NotPreviewed {
            message: format!("run is not in the previewed state (state={run_state})"),
        }));
    }
    let snap = state.runs.snapshot(&run_id).ok_or_else(|| {
        api_err(&OrganizerError::RunNotInMemory {
            message: "run is no longer in memory; re-open the run to change keepers".into(),
        })
    })?;
    let groups = snap.groups.lock().unwrap().clone().ok_or_else(|| {
        api_err(&OrganizerError::RunNotInMemory {
            message: "run is no longer in memory".into(),
        })
    })?;
    validate_overrides(&overrides, &groups).map_err(|e| api_err(&e))?;
    let deps = state.deps();
    replan(&snap, &run_id, &overrides, &deps).map_err(|e| api_err(&e))
}

#[tauri::command(async)]
pub fn discard_run(
    state: State<'_, SharedAppState>,
    run_id: String,
) -> Result<(), serde_json::Value> {
    let run_state = state
        .with_store(|s| s.get_run_state(&run_id))
        .map_err(|e| api_err(&e))?
        .ok_or_else(|| {
            api_err(&OrganizerError::NotFound {
                message: format!("unknown run {run_id}"),
            })
        })?;
    if run_state == "executed" {
        return Err(api_err(&OrganizerError::AlreadyExecuted {
            message: "run already executed; use undo to revert".into(),
        }));
    }
    state.runs.cancel(&run_id);
    state
        .with_store(|s| s.delete_run(&run_id))
        .map_err(|e| api_err(&e))?;
    if let Some(snap) = state.runs.snapshot(&run_id) {
        *snap.state.lock().unwrap() = RunStateLite::Discarded;
    }
    state.runs.drop_run(&run_id);
    Ok(())
}

#[tauri::command(async)]
pub fn list_resumable(state: State<'_, SharedAppState>) -> serde_json::Value {
    let checkpoints = state
        .with_store(|s| s.list_checkpoints())
        .unwrap_or_default();
    serde_json::json!({
        "checkpoints": checkpoints.iter().map(|c| serde_json::json!({
            "run_id": c["run_id"],
            "items": c.get("items").and_then(|v| v.as_array()).map(|a| a.len()).unwrap_or(0),
            "source_trees": c.get("config").and_then(|v| v.get("source_trees")).cloned().unwrap_or(serde_json::json!([])),
        })).collect::<Vec<_>>(),
    })
}

#[tauri::command(async)]
pub fn discard_checkpoint(
    state: State<'_, SharedAppState>,
    run_id: String,
) -> Result<(), serde_json::Value> {
    state
        .with_store(|s| s.delete_checkpoint(&run_id))
        .map_err(|e| api_err(&e))
}

#[tauri::command(async)]
pub fn run_report(state: State<'_, SharedAppState>, run_id: String) -> ReportResponse {
    let skipped = state
        .runs
        .snapshot(&run_id)
        .map(|s| s.skipped.lock().unwrap().clone())
        .unwrap_or_default();
    ReportResponse { run_id, skipped }
}

#[tauri::command]
pub async fn resume_run(
    app: AppHandle,
    state: State<'_, SharedAppState>,
    run_id: String,
) -> Result<serde_json::Value, serde_json::Value> {
    let state = state.inner().clone();
    run_blocking(move || resume_run_inner(app, state, run_id)).await
}

fn resume_run_inner(
    app: AppHandle,
    state: SharedAppState,
    run_id: String,
) -> Result<serde_json::Value, serde_json::Value> {
    let Some(checkpoint) = state
        .with_store(|s| s.load_checkpoint(&run_id))
        .map_err(|e| api_err(&e))?
    else {
        return Err(api_err(&OrganizerError::NotFound {
            message: format!("no checkpoint for run {run_id}"),
        }));
    };
    let Some((config, items, skipped)) = pipeline::items_from_checkpoint(&checkpoint) else {
        return Err(api_err(&OrganizerError::NotFound {
            message: format!("checkpoint for run {run_id} unreadable"),
        }));
    };
    let snap = std::sync::Arc::new(mo_runner::RunSnapshot::new(
        &run_id,
        config
            .source_trees
            .first()
            .map(String::as_str)
            .unwrap_or(""),
    ));
    *snap.skipped.lock().unwrap() = skipped;
    state.runs.drop_run(&run_id); // replace any stale registration
                                  // Re-register manually (submit drives a fresh scan; resume continues at planning)
                                  // — for M3 the resume drives planning directly here.
    let run_id_task = run_id.clone();
    let inner: SharedAppState = state.clone();
    let app_task = app.clone();
    let sink = TauriSink { app: app.clone() };
    let _ = sink;
    let result = {
        let deps = inner.deps();
        *snap.state.lock().unwrap() = RunStateLite::Planning;
        snap.emit(
            RunStateLite::Planning,
            0,
            None,
            "resuming from checkpoint",
            &TauriSink {
                app: app_task.clone(),
            },
        );
        let (operations, summary, group_previews) =
            pipeline::plan(&snap, &config, items, Vec::new(), &deps).map_err(|e| api_err(&e))?;
        deps.store
            .lock()
            .persist_preview(&run_id_task, &group_previews, &operations)
            .map_err(|e| api_err(&e))?;
        let skipped_now = snap.skipped.lock().unwrap().clone();
        let preview = RunPreview {
            run_id: run_id_task.clone(),
            state: RunState::Previewed,
            source_tree: config.source_trees.first().cloned().unwrap_or_default(),
            source_trees: config.source_trees.clone(),
            inventory_count: snap
                .items
                .lock()
                .unwrap()
                .as_ref()
                .map(|v| v.len())
                .unwrap_or(0),
            skipped: skipped_now,
            groups: group_previews,
            operations,
            summary,
        };
        deps.store
            .lock()
            .set_preview(&run_id_task, &preview)
            .map_err(|e| api_err(&e))?;
        let _ =
            deps.store
                .lock()
                .set_run_state(&run_id_task, RunState::Previewed, None, None, None);
        *snap.preview.lock().unwrap() = Some(preview);
        *snap.state.lock().unwrap() = RunStateLite::Previewed;
        let _ = deps.store.lock().delete_checkpoint(&run_id_task);
        let _ = app_task.emit(
            "run://state",
            serde_json::json!({"run_id": run_id_task, "state": "previewed"}),
        );
        Ok(serde_json::json!({ "run_id": run_id_task, "state": "planning" }))
    };
    result
}

#[tauri::command]
pub async fn undo_last(state: State<'_, SharedAppState>) -> Result<BatchRecord, serde_json::Value> {
    let state = state.inner().clone();
    run_blocking(move || undo_batch_inner(&state, None)).await
}

#[tauri::command]
pub async fn undo_batch(
    state: State<'_, SharedAppState>,
    batch_id: String,
) -> Result<BatchRecord, serde_json::Value> {
    let state = state.inner().clone();
    run_blocking(move || undo_batch_inner(&state, Some(batch_id))).await
}

fn undo_batch_inner(
    state: &SharedAppState,
    batch_id: Option<String>,
) -> Result<BatchRecord, serde_json::Value> {
    let gateway = &state.gateway;
    let clock = &state.clock;
    let guard = state
        .store
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    mo_domain::undo::undo_batch(
        batch_id.as_deref().unwrap_or(""),
        &*guard,
        gateway,
        clock,
        batch_id.is_some(),
    )
    .map_err(|e| api_err(&e))
}

#[tauri::command(async)]
pub fn list_history(
    state: State<'_, SharedAppState>,
    limit: Option<i64>,
) -> Result<HistoryList, serde_json::Value> {
    let limit = limit.unwrap_or(20);
    let batches = state
        .with_store(|s| s.list_batches(limit, 0, None))
        .map_err(|e| api_err(&e))?;
    let total = state
        .with_store(|s| s.total_batches(None))
        .map_err(|e| api_err(&e))? as usize;
    Ok(HistoryList { batches, total })
}

#[tauri::command(async)]
pub fn get_history_entry(
    state: State<'_, SharedAppState>,
    batch_id: String,
) -> Result<BatchRecord, serde_json::Value> {
    state
        .with_store(|s| s.get_batch(&batch_id))
        .map_err(|e| api_err(&e))?
        .ok_or_else(|| {
            api_err(&OrganizerError::NotFound {
                message: format!("unknown batch {batch_id}"),
            })
        })
}

#[tauri::command(async)]
pub fn list_presets(state: State<'_, SharedAppState>) -> serde_json::Value {
    let presets = state.with_store(|s| s.list_presets()).unwrap_or_default();
    serde_json::json!({
        "presets": presets.iter().map(|(name, config)| serde_json::json!({
            "name": name, "config": config,
        })).collect::<Vec<_>>(),
    })
}

#[tauri::command(async)]
pub fn save_preset(
    state: State<'_, SharedAppState>,
    name: String,
    config: RunConfig,
) -> Result<(), serde_json::Value> {
    let cfg_json = serde_json::to_string(&config).unwrap();
    state
        .with_store(|s| s.upsert_preset(&name, &cfg_json, &state.clock.now_utc_iso()))
        .map_err(|e| api_err(&e))
}

#[tauri::command(async)]
pub fn delete_preset(
    state: State<'_, SharedAppState>,
    name: String,
) -> Result<bool, serde_json::Value> {
    state
        .with_store(|s| s.delete_preset(&name))
        .map_err(|e| api_err(&e))
}

#[tauri::command]
pub async fn run_maintenance(
    state: State<'_, SharedAppState>,
    keep: Option<i64>,
) -> Result<serde_json::Value, serde_json::Value> {
    let state = state.inner().clone();
    // VACUUM can take seconds on a large history DB.
    run_blocking(move || {
        let pruned = state
            .with_store(|s| s.prune_history(keep.unwrap_or(50)))
            .map_err(|e| api_err(&e))?;
        let size = state.with_store(|s| s.vacuum()).map_err(|e| api_err(&e))?;
        Ok(serde_json::json!({ "pruned": pruned, "db_size_bytes": size }))
    })
    .await
}

/// Health composite (FR-45): broken + empty files + invalid symlinks +
/// bad extensions in one report (supersedes the {scanned, zero_byte,
/// unreadable} shape).
#[tauri::command]
pub async fn health_check(
    state: State<'_, SharedAppState>,
    roots: Vec<String>,
) -> Result<serde_json::Value, serde_json::Value> {
    let state = state.inner().clone();
    run_blocking(move || health_check_inner(state, roots)).await
}

fn health_check_inner(
    state: SharedAppState,
    roots: Vec<String>,
) -> Result<serde_json::Value, serde_json::Value> {
    ensure_allowed(&roots, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let params = mo_tools::ToolParams {
        included_directories: roots.clone(),
        minimal_file_size: 0,
        ..Default::default()
    };
    // Four full czkawka scans used to run inline, uncancellable. Registered as
    // an op so STOP (op_cancel / op_pause) reaches them; `op_id` rides the
    // response (additive field) so the UI can address it.
    let op_id = format!("health-{}", uuid::Uuid::new_v4());
    let handle = state.ops.register(&op_id, "health check");
    let stop = handle.stop.clone();
    let scans = (|| -> Result<serde_json::Value, serde_json::Value> {
        let broken = mo_tools::scan_broken_files(&params, &stop, None).map_err(|e| api_err(&e))?;
        handle.wait_if_paused();
        let empty_files =
            mo_tools::scan_empty_files(&params, &stop, None).map_err(|e| api_err(&e))?;
        handle.wait_if_paused();
        let symlinks =
            mo_tools::scan_invalid_symlinks(&params, &stop, None).map_err(|e| api_err(&e))?;
        handle.wait_if_paused();
        let bad_ext =
            mo_tools::scan_bad_extensions(&params, &stop, None).map_err(|e| api_err(&e))?;
        Ok(serde_json::json!({
            "scanned": broken.len() + empty_files.len() + symlinks.len() + bad_ext.len(),
            "broken_files": broken.iter().map(|e| e.path.clone()).collect::<Vec<_>>(),
            "zero_byte": empty_files.iter().map(|e| e.path.clone()).collect::<Vec<_>>(),
            "unreadable": broken.iter().map(|e| e.path.clone()).collect::<Vec<_>>(),
            "invalid_symlinks": symlinks.iter().map(|e| e.path.clone()).collect::<Vec<_>>(),
            "bad_extensions": bad_ext.iter().map(|e| serde_json::json!({
                "path": e.path, "size_bytes": e.size_bytes,
            })).collect::<Vec<_>>(),
            "op_id": op_id,
        }))
    })();
    state.ops.finish(&op_id);
    scans
}

/// Empty-directories preview (#1 cleanup on czkawka's engine).
#[tauri::command]
pub async fn empty_dirs_preview(
    state: State<'_, SharedAppState>,
    roots: Vec<String>,
) -> Result<serde_json::Value, serde_json::Value> {
    let state = state.inner().clone();
    run_blocking(move || empty_dirs_preview_inner(state, roots)).await
}

fn empty_dirs_preview_inner(
    state: SharedAppState,
    roots: Vec<String>,
) -> Result<serde_json::Value, serde_json::Value> {
    ensure_allowed(&roots, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let params = mo_tools::ToolParams {
        included_directories: roots,
        ..Default::default()
    };
    let op_id = format!("emptydirs-{}", uuid::Uuid::new_v4());
    let handle = state.ops.register(&op_id, "empty folder preview");
    let stop = handle.stop.clone();
    let scan = mo_tools::scan_empty_folders(&params, &stop, None);
    state.ops.finish(&op_id);
    let dirs = scan.map_err(|e| api_err(&e))?;
    Ok(serde_json::json!({
        "count": dirs.len(),
        "dirs": dirs.iter().map(|d| d.path.clone()).collect::<Vec<_>>(),
        "op_id": op_id,
    }))
}

/// JPEG thumbnail bytes (FR-40). Raw bytes over IPC (`ipc::Response` — a
/// 64 KiB thumb shipped as ~256 KiB of JSON numbers before); `size` is
/// honoured and clamped to the configured maximum.
#[tauri::command(async)]
pub async fn get_thumbnail(
    state: State<'_, SharedAppState>,
    path: String,
    size: Option<u32>,
) -> Result<tauri::ipc::Response, serde_json::Value> {
    // Decode (image crate / ffmpeg) off the main thread: a virtualized grid
    // fires many of these at once, and each used to freeze the window.
    let state = state.inner().clone();
    run_blocking(move || {
        ensure_allowed(std::slice::from_ref(&path), &state.settings.allowed_roots)
            .map_err(|e| api_err(&e))?;
        state
            .thumbnails
            .thumbnail(&path, size)
            .map(tauri::ipc::Response::new)
            .map_err(|e| api_err(&e))
    })
    .await
}

/// Validate that every path is under an allowed root (ADR-15). Used by every
/// command that touches the filesystem.
pub fn ensure_allowed(paths: &[String], allowed_roots: &[String]) -> Result<(), OrganizerError> {
    for p in paths {
        if !under_allowed_root(Path::new(p), allowed_roots) {
            return Err(OrganizerError::PathNotAllowed {
                message: format!("path outside allowed roots: {p}"),
            });
        }
    }
    Ok(())
}

/// Validate client-supplied *destination file names* — the half of a rename that
/// `ensure_allowed` cannot cover, because only the source is a full path.
///
/// `dir.join(name)` replaces `dir` outright when `name` is absolute and walks
/// out of it when `name` contains `..`, so a round-tripped preview value is
/// enough to redirect a write anywhere on the machine. Requiring exactly one
/// `Normal` component keeps every destination inside its source directory.
pub fn ensure_safe_filenames<'a>(
    names: impl IntoIterator<Item = &'a str>,
) -> Result<(), OrganizerError> {
    for n in names {
        let mut comps = Path::new(n).components();
        let single_normal =
            matches!(comps.next(), Some(std::path::Component::Normal(_))) && comps.next().is_none();
        if !single_normal {
            return Err(OrganizerError::PathNotAllowed {
                message: format!("destination name must be a single path component: {n:?}"),
            });
        }
    }
    Ok(())
}
