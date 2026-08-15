//! SimilarVideos + clean/health tool wrappers (FR-44/45/50/51).
//! All results convert to FlatEntry / DuplicateGroup — czkawka types never leak.

use crate::params::{FlatEntry, ToolParams, ToolResults};
use crossbeam_channel::Sender;
use czkawka_core::common::model::FileEntry as CzFileEntry;
use czkawka_core::common::progress_data::ProgressData;
use czkawka_core::common::tool_data::CommonData;
use czkawka_core::common::traits::Search;
use czkawka_core::tools::bad_extensions::{BadExtensions, BadExtensionsParameters};
use czkawka_core::tools::big_file::{BigFile, BigFileParameters, SearchMode};
use czkawka_core::tools::broken_files::{BrokenFiles, BrokenFilesParameters, CheckedTypes};
use czkawka_core::tools::empty_files::{EmptyFiles, EmptyFilesParameters};
use czkawka_core::tools::empty_folder::EmptyFolder;
use czkawka_core::tools::invalid_symlinks::InvalidSymlinks;
use czkawka_core::tools::similar_videos::{
    SimilarVideos, SimilarVideosParameters, DEFAULT_AUDIO_LENGTH_RATIO,
    DEFAULT_AUDIO_MAXIMUM_DIFFERENCE, DEFAULT_AUDIO_MIN_DURATION_SECONDS,
    DEFAULT_AUDIO_SIMILARITY_PERCENT, DEFAULT_CROP_DETECT, DEFAULT_DURATION_TOLERANCE_PCT,
    DEFAULT_MIN_MATCHING_WINDOWS, DEFAULT_SUBCLIP_MIN_MATCH, DEFAULT_WINDOW_COUNT,
};
use czkawka_core::tools::temporary::{Temporary, TemporaryParameters};
use mo_domain::item::{DuplicateGroup, Item};
use mo_domain::model::{MediaKind, OrganizerError};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn to_pathbufs(dirs: &[String]) -> Vec<PathBuf> {
    dirs.iter().map(PathBuf::from).collect()
}

fn cancelled_err() -> OrganizerError {
    OrganizerError::ValidationFailed {
        message: "cancelled".into(),
        details: serde_json::Value::Null,
    }
}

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

fn epoch_to_iso(secs: u64) -> String {
    chrono::DateTime::from_timestamp(secs as i64, 0)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_default()
}
