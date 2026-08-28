//! MP3 tag reading/editing (ID3v2) + tag-driven rename support.

use crate::commands::{api_err, ensure_allowed, run_blocking, AppStateInner};
use id3::TagLike;
use std::sync::Arc;
use tauri::{AppHandle, State};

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
pub async fn mp3_list(
    state: State<'_, Arc<AppStateInner>>,
    roots: Vec<String>,
) -> Result<serde_json::Value, serde_json::Value> {
    // Walk + per-file ID3 reads belong off the main thread.
    let state = state.inner().clone();
    run_blocking(move || mp3_list_inner(state, roots)).await
}

fn mp3_list_inner(
    state: Arc<AppStateInner>,
    roots: Vec<String>,
) -> Result<serde_json::Value, serde_json::Value> {
    ensure_allowed(&roots, &state.settings.allowed_roots).map_err(|e| api_err(&e))?;
    let mut files = Vec::new();
    let mut stack: Vec<String> = roots;
    while let Some(dir) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in rd.filter_map(|e| e.ok()) {
            let name = entry.file_name().to_string_lossy().to_string();
            if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                stack.push(entry.path().to_string_lossy().to_string());
            } else if name.to_lowercase().ends_with(".mp3") {
                let path = entry.path().to_string_lossy().to_string();
                let (title, artist, album, track) =
                    read_tags(&path).unwrap_or((None, None, None, None));
                files.push(Mp3Tags {
                    path,
                    title,
                    artist,
                    album,
                    track,
                });
            }
        }
    }
    Ok(serde_json::json!({ "count": files.len(), "files": files }))
}

/// Apply one edit to one file: extension guard, tag merge, atomic replace.
/// Errors are per-file (reported in the summary), never fatal to the batch.
fn apply_edit(path: &str, e: &serde_json::Value) -> Result<(), String> {
    // Defence in depth: the grid only lists .mp3, but a mislabeled path must
    // not get an ID3v2 header prepended — that corrupts it irreversibly.
    if !path.to_lowercase().ends_with(".mp3") {
        return Err("not an .mp3 file".into());
    }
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
    write_tags_atomically(path, &tag)
}

/// Write `tag` to `path` via a same-directory temp file + rename, so a crash
/// mid-write cannot corrupt the original (an in-place ID3 rewrite used to
/// leave a truncated file behind).
fn write_tags_atomically(path: &str, tag: &id3::Tag) -> Result<(), String> {
    let p = std::path::Path::new(path);
    let dir = p.parent().unwrap_or_else(|| std::path::Path::new("."));
    let file_name = p
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "tags".into());
    let tmp = dir.join(format!(".{file_name}.{}.tmp", uuid::Uuid::new_v4()));
    let run = || -> Result<(), String> {
        std::fs::copy(p, &tmp).map_err(|e| format!("stage copy failed: {e}"))?;
        tag.write_to_path(&tmp, id3::Version::Id3v24)
            .map_err(|e| format!("tag write failed: {e}"))?;
        std::fs::rename(&tmp, p).map_err(|e| format!("replace failed: {e}"))?;
        Ok(())
    };
    let result = run();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp); // never leave staged junk behind
    }
    result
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
    let op_id3 = op_id2.clone();
    crate::progress_bridge::spawn_op(
        app2.clone(),
        op_id2.clone(),
        move || inner.ops.finish(&op_id3),
        move || {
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
                    &app2,
                    &op_id2,
                    "writing tags",
                    i as u64,
                    total,
                    &mut last_emit,
                );
                let Some(path) = e.get("path").and_then(|v| v.as_str()) else {
                    continue;
                };
                match apply_edit(path, e) {
                    Ok(()) => updated += 1,
                    Err(err) => {
                        failed += 1;
                        errors.push(serde_json::json!({"path": path, "error": err}));
                    }
                }
            }
            serde_json::json!({ "updated": updated, "failed": failed, "errors": errors })
        },
    );
    Ok(serde_json::json!({ "op_id": op_id }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_non_mp3_without_touching_the_file() {
        let dir = std::env::temp_dir().join(format!("mo-mp3-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let txt = dir.join("song.txt");
        std::fs::write(&txt, b"plain text").unwrap();
        let err =
            apply_edit(txt.to_str().unwrap(), &serde_json::json!({"title": "x"})).unwrap_err();
        assert!(err.contains("not an .mp3"), "{err}");
        assert_eq!(std::fs::read(&txt).unwrap(), b"plain text");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn atomic_write_replaces_the_file_and_leaves_no_temp_junk() {
        let dir = std::env::temp_dir().join(format!("mo-mp3-ok-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mp3 = dir.join("song.mp3");
        // Minimal but real MPEG audio frame header (0xFFFB…) + padding.
        let mut audio = vec![0xFFu8, 0xFB, 0x90, 0x00];
        audio.extend(std::iter::repeat_n(0u8, 4096));
        std::fs::write(&mp3, &audio).unwrap();

        apply_edit(mp3.to_str().unwrap(), &serde_json::json!({"title": "t"})).unwrap();

        let after = std::fs::read(&mp3).unwrap();
        assert!(
            after.starts_with(b"ID3"),
            "tag written: {:02X?}",
            &after[..4]
        );
        assert!(after.ends_with(&audio), "audio stream preserved");
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| e.file_name().to_string_lossy().contains(".tmp"))
            .collect();
        assert!(leftovers.is_empty(), "no temp files left: {leftovers:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
