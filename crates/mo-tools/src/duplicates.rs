//! Duplicates + SimilarImages wrappers — the two scan stages of the Dedupe
//! run pipeline (FR-42/43). czkawka is used ONLY for scanning; conversions to
//! our DuplicateGroup model happen here, groups re-sorted by first-member
//! path (czkawka iteration order is not contractual; NFR-4).

use crate::params::{similar_images_max_difference, ToolParams, ToolResults};
use crossbeam_channel::{Receiver, Sender};
use czkawka_core::common::model::{CheckingMethod, HashType};
use czkawka_core::common::progress_data::ProgressData;
use czkawka_core::common::tool_data::CommonData;
use czkawka_core::common::traits::Search;
use czkawka_core::tools::duplicate::{DuplicateFinder, DuplicateFinderParameters};
use czkawka_core::tools::similar_images::{SimilarImages, SimilarImagesParameters};
use mo_domain::item::{DuplicateGroup, Item};
use mo_domain::model::{MediaKind, OrganizerError};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

fn to_pathbufs(dirs: &[String]) -> Vec<PathBuf> {
    dirs.iter().map(PathBuf::from).collect()
}

/// Stage 0: exact duplicates via content hash (Blake3 + 4KB prehash + cache).
/// Returns groups of byte-identical files.
pub fn scan_exact_duplicates(
    params: &ToolParams,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&Sender<ProgressData>>,
) -> Result<ToolResults, OrganizerError> {
    let finder_params = DuplicateFinderParameters::new(
        CheckingMethod::Hash,
        HashType::Blake3,
        true,  // use_prehash_cache — the big NAS-library win
        1024,  // minimal cache file size
        0,     // prehash cache threshold
        false, // case-insensitive name comparison (unused for Hash)
    );
    let mut finder = DuplicateFinder::new(finder_params);
    finder.set_included_paths(to_pathbufs(&params.included_directories));
    if !params.excluded_directories.is_empty() {
        finder.set_excluded_paths(to_pathbufs(&params.excluded_directories));
    }
    if !params.reference_directories.is_empty() {
        finder.set_reference_paths(to_pathbufs(&params.reference_directories));
        finder.set_use_reference_folders(true);
    }
    if !params.allowed_extensions.is_empty() {
        finder.set_allowed_extensions(params.allowed_extensions.clone());
    }
    finder.set_minimal_file_size(params.minimal_file_size);
    finder.set_use_cache(true);
    finder.set_recursive_search(true);

    finder.search(stop_flag, progress);
    if stop_flag.load(Ordering::Relaxed) {
        return Err(OrganizerError::ValidationFailed {
            message: "cancelled".into(),
            details: serde_json::Value::Null,
        });
    }

    let mut groups: Vec<DuplicateGroup> = Vec::new();
    for (size, size_groups) in finder.get_files_sorted_by_hash() {
        for (gi, entries) in size_groups.iter().enumerate() {
            if entries.len() < 2 {
                continue;
            }
            let mut members: Vec<Item> = entries
                .iter()
                .map(|e| Item {
                    path: e.path.to_string_lossy().to_string(),
                    media_kind: MediaKind::Photo, // refined by extension below
                    size_bytes: e.size,
                    capture_date: None,
                    mtime: Some(epoch_to_iso(e.modified_date)),
                    ..Item::default()
                })
                .collect();
            for m in &mut members {
                m.media_kind = kind_for_ext(&m.path);
            }
            members.sort_by(|a, b| a.path.cmp(&b.path));
            groups.push(DuplicateGroup {
                group_id: format!("exact-{size}-{gi}"),
                signature: format!("blake3:{size}"),
                media_kind: MediaKind::Photo,
                members,
            });
        }
    }
    groups.sort_by(|a, b| a.members[0].path.cmp(&b.members[0].path));
    Ok(ToolResults { groups })
}

/// Stage 1: perceptually similar photos (image_hasher via czkawka).
pub fn scan_similar_images(
    params: &ToolParams,
    sensitivity: mo_domain::model::Sensitivity,
    stop_flag: &Arc<AtomicBool>,
    progress: Option<&Sender<ProgressData>>,
) -> Result<ToolResults, OrganizerError> {
    let max_diff = similar_images_max_difference(sensitivity);
    let img_params = SimilarImagesParameters::new(
        max_diff,
        16, // hash size (ADR-12 fixed)
        czkawka_core::re_exported::HashAlg::Gradient,
        czkawka_core::re_exported::FilterType::Lanczos3,
        false, // don't exclude same-size images (re-saves change size)
        false, // don't exclude same-resolution
        czkawka_core::tools::similar_images::GeometricInvariance::Off, // precision-first (NFR-1)
    );
    let mut tool = SimilarImages::new(img_params);
    tool.set_included_paths(to_pathbufs(&params.included_directories));
    if !params.excluded_directories.is_empty() {
        tool.set_excluded_paths(to_pathbufs(&params.excluded_directories));
    }
    if !params.reference_directories.is_empty() {
        tool.set_reference_paths(to_pathbufs(&params.reference_directories));
        tool.set_use_reference_folders(true);
    }
    if !params.allowed_extensions.is_empty() {
        tool.set_allowed_extensions(params.allowed_extensions.clone());
    }
    tool.set_use_cache(true);
    tool.set_recursive_search(true);

    tool.search(stop_flag, progress);
    if stop_flag.load(Ordering::Relaxed) {
        return Err(OrganizerError::ValidationFailed {
            message: "cancelled".into(),
            details: serde_json::Value::Null,
        });
    }

    let mut groups: Vec<DuplicateGroup> = Vec::new();
    for (gi, vec) in tool.get_similar_images().iter().enumerate() {
        if vec.len() < 2 {
            continue;
        }
        let mut members: Vec<Item> = vec
            .iter()
            .map(|e| Item {
                path: e.path.to_string_lossy().to_string(),
                media_kind: kind_for_ext(&e.path.to_string_lossy()),
                size_bytes: e.size,
                capture_date: None,
                mtime: Some(epoch_to_iso(e.modified_date)),
                ..Item::default()
            })
            .collect();
        members.sort_by(|a, b| a.path.cmp(&b.path));
        groups.push(DuplicateGroup {
            group_id: format!("similar-img-{gi}"),
            signature: format!("gradient16:diff<={max_diff}"),
            media_kind: MediaKind::Photo,
            members,
        });
    }
    groups.sort_by(|a, b| a.members[0].path.cmp(&b.members[0].path));
    Ok(ToolResults { groups })
}

/// Paths covered by exact groups (excluded from the perceptual stage).
pub fn exact_group_paths(results: &ToolResults) -> HashSet<String> {
    results
        .groups
        .iter()
        .flat_map(|g| g.members.iter().map(|m| m.path.clone()))
        .collect()
}

/// Filter scan items down to those not already grouped exactly.
pub fn remaining_items<'a>(items: &'a [Item], exact_paths: &HashSet<String>) -> Vec<&'a Item> {
    items
        .iter()
        .filter(|i| !exact_paths.contains(&i.path))
        .collect()
}

fn kind_for_ext(path: &str) -> MediaKind {
    let ext = path.rsplit('.').next().unwrap_or("").to_lowercase();
    match ext.as_str() {
        "mp4" | "mov" | "mkv" | "avi" | "m4v" | "webm" => MediaKind::Video,
        _ => MediaKind::Photo,
    }
}

fn epoch_to_iso(secs: u64) -> String {
    chrono::DateTime::from_timestamp(secs as i64, 0)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_default()
}

// Re-export for the progress bridge.
pub use czkawka_core::common::progress_data::ProgressData as CzProgressData;
pub type ProgressRx = Receiver<ProgressData>;
