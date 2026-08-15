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

impl From<&czkawka_core::tools::duplicate::DuplicateEntry> for FlatEntry {
    fn from(e: &czkawka_core::tools::duplicate::DuplicateEntry) -> Self {
        Self {
            path: e.path.to_string_lossy().to_string(),
            size_bytes: e.size,
            modified_date: e.modified_date,
        }
    }
}
