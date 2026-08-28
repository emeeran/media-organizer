//! Utility commands — converter (PNG→JPG), sanitize, empty-dirs cleanup,
//! schedule (FR-41 addendum scope). All destructive paths stay undoable or
//! explicitly opt-in per ADR-16.

use crate::commands::{
    api_err, ensure_allowed, ensure_safe_filenames, run_blocking, AppStateInner,
};
use mo_domain::gateway::FilesystemGateway;
use mo_domain::model::OrganizerError;
use mo_domain::utilities::sanitize_filename;
use std::sync::Arc;
use tauri::{AppHandle, State};

/// List convertible PNGs under a folder (recursive; no side effects).
#[tauri::command]
pub async fn convert_preview(
    state: State<'_, Arc<AppStateInner>>,
    source_tree: String,
) -> Result<serde_json::Value, serde_json::Value> {
    let state = state.inner().clone();
    run_blocking(move || convert_preview_inner(state, source_tree)).await
}

fn convert_preview_inner(
    state: Arc<AppStateInner>,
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
    let op_id3 = op_id2.clone();
    crate::progress_bridge::spawn_op(
        app2.clone(),
        op_id2.clone(),
        move || inner.ops.finish(&op_id3),
        move || {
            convert_all(
                &paths,
                quality,
                delete,
                &handle.stop,
                &handle,
                &app2,
                &op_id2,
                total,
            )
        },
    );
    Ok(serde_json::json!({ "op_id": op_id, "total": count }))
}

/// Remove the source only once the converted output actually decodes.
///
/// The previous guard was `dest.exists() && len > 0`, which a truncated or
/// garbage-but-nonempty JPEG satisfies — deleting the original in that case
/// destroys the only good copy and leaves a broken one. A decode failure is
/// reported as a conversion failure; a delete failure is reported but keeps the
/// counted conversion, since both files then exist and nothing is lost.
fn delete_original_after_verify(
    dest: &std::path::Path,
    src: &std::path::Path,
) -> Result<Option<String>, String> {
    image::open(dest).map_err(|e| format!("output failed to decode, original kept: {e}"))?;
    match std::fs::remove_file(src) {
        Ok(()) => Ok(None),
        Err(e) => Ok(Some(format!(
            "converted, but the original could not be deleted: {e}"
        ))),
    }
}

#[allow(clippy::too_many_arguments)]
fn convert_all(
    paths: &[String],
    quality: u8,
    delete: bool,
    stop: &std::sync::atomic::AtomicBool,
    handle: &std::sync::Arc<crate::progress_bridge::OpHandle>,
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
        handle.wait_if_paused();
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
        let mut delete_warning = None;
        if delete {
            match delete_original_after_verify(&dest, p) {
                Err(e) => {
                    failed += 1;
                    results.push(serde_json::json!({"source": path, "error": e}));
                    continue;
                }
                Ok(Some(w)) => delete_warning = Some(w),
                Ok(None) => {}
            }
        }
        converted += 1;
        results.push(serde_json::json!({
            "source": path,
            "jpg": dest.to_string_lossy().to_string(),
            "warning": delete_warning,
        }));
    }
    serde_json::json!({ "converted": converted, "failed": failed, "results": results })
}

/// Conversion modes for `convert_generic` (FR-41 addendum: converter suite).
/// - `png-to-jpg` / `jpg-to-png`: pure `image`-crate round-trips.
/// - `heic-to-jpg`: HEIF/HEIC needs a codec the `image` crate lacks —
///   shell out to ffmpeg (bundle dependency, same as video thumbnails).
#[derive(serde::Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ConvertMode {
    PngToJpg,
    JpgToPng,
    HeicToJpg,
}

impl ConvertMode {
    fn source_ext(&self) -> &'static str {
        match self {
            ConvertMode::PngToJpg => "png",
            ConvertMode::JpgToPng => "jpg",
            ConvertMode::HeicToJpg => "heic",
        }
    }
    fn dest_ext(&self) -> &'static str {
        match self {
            ConvertMode::PngToJpg | ConvertMode::HeicToJpg => "jpg",
            ConvertMode::JpgToPng => "png",
        }
    }
}

/// Preview convertible sources for a mode under a folder (recursive; no side
/// effects). `jpg` matches `.jpg`/`.jpeg` for the reverse direction.
#[tauri::command]
pub async fn convert_generic_preview(
    state: State<'_, Arc<AppStateInner>>,
    source_tree: String,
    mode: ConvertMode,
) -> Result<serde_json::Value, serde_json::Value> {
    let state = state.inner().clone();
    run_blocking(move || convert_generic_preview_inner(state, source_tree, mode)).await
}

fn convert_generic_preview_inner(
    state: Arc<AppStateInner>,
    source_tree: String,
    mode: ConvertMode,
) -> Result<serde_json::Value, serde_json::Value> {
    ensure_allowed(
        std::slice::from_ref(&source_tree),
        &state.settings.allowed_roots,
    )
    .map_err(|e| api_err(&e))?;
    let src_ext = mode.source_ext();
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
            } else {
                let lower = name.to_lowercase();
                let matches = if src_ext == "jpg" {
                    lower.ends_with(".jpg") || lower.ends_with(".jpeg")
                } else {
                    lower.ends_with(&format!(".{src_ext}"))
                };
                if matches {
                    paths.push(entry.path().to_string_lossy().to_string());
                }
            }
        }
    }
    Ok(serde_json::json!({ "count": paths.len(), "paths": paths }))
}

/// Convert one HEIC to JPG via ffmpeg. Returns the written bytes count.
fn heic_to_jpg_ffmpeg(
    src: &std::path::Path,
    dest: &std::path::Path,
    quality: u8,
) -> Result<u64, String> {
    // ffmpeg maps its `-q:v` (2–31, lower is better) from jpeg quality
    // (1–100, higher is better) approximately as q = 31 - q100 * 29 / 99.
    let q = (2.0 + (100.0 - quality as f32) * 29.0 / 99.0)
        .round()
        .clamp(2.0, 31.0) as i32;
    let out = std::process::Command::new("ffmpeg")
        .arg("-y")
        .arg("-loglevel")
        .arg("error")
        .arg("-i")
        .arg(src)
        .arg("-q:v")
        .arg(q.to_string())
        .arg("-f")
        .arg("image2")
        .arg(dest)
        .output()
        .map_err(|e| format!("ffmpeg spawn failed: {e}"))?;
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("ffmpeg failed: {}", stderr.trim()));
    }
    Ok(std::fs::metadata(dest).map(|m| m.len()).unwrap_or(0))
}

/// Generic batch converter (FR-41 addendum): png→jpg, jpg→png, heic→jpg.
/// Same op scaffolding as `convert_run` (progress + cancel + op://done).
#[tauri::command]
pub fn convert_generic_run(
    app: AppHandle,
    state: State<'_, Arc<AppStateInner>>,
    paths: Vec<String>,
    mode: ConvertMode,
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
    let op_id3 = op_id2.clone();
    crate::progress_bridge::spawn_op(
        app2.clone(),
        op_id2.clone(),
        move || inner.ops.finish(&op_id3),
        move || {
            let mut converted = 0usize;
            let mut failed = 0usize;
            let mut results = Vec::new();
            let mut last_emit = std::time::Instant::now();
            let dest_ext = mode.dest_ext();
            for (i, path) in paths.iter().enumerate() {
                if handle.stop.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                handle.wait_if_paused();
                crate::progress_bridge::emit_op_progress(
                    &app2,
                    &op_id2,
                    "converting",
                    i as u64,
                    total,
                    &mut last_emit,
                );
                let p = std::path::Path::new(path);
                let stem = p
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_string())
                    .unwrap_or_default();
                let dest = p
                    .parent()
                    .unwrap_or(std::path::Path::new(""))
                    .join(format!("{stem}.{dest_ext}"));
                if dest.exists() {
                    failed += 1;
                    results
                        .push(serde_json::json!({"source": path, "error": "destination exists"}));
                    continue;
                }
                let conv: Result<(), String> = match mode {
                    ConvertMode::HeicToJpg => heic_to_jpg_ffmpeg(p, &dest, quality).map(|_| ()),
                    ConvertMode::PngToJpg => image::open(p)
                        .map_err(|e| e.to_string())
                        .and_then(|img| {
                            let mut buf = Vec::new();
                            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(
                                &mut buf, quality,
                            );
                            img.write_with_encoder(enc)
                                .map_err(|e| e.to_string())
                                .map(|_| buf)
                        })
                        .and_then(|buf| std::fs::write(&dest, buf).map_err(|e| e.to_string())),
                    ConvertMode::JpgToPng => image::open(p)
                        .map_err(|e| e.to_string())
                        .and_then(|img| {
                            let mut buf = Vec::new();
                            img.write_to(
                                &mut std::io::Cursor::new(&mut buf),
                                image::ImageFormat::Png,
                            )
                            .map_err(|e| e.to_string())
                            .map(|_| buf)
                        })
                        .and_then(|buf| std::fs::write(&dest, buf).map_err(|e| e.to_string())),
                };
                match conv {
                    Err(e) => {
                        failed += 1;
                        results.push(serde_json::json!({"source": path, "error": e}));
                    }
                    Ok(()) => {
                        let mut delete_warning = None;
                        if delete {
                            match delete_original_after_verify(&dest, p) {
                                Err(e) => {
                                    failed += 1;
                                    results.push(serde_json::json!({"source": path, "error": e}));
                                    continue;
                                }
                                Ok(Some(w)) => delete_warning = Some(w),
                                Ok(None) => {}
                            }
                        }
                        converted += 1;
                        results.push(serde_json::json!({
                            "source": path,
                            "jpg": dest.to_string_lossy().to_string(),
                            "warning": delete_warning,
                        }));
                    }
                }
            }
            serde_json::json!({ "converted": converted, "failed": failed, "results": results })
        },
    );
    Ok(serde_json::json!({ "op_id": op_id }))
}

/// Preview renames per a sanitize style (#11).
#[tauri::command]
pub async fn sanitize_preview(
    state: State<'_, Arc<AppStateInner>>,
    roots: Vec<String>,
    style: String,
) -> Result<serde_json::Value, serde_json::Value> {
    let state = state.inner().clone();
    run_blocking(move || sanitize_preview_inner(state, roots, style)).await
}

fn sanitize_preview_inner(
    state: Arc<AppStateInner>,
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
    let names: Vec<&str> = renames
        .iter()
        .filter_map(|r| r.get("new_name").and_then(|v| v.as_str()))
        .collect();
    ensure_safe_filenames(names).map_err(|e| api_err(&e))?;
    let count = renames.len();
    let op_id = format!("sanitize-{}", uuid::Uuid::new_v4());
    let handle = state.ops.register(&op_id, "renaming");
    let inner: Arc<AppStateInner> = state.inner().clone();
    let app2 = app.clone();
    let op_id2 = op_id.clone();
    let op_id3 = op_id2.clone();
    crate::progress_bridge::spawn_op(
        app2.clone(),
        op_id2.clone(),
        move || inner.ops.finish(&op_id3),
        move || {
            let total = renames.len() as u64;
            let mut renamed = 0usize;
            let mut failed = 0usize;
            let mut last_emit = std::time::Instant::now();
            for (i, r) in renames.iter().enumerate() {
                if handle.stop.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                handle.wait_if_paused();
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
            serde_json::json!({"renamed": renamed, "failed": failed})
        },
    );
    Ok(serde_json::json!({ "op_id": op_id, "total": count }))
}

/// Remove empty directories (leaves-with-first ordering so nested empties go).
/// Runs as a cancellable op with per-dir `op://progress` (re-checks emptiness
/// at delete time — a directory that gained a file since preview is skipped).
#[tauri::command]
pub fn empty_dirs_run(
    app: AppHandle,
    state: State<'_, Arc<AppStateInner>>,
    dirs: Vec<String>,
) -> Result<serde_json::Value, serde_json::Value> {
    ensure_allowed(&dirs, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let op_id = format!("empty-dirs-{}", uuid::Uuid::new_v4());
    let handle = state.ops.register(&op_id, "removing empty dirs");
    let inner: Arc<AppStateInner> = state.inner().clone();
    let inner2 = inner.clone();
    let app2 = app.clone();
    let op_id2 = op_id.clone();
    let op_id3 = op_id2.clone();
    crate::progress_bridge::spawn_op(
        app2.clone(),
        op_id2.clone(),
        move || inner2.ops.finish(&op_id3),
        move || {
            let mut removed = 0usize;
            // Longest-path first so children vanish before parents.
            let mut sorted = dirs;
            sorted.sort_by_key(|d| std::cmp::Reverse(d.len()));
            let total = sorted.len() as u64;
            let mut last_emit = std::time::Instant::now();
            for (i, d) in sorted.into_iter().enumerate() {
                if handle.stop.load(std::sync::atomic::Ordering::Relaxed) {
                    break;
                }
                handle.wait_if_paused();
                crate::progress_bridge::emit_op_progress(
                    &app2,
                    &op_id2,
                    "removing empty dirs",
                    i as u64,
                    total,
                    &mut last_emit,
                );
                let is_empty = |p: &str| {
                    std::fs::read_dir(p)
                        .map(|mut rd| rd.next().is_none())
                        .unwrap_or(false)
                };
                if inner.gateway.exists(&d) && is_empty(&d) && std::fs::remove_dir(&d).is_ok() {
                    removed += 1;
                }
            }
            serde_json::json!({"removed": removed})
        },
    );
    Ok(serde_json::json!({ "op_id": op_id }))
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
    let op_id3 = op_id2.clone();
    crate::progress_bridge::spawn_op(
        app2.clone(),
        op_id2.clone(),
        move || inner.ops.finish(&op_id3),
        move || {
            let params = mo_tools::ToolParams {
                included_directories: roots,
                ..Default::default()
            };
            // Live per-file progress (total unknown until the walk finishes —
            // the status bar renders count-only when total is 0). Doubles as the
            // pause gate: the scan loop calls this per file, so it blocks here
            // while paused.
            let last_emit = std::sync::Mutex::new(std::time::Instant::now());
            let pause_flag = handle.pause.clone();
            let stop_flag = handle.stop.clone();
            let app3 = app2.clone();
            let op_id3 = op_id2.clone();
            let progress_cb = move |done: u64, total: u64| {
                while pause_flag.load(std::sync::atomic::Ordering::Relaxed)
                    && !stop_flag.load(std::sync::atomic::Ordering::Relaxed)
                {
                    std::thread::sleep(std::time::Duration::from_millis(120));
                }
                let mut le = match last_emit.lock() {
                    Ok(g) => g,
                    Err(p) => p.into_inner(),
                };
                crate::progress_bridge::emit_op_progress(
                    &app3,
                    &op_id3,
                    "stripping EXIF",
                    done,
                    total,
                    &mut le,
                );
            };
            let written = mo_tools::files_scans::exif_remover_non_destructive(
                &params,
                std::path::Path::new(&output_dir),
                &handle.stop,
                Some(&progress_cb),
            );
            match written {
                Ok(r) => serde_json::json!({
                    "written": r.written.len(),
                    "paths": r.written,
                    "skipped": r.skipped,
                    "note": "originals untouched",
                }),
                Err(e) => serde_json::json!({"error": e.to_string()}),
            }
        },
    );
    Ok(serde_json::json!({ "op_id": op_id }))
}

/// Pause or resume a registered operation (op:// or tool ticket id).
#[tauri::command(async)]
pub fn op_pause(
    state: State<'_, Arc<AppStateInner>>,
    op_id: String,
    paused: bool,
) -> Result<Option<bool>, serde_json::Value> {
    Ok(state.ops.set_paused(&op_id, paused))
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

#[tauri::command(async)]
pub fn get_schedule(
    state: State<'_, Arc<AppStateInner>>,
) -> Result<ScheduleConfig, serde_json::Value> {
    let v = state
        .with_store(|s| s.get_app_state(SCHEDULE_KEY))
        .map_err(|e| api_err(&e))?;
    Ok(v.and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

#[tauri::command(async)]
pub fn put_schedule(
    state: State<'_, Arc<AppStateInner>>,
    config: ScheduleConfig,
) -> Result<ScheduleConfig, serde_json::Value> {
    // Serialize OUTSIDE the store closure: a panic inside `with_store` would
    // poison the store mutex and brick every history/preset/undo command.
    let payload = serde_json::to_value(&config).map_err(|e| {
        api_err(&OrganizerError::ValidationFailed {
            message: format!("invalid schedule config: {e}"),
            details: serde_json::Value::Null,
        })
    })?;
    state
        .with_store(|s| s.set_app_state(SCHEDULE_KEY, &payload))
        .map_err(|e: OrganizerError| api_err(&e))?;
    Ok(config)
}

/// Cancel a running background operation (convert / sanitize / exif).
#[tauri::command(async)]
pub fn op_cancel(state: State<'_, Arc<AppStateInner>>, op_id: String) -> bool {
    state.ops.cancel(&op_id)
}
