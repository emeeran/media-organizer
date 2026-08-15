//! Tool identity — one variant per czkawka scan tool, kebab-case on the wire.

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[serde(rename_all = "kebab-case")]
pub enum ToolId {
    Duplicates,
    SimilarImages,
    SimilarVideos,
    SameMusic,
    EmptyFolders,
    EmptyFiles,
    BigFiles,
    TemporaryFiles,
    InvalidSymlinks,
    BrokenFiles,
    BadExtensions,
    BadNames,
    ExifRemover,
    /// Descope candidate for 1.1 (ADR-11) — slot reserved for parity.
    VideoOptimizer,
}
