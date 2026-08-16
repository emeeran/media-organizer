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
    // Video Optimizer descoped from 1.0 (ADR-11); re-add here if revived.
}
