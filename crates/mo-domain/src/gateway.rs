//! Ports (protocols in the Python code) — the SOLE side-effect boundary.
//!
//! BC-8: all filesystem mutation goes through [`FilesystemGateway`]; the app
//! crate provides the real implementation, tests provide fakes. This is what
//! keeps `mo-domain` pure (NFR-13).

use crate::model::{BatchRecord, BatchState, MediaKind, MediaMetadata, Place};

/// BC-7 ACL (R2/R3/R9) — implemented by `mo-media`.
pub trait MetadataReader: Send + Sync {
    fn read(&self, path: &str, media_kind: MediaKind) -> MediaMetadata;
}

/// BC-8 — SOLE side-effect site (R8). Real impl in the app crate.
pub trait FilesystemGateway: Send + Sync {
    fn mv(&self, source: &str, destination: &str) -> Result<(), super::model::OrganizerError>;
    fn exists(&self, path: &str) -> bool;
    /// `None` when the size could not be read. Callers that snapshot this for
    /// later comparison must treat `None` as "unknown", never as `0` — a
    /// transient read error recorded as zero poisons the check forever.
    fn size(&self, path: &str) -> Option<u64>;
    /// Size + partial hash, for FR-35 undo-safety refusal. `None` when the file
    /// could not be read at all.
    fn quick_fingerprint(&self, path: &str) -> Option<String>;
    /// Companion/sidecar discovery (FR-27).
    fn list_dir(&self, path: &str) -> Vec<String>;
    /// (dir, names) pairs (FR-1).
    fn walk(&self, root: &str) -> Vec<(String, Vec<String>)>;
}

/// BC-4 / BC-7 ACL — offline only (CQ1). Implemented by `mo-media`.
pub trait Geocoder: Send + Sync {
    fn reverse(&self, latitude: f64, longitude: f64) -> Option<String>;
    fn reverse_place(&self, latitude: f64, longitude: f64) -> Option<Place>;
}

/// Injectable; deterministic in tests.
pub trait Clock: Send + Sync {
    fn now_utc_iso(&self) -> String;
}

/// BC-6 persistence (CQ3). Implemented by `mo-store`.
pub trait HistoryStore: Send + Sync {
    fn append_batch(&self, batch: &BatchRecord) -> Result<(), super::model::OrganizerError>;
    fn latest_executed_batch_id(&self) -> Option<String>;
    fn mark_undone(&self, batch_id: &str, at: &str) -> Result<(), super::model::OrganizerError>;
    fn get(&self, batch_id: &str) -> Option<BatchRecord>;
    fn list(&self, limit: usize, offset: usize, only_state: Option<BatchState>)
        -> Vec<BatchRecord>;
    fn total(&self, only_state: Option<BatchState>) -> usize;
}
