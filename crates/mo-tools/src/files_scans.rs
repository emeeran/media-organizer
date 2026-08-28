//! SimilarVideos + clean/health tool wrappers (FR-44/45/50/51).
//! All results convert to FlatEntry / DuplicateGroup — czkawka types never leak.

use crate::params::{cancelled_err, epoch_to_iso, to_pathbufs, FlatEntry, ToolParams, ToolResults};
use crossbeam_channel::Sender;
use czkawka_core::common::model::{CheckingMethod, FileEntry as CzFileEntry};
use czkawka_core::common::progress_data::ProgressData;
use czkawka_core::common::tool_data::CommonData;
use czkawka_core::common::traits::Search;
use czkawka_core::tools::bad_extensions::{BadExtensions, BadExtensionsParameters};
use czkawka_core::tools::bad_names::{BadNames, BadNamesParameters, NameIssues};
use czkawka_core::tools::big_file::{BigFile, BigFileParameters, SearchMode};
use czkawka_core::tools::broken_files::{BrokenFiles, BrokenFilesParameters, CheckedTypes};
use czkawka_core::tools::empty_files::{EmptyFiles, EmptyFilesParameters};
use czkawka_core::tools::empty_folder::EmptyFolder;
use czkawka_core::tools::invalid_symlinks::InvalidSymlinks;
use czkawka_core::tools::same_music::{MusicSimilarity, SameMusic, SameMusicParameters};
use czkawka_core::tools::similar_videos::{
    SimilarVideos, SimilarVideosParameters, DEFAULT_AUDIO_LENGTH_RATIO,
    DEFAULT_AUDIO_MAXIMUM_DIFFERENCE, DEFAULT_AUDIO_MIN_DURATION_SECONDS,
    DEFAULT_AUDIO_SIMILARITY_PERCENT, DEFAULT_CROP_DETECT, DEFAULT_DURATION_TOLERANCE_PCT,
    DEFAULT_MIN_MATCHING_WINDOWS, DEFAULT_SUBCLIP_MIN_MATCH, DEFAULT_WINDOW_COUNT,
};
use czkawka_core::tools::temporary::{Temporary, TemporaryParameters};
use mo_domain::item::{DuplicateGroup, Item};
use mo_domain::model::{MediaKind, OrganizerError};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

macro_rules! configure_common {
    ($tool:expr, $params:expr) => {
        $tool.set_included_paths(to_pathbufs(&$params.included_directories));
        if !$params.excluded_directories.is_empty() {
            $tool.set_excluded_paths(to_pathbufs(&$params.excluded_directories));
        }
        if !$params.reference_directories.is_empty() {
            $tool.set_reference_paths(to_pathbufs(&$params.reference_directories));
            $tool.set_use_reference_folders(true);
        }
        $tool.set_minimal_file_size($params.minimal_file_size.max(1));
        $tool.set_recursive_search(true);
    };
}

fn stopped(stop_flag: &Arc<AtomicBool>) -> bool {
    stop_flag.load(Ordering::Relaxed)
}

// ---- SimilarVideos (FR-44) ------------------------------------------------ //

/// Similar videos via czkawka 12's pure-Rust engine (visual windows + optional
/// audio chromaprint). Defaults follow czkawka's own GUI defaults.
pub fn scan_similar_videos(
    params: &ToolParams,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&Sender<ProgressData>>,
) -> Result<ToolResults, OrganizerError> {
    let vid_params = SimilarVideosParameters::new(
        10,    // tolerance (0..=20)
        false, // don't exclude same-size
        false, // don't exclude same-resolution
        15,    // skip_forward_amount
        10,    // vid hash duration s (2..=60)
        DEFAULT_CROP_DETECT,
        DEFAULT_WINDOW_COUNT,
        DEFAULT_DURATION_TOLERANCE_PCT,
        DEFAULT_MIN_MATCHING_WINDOWS,
        DEFAULT_SUBCLIP_MIN_MATCH,
        false, // no thumbnails during scan
        0,
        false,
        2,
        false, // audio content check off by default (slow) — M7 exposes it
        DEFAULT_AUDIO_SIMILARITY_PERCENT,
        DEFAULT_AUDIO_MAXIMUM_DIFFERENCE,
        DEFAULT_AUDIO_LENGTH_RATIO,
        DEFAULT_AUDIO_MIN_DURATION_SECONDS,
    );
    let mut tool = SimilarVideos::new(vid_params);
    configure_common!(tool, params);
    tool.set_use_cache(true);

    tool.search(stop_flag, progress);
    if stopped(stop_flag) {
        return Err(cancelled_err());
    }

    let mut groups: Vec<DuplicateGroup> = Vec::new();
    for (gi, vec) in tool.get_similar_videos().iter().enumerate() {
        if vec.len() < 2 {
            continue;
        }
        let mut members: Vec<Item> = vec
            .iter()
            .filter(|e| e.error.is_empty())
            .map(|e| Item {
                path: e.path.to_string_lossy().to_string(),
                media_kind: MediaKind::Video,
                size_bytes: e.size,
                capture_date: None,
                mtime: Some(epoch_to_iso(e.modified_date)),
                ..Item::default()
            })
            .collect();
        if members.len() < 2 {
            continue;
        }
        members.sort_by(|a, b| a.path.cmp(&b.path));
        groups.push(DuplicateGroup {
            group_id: format!("similar-vid-{gi}"),
            signature: "similario-visual".into(),
            media_kind: MediaKind::Video,
            members,
        });
    }
    groups.sort_by(|a, b| a.members[0].path.cmp(&b.members[0].path));
    Ok(ToolResults { groups })
}

// ---- Clean / health tools (FR-45/50) -------------------------------------- //

pub fn scan_empty_folders(
    params: &ToolParams,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&Sender<ProgressData>>,
) -> Result<Vec<FlatEntry>, OrganizerError> {
    let mut tool = EmptyFolder::new();
    tool.set_included_paths(to_pathbufs(&params.included_directories));
    // Honour user exclusions like every other tool (configure_common! shape) —
    // czkawka's EmptyFolder walk checks directories.is_excluded_dir per entry.
    if !params.excluded_directories.is_empty() {
        tool.set_excluded_paths(to_pathbufs(&params.excluded_directories));
    }
    tool.set_recursive_search(true);
    tool.search(stop_flag, progress);
    if stopped(stop_flag) {
        return Err(cancelled_err());
    }
    Ok(tool
        .get_empty_folder_list()
        .keys()
        .map(|path| FlatEntry {
            path: path.clone(),
            size_bytes: 0,
            modified_date: 0,
        })
        .collect())
}

pub fn scan_empty_files(
    params: &ToolParams,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&Sender<ProgressData>>,
) -> Result<Vec<FlatEntry>, OrganizerError> {
    let mut tool = EmptyFiles::new(EmptyFilesParameters {
        search_zero_byte_content_files: true,
        search_non_printable_content_files: false,
    });
    configure_common!(tool, params);
    tool.search(stop_flag, progress);
    if stopped(stop_flag) {
        return Err(cancelled_err());
    }
    Ok(tool.get_empty_files().iter().map(flat_of).collect())
}

pub fn scan_temporary_files(
    params: &ToolParams,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&Sender<ProgressData>>,
) -> Result<Vec<FlatEntry>, OrganizerError> {
    let mut tool = Temporary::new(TemporaryParameters::new());
    configure_common!(tool, params);
    tool.search(stop_flag, progress);
    if stopped(stop_flag) {
        return Err(cancelled_err());
    }
    Ok(tool
        .get_temporary_files()
        .iter()
        .map(|e| FlatEntry {
            path: e.path.to_string_lossy().to_string(),
            size_bytes: e.size,
            modified_date: e.modified_date,
        })
        .collect())
}

pub fn scan_invalid_symlinks(
    params: &ToolParams,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&Sender<ProgressData>>,
) -> Result<Vec<FlatEntry>, OrganizerError> {
    let mut tool = InvalidSymlinks::new();
    configure_common!(tool, params);
    tool.search(stop_flag, progress);
    if stopped(stop_flag) {
        return Err(cancelled_err());
    }
    Ok(tool
        .get_invalid_symlinks()
        .iter()
        .map(|e| FlatEntry {
            path: e.path.to_string_lossy().to_string(),
            size_bytes: e.size,
            modified_date: e.modified_date,
        })
        .collect())
}

pub fn scan_broken_files(
    params: &ToolParams,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&Sender<ProgressData>>,
) -> Result<Vec<FlatEntry>, OrganizerError> {
    let mut tool = BrokenFiles::new(BrokenFilesParameters::new(CheckedTypes::all()));
    configure_common!(tool, params);
    tool.set_use_cache(true);
    tool.search(stop_flag, progress);
    if stopped(stop_flag) {
        return Err(cancelled_err());
    }
    Ok(tool
        .get_broken_files()
        .iter()
        .filter(|e| e.has_errors())
        .map(|e| FlatEntry {
            path: e.path.to_string_lossy().to_string(),
            size_bytes: e.size,
            modified_date: e.modified_date,
        })
        .collect())
}

pub fn scan_bad_extensions(
    params: &ToolParams,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&Sender<ProgressData>>,
) -> Result<Vec<FlatEntry>, OrganizerError> {
    let mut tool = BadExtensions::new(BadExtensionsParameters::new());
    configure_common!(tool, params);
    tool.search(stop_flag, progress);
    if stopped(stop_flag) {
        return Err(cancelled_err());
    }
    Ok(tool
        .get_bad_extensions_files()
        .iter()
        .map(|e| FlatEntry {
            path: e.path.to_string_lossy().to_string(),
            size_bytes: e.size,
            modified_date: e.modified_date,
        })
        .collect())
}

pub fn scan_big_files(
    params: &ToolParams,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&Sender<ProgressData>>,
) -> Result<Vec<FlatEntry>, OrganizerError> {
    let n = params.big_files_n.unwrap_or(50) as usize;
    let mut tool = BigFile::new(BigFileParameters::new(n, SearchMode::BiggestFiles));
    tool.set_included_paths(to_pathbufs(&params.included_directories));
    // Exclusions were silently dropped here before — Big Files reported files
    // from explicitly excluded trees (e.g. a mounted backup).
    if !params.excluded_directories.is_empty() {
        tool.set_excluded_paths(to_pathbufs(&params.excluded_directories));
    }
    tool.set_recursive_search(true);
    tool.search(stop_flag, progress);
    if stopped(stop_flag) {
        return Err(cancelled_err());
    }
    Ok(tool.get_big_files().iter().map(flat_of).collect())
}

fn flat_of(e: &CzFileEntry) -> FlatEntry {
    FlatEntry {
        path: e.path.to_string_lossy().to_string(),
        size_bytes: e.size,
        modified_date: e.modified_date,
    }
}

// ---- SameMusic (FR-49) / BadNames (FR-51) / ExifRemover (FR-52) ---------- //

/// Same music by tags (artist/title/year/length) — the default, fast path.
/// Content fingerprinting (approximate_comparison) stays opt-in elsewhere.
pub fn scan_same_music(
    params: &ToolParams,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&Sender<ProgressData>>,
) -> Result<ToolResults, OrganizerError> {
    let music_params = SameMusicParameters::new(
        MusicSimilarity::TRACK_TITLE | MusicSimilarity::TRACK_ARTIST | MusicSimilarity::LENGTH,
        false,                     // exact tag comparison
        CheckingMethod::AudioTags, // tag-based (FR-49 default)
        0.0,
        0.0,
        false,
    );
    let mut tool = SameMusic::new(music_params);
    configure_common!(tool, params);
    tool.set_use_cache(true);

    tool.search(stop_flag, progress);
    if stopped(stop_flag) {
        return Err(cancelled_err());
    }

    let mut groups: Vec<DuplicateGroup> = Vec::new();
    for (gi, vec) in tool.get_duplicated_music_entries().iter().enumerate() {
        if vec.len() < 2 {
            continue;
        }
        let mut members: Vec<Item> = vec
            .iter()
            .map(|e| Item {
                path: e.path.to_string_lossy().to_string(),
                media_kind: MediaKind::Photo,
                size_bytes: e.size,
                mtime: Some(epoch_to_iso(e.modified_date)),
                ..Item::default()
            })
            .collect();
        members.sort_by(|a, b| a.path.cmp(&b.path));
        groups.push(DuplicateGroup {
            group_id: format!("same-music-{gi}"),
            signature: "tags:title+artist+length".into(),
            media_kind: MediaKind::Photo,
            members,
        });
    }
    groups.sort_by(|a, b| a.members[0].path.cmp(&b.members[0].path));
    Ok(ToolResults { groups })
}

/// Files with problematic names (FR-51) — pairs with our rename sanitizer.
pub fn scan_bad_names(
    params: &ToolParams,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&Sender<ProgressData>>,
) -> Result<Vec<FlatEntry>, OrganizerError> {
    let issues = NameIssues {
        uppercase_extension: true,
        emoji_used: true,
        space_at_start_or_end: true,
        non_ascii_graphical: true,
        restricted_charset_allowed: None,
        remove_duplicated_non_alphanumeric: false,
    };
    let mut tool = BadNames::new(BadNamesParameters::new(issues));
    configure_common!(tool, params);
    tool.search(stop_flag, progress);
    if stopped(stop_flag) {
        return Err(cancelled_err());
    }
    Ok(tool
        .get_bad_names_files()
        .iter()
        .map(|e| FlatEntry {
            path: e.path.to_string_lossy().to_string(),
            size_bytes: 0,
            modified_date: 0,
        })
        .collect())
}

/// Outcome of a non-destructive EXIF strip: what landed in the output folder
/// and what could not be read. Originals are never mutated, so a skipped file
/// is a gap in the copies rather than a loss.
#[derive(Debug, Default, Clone)]
pub struct ExifStripReport {
    pub written: Vec<String>,
    pub skipped: Vec<String>,
}

/// Non-destructive EXIF removal (FR-52): writes stripped copies into
/// `output_dir`; originals are never mutated. `progress` (if given) receives
/// (done, total) per file for live UI.
///
/// The output mirrors the source tree (`output_dir/<rel>/<name>`) so same-named
/// files from different folders cannot overwrite each other.
///
/// ADR-16 note: these writes stay outside the Operation-batch pipeline, the
/// same posture `convert_run` and `sanitize_run` take and AUDIT.md records as
/// accepted. Nothing here destroys or relocates an existing file — the copies
/// are new paths and the originals are untouched — so there is no inverse to
/// record; the returned `written` list is the cleanup surface.
pub fn exif_remover_non_destructive(
    params: &ToolParams,
    output_dir: &std::path::Path,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&dyn Fn(u64, u64)>,
) -> Result<ExifStripReport, OrganizerError> {
    if stopped(stop_flag) {
        return Err(cancelled_err());
    }
    std::fs::create_dir_all(output_dir).map_err(|e| OrganizerError::ValidationFailed {
        message: format!("cannot create output dir: {e}"),
        details: serde_json::Value::Null,
    })?;
    let mut report = ExifStripReport::default();
    let mut claimed: std::collections::HashSet<String> = std::collections::HashSet::new();
    for dir in walk::walk_dirs(&params.included_directories, stop_flag, output_dir) {
        if stopped(stop_flag) {
            return Err(cancelled_err());
        }
        let jpeg_names: Vec<String> = dir
            .names
            .iter()
            .filter(|n| {
                matches!(
                    n.rsplit('.').next().unwrap_or("").to_lowercase().as_str(),
                    "jpg" | "jpeg"
                )
            }) // EXIF strip targets JPEG (PNG/WEBP handled later)
            .cloned()
            .collect();
        if jpeg_names.is_empty() {
            continue;
        }
        let out_sub = if dir.rel.is_empty() {
            output_dir.to_path_buf()
        } else {
            output_dir.join(&dir.rel)
        };
        std::fs::create_dir_all(&out_sub).map_err(|e| OrganizerError::ValidationFailed {
            message: format!("cannot create {}: {e}", out_sub.display()),
            details: serde_json::Value::Null,
        })?;
        for name in jpeg_names {
            let src = std::path::Path::new(&dir.path).join(&name);
            // One unreadable photo must not abort the strip — skip and report.
            let img = match image::open(&src) {
                Ok(img) => img,
                Err(_) => {
                    report.skipped.push(src.to_string_lossy().to_string());
                    continue;
                }
            };
            let dest = unique_in_dir(&out_sub, &name, &mut claimed);
            let mut buf = Vec::new();
            let enc = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut buf, 95);
            img.write_with_encoder(enc)
                .map_err(|_| OrganizerError::UnreadableMedia {
                    message: format!("encode failed: {}", src.display()),
                })?;
            std::fs::write(&dest, buf).map_err(|e| OrganizerError::ValidationFailed {
                message: format!("write failed: {e}"),
                details: serde_json::Value::Null,
            })?;
            report.written.push(dest.to_string_lossy().to_string());
            if let Some(cb) = progress {
                cb(report.written.len() as u64, 0);
            }
        }
    }
    Ok(report)
}

/// Next free destination for `name` inside `dir`, disambiguating with the plan
/// grammar (` (2)`) so two roots that mirror to the same relative path cannot
/// silently replace each other's copy.
///
/// A name is only usable if it is free BOTH within this run (`claimed`) and on
/// disk: `claimed` starts empty per invocation, so a second run into the same
/// output dir would otherwise clobber the first run's copies (the strip is not
/// an Operation batch — there is no inverse to restore them from).
fn unique_in_dir(
    dir: &std::path::Path,
    name: &str,
    claimed: &mut std::collections::HashSet<String>,
) -> std::path::PathBuf {
    let candidate = |name: &str| dir.join(name).to_string_lossy().to_lowercase();
    let usable = |trial: &str| !claimed.contains(&candidate(trial)) && !dir.join(trial).exists();
    let mut dest = dir.join(name);
    if !usable(name) {
        let stem = std::path::Path::new(name)
            .file_stem()
            .map(|s| s.to_string_lossy().to_string())
            .unwrap_or_else(|| String::from("file"));
        let ext = std::path::Path::new(name)
            .extension()
            .map(|e| e.to_string_lossy().to_string())
            .unwrap_or_default();
        for n in 2u32.. {
            let trial = if ext.is_empty() {
                format!("{stem} ({n})")
            } else {
                format!("{stem} ({n}).{ext}")
            };
            if usable(&trial) {
                dest = dir.join(&trial);
                break;
            }
        }
    }
    claimed.insert(candidate(&dest.to_string_lossy()));
    dest
}

/// Minimal directory walk used by the exif remover (avoids czkawka's
/// output-layout coupling).
mod walk {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    pub struct Dir {
        pub path: String,
        /// `path` relative to the root it was reached from (empty for a root
        /// itself). Mirroring a tree into an output folder needs this: without
        /// it the tree flattens and two same-named files from different folders
        /// overwrite each other.
        pub rel: String,
        pub names: Vec<String>,
    }

    /// Depth-first walk of `roots`, skipping every subtree under `exclude` (the
    /// strip's own output dir — re-reading it would re-encode previous outputs
    /// and grow the tree every run) and stopping within one directory of STOP.
    pub fn walk_dirs(
        roots: &[String],
        stop: &Arc<AtomicBool>,
        exclude: &std::path::Path,
    ) -> Vec<Dir> {
        let mut out = Vec::new();
        let mut stack: Vec<(String, String)> = roots
            .iter()
            .filter(|r| !std::path::Path::new(r.as_str()).starts_with(exclude))
            .map(|r| (r.clone(), String::new()))
            .collect();
        while let Some((dir, rel)) = stack.pop() {
            if stop.load(Ordering::Relaxed) {
                return out;
            }
            let Ok(rd) = std::fs::read_dir(&dir) else {
                continue;
            };
            let mut names = Vec::new();
            for entry in rd.filter_map(|e| e.ok()) {
                let name = entry.file_name().to_string_lossy().to_string();
                if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                    let child = entry.path();
                    if child.starts_with(exclude) {
                        continue;
                    }
                    stack.push((
                        child.to_string_lossy().to_string(),
                        if rel.is_empty() {
                            name.clone()
                        } else {
                            format!("{rel}/{name}")
                        },
                    ));
                } else {
                    names.push(name);
                }
            }
            out.push(Dir {
                path: dir,
                rel,
                names,
            });
        }
        out
    }
}
