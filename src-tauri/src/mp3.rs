//! MP3 tag reading/editing (ID3v2) + tag-driven rename support.

use crate::commands::{api_err, ensure_allowed, AppStateInner};
use id3::TagLike;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, State};

#[derive(serde::Serialize, Clone, Debug)]
pub struct Mp3Tags {
    pub path: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub album: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub track: Option<u32>,
}

/// Parsed tag tuple: (title, artist, album, track).
pub type TagTuple = (Option<String>, Option<String>, Option<String>, Option<u32>);

/// Read tags for one file → (title, artist, album, track). Non-MP3 or
/// untagged files yield None fields.
pub fn read_tags(path: &str) -> Option<TagTuple> {
    let tag = id3::Tag::read_from_path(path).ok()?;
    Some((
        tag.title().map(String::from),
        tag.artist().map(String::from),
        tag.album().map(String::from),
        tag.track(),
    ))
}

/// List MP3s under roots with their tags.
#[tauri::command]
pub fn mp3_list(
    state: State<'_, Arc<AppStateInner>>,
    roots: Vec<String>,
) -> Result<serde_json::Value, serde_json::Value> {
    ensure_allowed(&roots, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let mut files = Vec::new();
    let mut stack: Vec<String> = roots;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for entry in rd.filter_map(|e| e.ok()) {
            let name = entry.file_name().to_string_lossy().to_string();
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                stack.push(entry.path().to_string_lossy().to_string());
            } else if name.to_lowercase().ends_with(".mp3") {
                let path = entry.path().to_string_lossy().to_string();
                let (title, artist, album, track) =
                    read_tags(&path).unwrap_or((None, None, None, None));
                files.push(Mp3Tags { path, title, artist, album, track });
            }
        }
    }
    Ok(serde_json::json!({ "count": files.len(), "files": files }))
}

/// Write tag edits for a batch of files. In-place (tag frame rewrite only —
/// the audio stream is untouched); per-file progress + cancel.
#[tauri::command]
pub fn mp3_set_tags(
    app: AppHandle,
    state: State<'_, Arc<AppStateInner>>,
    edits: Vec<serde_json::Value>,
) -> Result<serde_json::Value, serde_json::Value> {
    let sources: Vec<String> = edits
        .iter()
        .filter_map(|e| e.get("path").and_then(|v| v.as_str()).map(String::from))
        .collect();
    ensure_allowed(&sources, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let op_id = format!("mp3tags-{}", uuid::Uuid::new_v4());
    let handle = state.ops.register(&op_id, "writing tags");
    let inner: Arc<AppStateInner> = state.inner().clone();
    let app2 = app.clone();
    let op_id2 = op_id.clone();
    std::thread::spawn(move || {
        let total = edits.len() as u64;
        let mut updated = 0usize;
        let mut failed = 0usize;
        let mut errors: Vec<serde_json::Value> = Vec::new();
        let mut last_emit = std::time::Instant::now();
        for (i, e) in edits.iter().enumerate() {
            if handle.stop.load(std::sync::atomic::Ordering::Relaxed) {
                break;
            }
            handle.wait_if_paused();
            crate::progress_bridge::emit_op_progress(
                &app2, &op_id2, "writing tags", i as u64, total, &mut last_emit,
            );
            let Some(path) = e.get("path").and_then(|v| v.as_str()) else { continue };
            let mut tag = match id3::Tag::read_from_path(path) {
                Ok(t) => t,
                Err(_) => id3::Tag::new(),
            };
            if let Some(t) = e.get("title").and_then(|v| v.as_str()) {
                tag.set_title(t);
            }
            if let Some(a) = e.get("artist").and_then(|v| v.as_str()) {
                tag.set_artist(a);
            }
            if let Some(al) = e.get("album").and_then(|v| v.as_str()) {
                tag.set_album(al);
            }
            match tag.write_to_path(path, id3::Version::Id3v24) {
                Ok(()) => updated += 1,
                Err(err) => {
                    failed += 1;
                    errors.push(serde_json::json!({"path": path, "error": err.to_string()}));
                }
            }
        }
        inner.ops.finish(&op_id2);
        let _ = app2.emit(
            "op://done",
            serde_json::json!({
                "op_id": op_id2,
                "summary": { "updated": updated, "failed": failed, "errors": errors }
            }),
        );
    });
    Ok(serde_json::json!({ "op_id": op_id }))
}
