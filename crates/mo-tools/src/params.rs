//! Shared scan parameters + result model for all tool wrappers.
//! This is the ONLY surface the rest of the app sees — czkawka types never
//! leak (ADR-12).

use mo_domain::item::DuplicateGroup;
use mo_domain::model::Sensitivity;
use serde::{Deserialize, Serialize};

/// Where a tool's results live (deterministic after conversion).
#[derive(Clone, Debug)]
pub struct ToolResults {
    /// Groups sorted by first member path (NFR-4 determinism is ours).
    pub groups: Vec<DuplicateGroup>,
}

/// Common path/extension/size knobs for every tool scan.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ToolParams {
    pub included_directories: Vec<String>,
    #[serde(default)]
    pub excluded_directories: Vec<String>,
    #[serde(default)]
    pub reference_directories: Vec<String>,
    #[serde(default)]
    pub allowed_extensions: Vec<String>,
    #[serde(default)]
    pub minimal_file_size: u64,
    #[serde(default)]
    pub big_files_n: Option<u64>,
    /// Sensitivity → similar-images similarity level (ADR-12 mapping).
    #[serde(default)]
    pub sensitivity: Option<Sensitivity>,
}

/// Sensitivity → czkawka max Hamming distance at hash size 16 (ADR-12):
/// acceptance is corpus precision/recall (NFR-1/2), not signature parity.
pub fn similar_images_max_difference(s: Sensitivity) -> u32 {
    match s {
        Sensitivity::Strict => 2,
        Sensitivity::Balanced => 4,
        Sensitivity::Loose => 8,
    }
}

/// One flat entry (for non-grouped tools: empty folders, big files, ...).
#[derive(Serialize, Clone, Debug)]
pub struct FlatEntry {
    pub path: String,
    pub size_bytes: u64,
    pub modified_date: u64,
}

/// czkawka reports mtimes as epoch seconds; the domain model uses ISO strings.
pub(crate) fn epoch_to_iso(secs: u64) -> String {
    chrono::DateTime::from_timestamp(secs as i64, 0)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_default()
}

pub(crate) fn to_pathbufs(dirs: &[String]) -> Vec<std::path::PathBuf> {
    dirs.iter().map(std::path::PathBuf::from).collect()
}

/// The error every scan returns when its stop flag fires (FR-54).
pub(crate) fn cancelled_err() -> mo_domain::model::OrganizerError {
    mo_domain::model::OrganizerError::ValidationFailed {
        message: "cancelled".into(),
        details: serde_json::Value::Null,
    }
}
