//! Utility commands — converter (PNG→JPG), sanitize, empty-dirs cleanup,
//! schedule (FR-41 addendum scope). All destructive paths stay undoable or
//! explicitly opt-in per ADR-16.

use crate::commands::{api_err, ensure_allowed, AppStateInner};
use mo_domain::gateway::FilesystemGateway;
use mo_domain::model::OrganizerError;
use mo_domain::utilities::sanitize_filename;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

/// List convertible PNGs under a folder (recursive; no side effects).
#[tauri::command]
pub fn convert_preview(
    state: State<'_, Arc<AppStateInner>>,
    source_tree: String,
) -> Result<serde_json::Value, serde_json::Value> {
    ensure_allowed(
        std::slice::from_ref(&source_tree),
        &state.settings.allowed_roots,
    )
    .map_err(|e| api_err(&e))?;
    let mut paths = Vec::new();
    let mut stack = vec![source_tree];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.filter_map(|e| e.ok()) {
            let name = entry.file_name().to_string_lossy().to_string();
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                stack.push(entry.path().to_string_lossy().to_string());
            } else if name.to_lowercase().ends_with(".png") {
                paths.push(entry.path().to_string_lossy().to_string());
            }
        }
    }
    Ok(serde_json::json!({ "count": paths.len(), "paths": paths }))
}

/// Convert PNGs to JPGs. Deletes originals ONLY when `delete_originals` is
/// explicitly true (the legacy UI contract); otherwise siblings coexist.
/// Runs on a background thread: emits `op://progress` per file and can be
/// cancelled via `op_cancel` (already-converted files stay converted).
#[tauri::command]
pub fn convert_run(
    app: AppHandle,
    state: State<'_, Arc<AppStateInner>>,
    paths: Vec<String>,
    quality: Option<u8>,
    delete_originals: Option<bool>,
) -> Result<serde_json::Value, serde_json::Value> {
    ensure_allowed(&paths, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let quality = quality.unwrap_or(90).clamp(1, 100);
    let delete = delete_originals.unwrap_or(false);
    let op_id = format!("convert-{}", uuid::Uuid::new_v4());
    let handle = state.ops.register(&op_id, "converting");
    let inner: Arc<AppStateInner> = state.inner().clone();
    let app2 = app.clone();
    let op_id2 = op_id.clone();
    let total = paths.len() as u64;
    let count = paths.len();
    std::thread::spawn(move || {
        let result = convert_all(&paths, quality, delete, &handle.stop, &app2, &op_id2, total);
        inner.ops.finish(&op_id2);
        let _ = app2.emit(
            "op://done",
            serde_json::json!({"op_id": op_id2, "summary": result}),
        );
    });
    Ok(serde_json::json!({ "op_id": op_id, "total": count }))
}

fn convert_all(
    paths: &[String],
    quality: u8,
    delete: bool,
    stop: &std::sync::atomic::AtomicBool,
    app: &AppHandle,
    op_id: &str,
    total: u64,
) -> serde_json::Value {
    let mut converted = 0usize;
    let mut failed = 0usize;
    let mut results = Vec::new();
    let mut last_emit = std::time::Instant::now();
    for (i, path) in paths.iter().enumerate() {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            break;
        }
        crate::progress_bridge::emit_op_progress(
            app,
            op_id,
            "converting",
            i as u64,
            total,
            &mut last_emit,
        );
        let path = path.clone();
        let p = std::path::Path::new(&path);
        let img = match image::open(p) {
            Ok(i) => i,
            Err(e) => {
                failed += 1;
                results.push(serde_json::json!({"source": path, "error": e.to_string()}));
                continue;
            }
        };
        // Sibling .jpg (collision-safe: skip if exists).
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let dest = p
            .parent()
            .unwrap_or(std::path::Path::new(""))
            .join(format!("{stem}.jpg"));
        if dest.exists() {
            failed += 1;
            results.push(serde_json::json!({
                "source": path, "error": "destination exists",
            }));
            continue;
        }
        let mut buf = Vec::new();
        let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, quality);
        if img.write_with_encoder(enc).is_err() {
            failed += 1;
            results.push(serde_json::json!({"source": path, "error": "encode failed"}));
            continue;
        }
        if std::fs::write(&dest, buf).is_err() {
            failed += 1;
            results.push(serde_json::json!({"source": path, "error": "write failed"}));
            continue;
        }
        // Verify-then-delete ordering preserved from the Python adapter.
        if delete
            && dest.exists()
            && std::fs::metadata(&dest)
                .map(|m| m.len() > 0)
                .unwrap_or(false)
        {
            let _ = std::fs::remove_file(p);
        }
        converted += 1;
        results.push(serde_json::json!({
            "source": path, "jpg": dest.to_string_lossy().to_string(),
        }));
    }
    serde_json::json!({ "converted": converted, "failed": failed, "results": results })
}

/// Preview renames per a sanitize style (#11).
#[tauri::command]
pub fn sanitize_preview(
    state: State<'_, Arc<AppStateInner>>,
    roots: Vec<String>,
    style: String,
) -> Result<serde_json::Value, serde_json::Value> {
    ensure_allowed(&roots, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let mut renames = Vec::new();
    let mut stack = roots;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.filter_map(|e| e.ok()) {
            let name = entry.file_name().to_string_lossy().to_string();
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                stack.push(entry.path().to_string_lossy().to_string());
                continue;
            }
            if let Ok(new_name) = sanitize_filename(&name, &style) {
                if new_name != name {
                    renames.push(serde_json::json!({
                        "path": entry.path().to_string_lossy().to_string(),
                        "new_name": new_name,
                    }));
                }
            }
        }
    }
    Ok(serde_json::json!({ "count": renames.len(), "renames": renames }))
}

/// Apply renames (#11). Each is a plain fs::rename (same-directory) — recorded
/// in the returned list; the Python version kept these outside the batch
/// pipeline and we preserve that contract (in-place renames are trivially
/// reversible by re-running with the inverse style).
#[tauri::command]
pub fn sanitize_run(
    app: AppHandle,
    state: State<'_, Arc<AppStateInner>>,
    renames: Vec<serde_json::Value>,
) -> Result<serde_json::Value, serde_json::Value> {
    let sources: Vec<String> = renames
        .iter()
        .filter_map(|r| r.get("path").and_then(|v| v.as_str()).map(String::from))
        .collect();
    ensure_allowed(&sources, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let count = renames.len();
    let op_id = format!("sanitize-{}", uuid::Uuid::new_v4());
    let handle = state.ops.register(&op_id, "renaming");
    let inner: Arc<AppStateInner> = state.inner().clone();
    let app2 = app.clone();
    let op_id2 = op_id.clone();
    std::thread::spawn(move || {
        let total = renames.len() as u64;
        let mut renamed = 0usize;
        let mut failed = 0usize;
        let mut last_emit = std::time::Instant::now();
        for (i, r) in renames.iter().enumerate() {
            if handle.stop.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            crate::progress_bridge::emit_op_progress(
                &app2,
                &op_id2,
                "renaming",
                i as u64,
                total,
                &mut last_emit,
            );
            let (Some(path), Some(new_name)) = (
                r.get("path").and_then(|v| v.as_str()),
                r.get("new_name").and_then(|v| v.as_str()),
            ) else {
                failed += 1;
                continue;
            };
            let p = std::path::Path::new(path);
            let dest = p
                .parent()
                .unwrap_or(std::path::Path::new(""))
                .join(new_name);
            if dest.exists() {
                failed += 1;
                continue;
            }
            match std::fs::rename(p, &dest) {
                Ok(()) => renamed += 1,
                Err(_) => failed += 1,
            }
        }
        inner.ops.finish(&op_id2);
        let _ = app2.emit(
            "op://done",
            serde_json::json!({"op_id": op_id2, "summary": {"renamed": renamed, "failed": failed}}),
        );
    });
    Ok(serde_json::json!({ "op_id": op_id, "total": count }))
}

/// Remove empty directories (leaves-with-first ordering so nested empties go).
#[tauri::command]
pub fn empty_dirs_run(
    state: State<'_, Arc<AppStateInner>>,
    dirs: Vec<String>,
) -> Result<serde_json::Value, serde_json::Value> {
    ensure_allowed(&dirs, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let mut removed = 0usize;
    // Longest-path first so children vanish before parents.
    let mut sorted = dirs;
    sorted.sort_by_key(|d| std::cmp::Reverse(d.len()));
    for d in sorted {
        let is_empty = |p: &str| {
            std::fs::read_dir(p)
                .map(|mut rd| rd.next().is_none())
                .unwrap_or(false)
        };
        if state.gateway.exists(&d) && is_empty(&d) && std::fs::remove_dir(&d).is_ok() {
            removed += 1;
        }
    }
    Ok(serde_json::json!({ "removed": removed }))
}

/// Non-destructive EXIF strip into an output folder (FR-52).
#[tauri::command]
pub fn exif_remove(
    app: AppHandle,
    state: State<'_, Arc<AppStateInner>>,
    roots: Vec<String>,
    output_dir: String,
) -> Result<serde_json::Value, serde_json::Value> {
    let mut paths = roots.clone();
    paths.push(output_dir.clone());
    ensure_allowed(&paths, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let op_id = format!("exif-{}", uuid::Uuid::new_v4());
    let handle = state.ops.register(&op_id, "stripping EXIF");
    let inner: Arc<AppStateInner> = state.inner().clone();
    let app2 = app.clone();
    let op_id2 = op_id.clone();
    std::thread::spawn(move || {
        let params = mo_tools::ToolParams {
            included_directories: roots,
            ..Default::default()
        };
        let written = mo_tools::files_scans::exif_remover_non_destructive(
            &params,
            std::path::Path::new(&output_dir),
            &handle.stop,
        );
        inner.ops.finish(&op_id2);
        let _ = app2.emit(
            "op://done",
            serde_json::json!({
                "op_id": op_id2,
                "summary": match written {
                    Ok(w) => serde_json::json!({"written": w.len(), "paths": w, "note": "originals untouched"}),
                    Err(e) => serde_json::json!({"error": e.to_string()}),
                }
            }),
        );
    });
    Ok(serde_json::json!({ "op_id": op_id }))
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct ScheduleConfig {
    pub enabled: bool,
    pub interval_minutes: u32,
    pub preset_name: String,
}

impl Default for ScheduleConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            interval_minutes: 1440,
            preset_name: String::new(),
        }
    }
}

const SCHEDULE_KEY: &str = "schedule";

#[tauri::command]
pub fn get_schedule(
    state: State<'_, Arc<AppStateInner>>,
) -> Result<ScheduleConfig, serde_json::Value> {
    let v = state
        .with_store(|s| s.get_app_state(SCHEDULE_KEY))
        .map_err(|e| api_err(&e))?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

#[tauri::command]
pub fn put_schedule(
    state: State<'_, Arc<AppStateInner>>,
    config: ScheduleConfig,
) -> Result<ScheduleConfig, serde_json::Value> {
    state
        .with_store(|s| s.set_app_state(SCHEDULE_KEY, &serde_json::to_value(&config).unwrap()))
        .map_err(|e: OrganizerError| api_err(&e))?;
    Ok(config)
}

/// Cancel a running background operation (convert / sanitize / exif).
#[tauri::command]
pub fn op_cancel(state: State<'_, Arc<AppStateInner>>, op_id: String) -> bool {
    state.ops.cancel(&op_id)
}
