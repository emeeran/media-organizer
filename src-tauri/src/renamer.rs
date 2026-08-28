//! Filename renamer: pattern-based renaming with EXIF date/location for
//! media. Tokens: {title} {author} {edition} {date} {location} {name}.
//! Per-file tag overrides ride on the rename op; ID3 support for MP3s in
//! the mp3 module (tag edits + tag-driven rename).

use crate::commands::{
    api_err, ensure_allowed, ensure_safe_filenames, run_blocking, AppStateInner,
};
use mo_domain::gateway::{Geocoder, MetadataReader};
use mo_domain::model::OrganizerError;
use std::sync::Arc;
use tauri::{AppHandle, State};

/// One planned rename: source path + the rendered new file name (no dir).
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct RenameOp {
    pub path: String,
    pub new_name: String,
    /// Human-readable source of each token when it came from metadata.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

/// Strip characters that are hostile in filenames; collapse whitespace.
fn sanitize_component(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut last_ws = false;
    for ch in s.trim().chars() {
        let hostile = matches!(
            ch,
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' | '\n' | '\t'
        );
        if ch.is_whitespace() {
            if !last_ws {
                out.push(' ');
            }
            last_ws = true;
        } else if !hostile {
            out.push(ch);
            last_ws = false;
        }
    }
    let trimmed = out.trim().to_string();
    if trimmed.is_empty() {
        "untitled".into()
    } else {
        trimmed
    }
}

/// Render a pattern for one file. Token values, in precedence order:
/// overrides > media metadata (EXIF date, geocoded location) > original name.
#[allow(clippy::too_many_arguments)]
fn render_name(
    pattern: &str,
    file_stem: &str,
    ext: &str,
    title: Option<&str>,
    author: Option<&str>,
    edition: Option<&str>,
    date: Option<&str>,
    location: Option<&str>,
) -> String {
    let mut name = pattern.to_string();
    let sub = |name: &mut String, token: &str, val: Option<String>| {
        let v = val
            .map(|s| sanitize_component(&s))
            .unwrap_or_else(|| file_stem.to_string());
        *name = name.replace(token, &v);
    };
    sub(&mut name, "{title}", title.map(String::from));
    sub(&mut name, "{author}", author.map(String::from));
    sub(&mut name, "{edition}", edition.map(String::from));
    sub(
        &mut name,
        "{date}",
        date.map(|d| {
            d.replace([':', '-'], "-")
                .split('T')
                .next()
                .unwrap_or(d)
                .to_string()
        }),
    );
    sub(&mut name, "{location}", location.map(String::from));
    sub(&mut name, "{name}", Some(file_stem.to_string()));
    let cleaned = sanitize_component(&name);
    if cleaned.is_empty() {
        format!("{file_stem}.{ext}")
    } else {
        format!("{cleaned}.{ext}")
    }
}

fn list_files(roots: &[String], exts: Option<&[String]>) -> Vec<String> {
    let mut out = Vec::new();
    let mut stack: Vec<String> = roots.to_vec();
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
            let lower = name.to_lowercase();
            if let Some(allowed) = exts {
                let ok = allowed.iter().any(|e| {
                    lower.ends_with(&format!(".{}", e.trim_start_matches('.').to_lowercase()))
                });
                if !ok {
                    continue;
                }
            }
            out.push(entry.path().to_string_lossy().to_string());
        }
    }
    out
}

/// Metadata (EXIF date + geocoded place) for one media file, best-effort.
fn media_meta(inner: &Arc<AppStateInner>, path: &str) -> (Option<String>, Option<String>) {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    let is_media = matches!(
        ext.as_str(),
        "jpg" | "jpeg" | "png" | "heic" | "webp" | "mp4" | "mov" | "mkv" | "avi" | "m4v"
    );
    if !is_media {
        return (None, None);
    }
    let kind = if matches!(ext.as_str(), "mp4" | "mov" | "mkv" | "avi" | "m4v") {
        mo_domain::model::MediaKind::Video
    } else {
        mo_domain::model::MediaKind::Photo
    };
    let meta = inner.metadata.read(path, kind);
    let date = meta.capture_date.clone();
    let place = match (meta.geo.latitude, meta.geo.longitude) {
        (Some(lat), Some(lon)) if lat != 0.0 || lon != 0.0 => inner
            .geocoder
            .reverse_place(lat, lon)
            .map(|p| {
                [p.city, p.region, p.country]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|s| !s.is_empty()),
        _ => None,
    };
    (date, place)
}

/// Preview renames for a pattern. `tags` carries optional per-path
/// {title, author, edition} overrides (the Renamer table's edited cells).
#[tauri::command]
pub async fn rename_preview(
    state: State<'_, Arc<AppStateInner>>,
    roots: Vec<String>,
    pattern: String,
    extensions: Option<Vec<String>>,
    tags: Option<std::collections::HashMap<String, RenameTags>>,
) -> Result<serde_json::Value, serde_json::Value> {
    // Walk + per-file EXIF/ID3 reads belong off the main thread.
    let state = state.inner().clone();
    run_blocking(move || rename_preview_inner(state, roots, pattern, extensions, tags)).await
}

#[allow(clippy::too_many_arguments)]
fn rename_preview_inner(
    state: Arc<AppStateInner>,
    roots: Vec<String>,
    pattern: String,
    extensions: Option<Vec<String>>,
    tags: Option<std::collections::HashMap<String, RenameTags>>,
) -> Result<serde_json::Value, serde_json::Value> {
    ensure_allowed(&roots, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let inner: Arc<AppStateInner> = state.clone();
    let ext_filter = extensions
        .as_ref()
        .map(|v| v.iter().map(|s| s.to_lowercase()).collect::<Vec<_>>());
    let files = list_files(&roots, ext_filter.as_deref());
    let mut ops = Vec::new();
    for path in files {
        let p = std::path::Path::new(&path);
        let stem = p
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_default();
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let (t, a, e) = match tags.as_ref().and_then(|m| m.get(&path)) {
            Some(t) => (t.title.clone(), t.author.clone(), t.edition.clone()),
            None => (None, None, None),
        };
        // MP3: fall back to ID3 tags when no override was given.
        let (mut t2, mut a2) = (t.clone(), a.clone());
        if (t2.is_none() || a2.is_none()) && ext == "mp3" {
            if let Some((id_title, id_artist, _, _)) = crate::mp3::read_tags(&path) {
                t2 = t2.or(id_title);
                a2 = a2.or(id_artist);
            }
        }
        let (date, location) = media_meta(&inner, &path);
        let new_name = render_name(
            &pattern,
            &stem,
            &ext,
            t2.as_deref(),
            a2.as_deref(),
            e.as_deref(),
            date.as_deref(),
            location.as_deref(),
        );
        if new_name != format!("{stem}.{ext}") {
            let note = [date, location]
                .into_iter()
                .flatten()
                .collect::<Vec<_>>()
                .join(" · ");
            ops.push(RenameOp {
                path,
                new_name,
                note: if note.is_empty() { None } else { Some(note) },
            });
        }
    }
    Ok(serde_json::json!({ "count": ops.len(), "renames": ops }))
}

#[derive(serde::Deserialize, Clone, Debug, Default)]
pub struct RenameTags {
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub edition: Option<String>,
}

/// Apply renames (same-directory, collision-checked). Cancellable op with
/// per-file progress; no partial-batch rollback — each rename is atomic and
/// independently reversible by rerunning with the inverse pattern.
#[tauri::command]
pub fn rename_run(
    app: AppHandle,
    state: State<'_, Arc<AppStateInner>>,
    renames: Vec<RenameOp>,
) -> Result<serde_json::Value, serde_json::Value> {
    let sources: Vec<String> = renames.iter().map(|r| r.path.clone()).collect();
    ensure_allowed(&sources, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let names: Vec<&str> = renames.iter().map(|r| r.new_name.as_str()).collect();
    ensure_safe_filenames(names).map_err(|e| api_err(&e))?;
    let op_id = format!("rename-{}", uuid::Uuid::new_v4());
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
            let mut errors: Vec<serde_json::Value> = Vec::new();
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
                let src = std::path::Path::new(&r.path);
                let Some(dir) = src.parent() else { continue };
                let dest = dir.join(&r.new_name);
                if dest.exists() {
                    failed += 1;
                    errors.push(serde_json::json!({"path": r.path, "error": "destination exists"}));
                    continue;
                }
                match std::fs::rename(src, &dest) {
                    Ok(()) => renamed += 1,
                    Err(e) => {
                        failed += 1;
                        errors.push(serde_json::json!({"path": r.path, "error": e.to_string()}));
                    }
                }
            }
            serde_json::json!({ "renamed": renamed, "failed": failed, "errors": errors })
        },
    );
    Ok(serde_json::json!({ "op_id": op_id }))
}

pub fn _unused(_: OrganizerError) {}
