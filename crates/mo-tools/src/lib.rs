//! czkawka_core wrappers for all 14 scan tools.
//!
//! The ONLY crate allowed to see czkawka types (ADR-12). Every scan is
//! converted into our own result model before it leaves this crate, and
//! czkawka's destructive helpers are never exposed — mutations flow through
//! the Operation-batch pipeline in `mo-domain` (golden rule, ADR-16).
pub mod duplicates;
pub mod files_scans;
pub mod init;
pub mod params;
pub mod tool_id;

pub use init::init_czkawka_paths;

pub use files_scans::*;
pub use params::{FlatEntry, ToolParams, ToolResults};
pub use tool_id::ToolId;
