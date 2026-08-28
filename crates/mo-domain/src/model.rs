//! Domain model — faithful port of `backend/domain/model.py`.
//!
//! Serde wire strings are preserved exactly (`"Original"`, `"ByDate"`,
//! `"Dedupe+Organize"`, `"Balanced-Strict"`, …) so presets, the SQLite
//! `config_json` blobs and any exported reports stay readable across the
//! Rust migration.

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Defaults (FR-3 / A12, FR-27 / A13)
// ---------------------------------------------------------------------------

pub const DEFAULT_PHOTO_FORMATS: &[&str] = &["jpg", "jpeg", "png", "heic", "webp"];
pub const DEFAULT_VIDEO_FORMATS: &[&str] = &["mp4", "mov", "mkv", "avi", "m4v", "webm"];
pub const DEFAULT_RAW_FORMATS: &[&str] = &["cr2", "nef", "arw", "dng", "rw2"];
pub const DEFAULT_SIDECAR_FORMATS: &[&str] = &["xmp", "aae", "on1", "on2", "mie"];

// ---------------------------------------------------------------------------
// Errors — `code` is the machine-readable key the frontend reacts to
// ---------------------------------------------------------------------------

/// Base for domain failures. `code` mirrors the Python `OrganizerError.code`
/// strings one-for-one so the frontend error handling ports unchanged.
#[derive(thiserror::Error, Debug)]
pub enum OrganizerError {
    #[error("{message}")]
    InvalidSourceTree { message: String },

    #[error("{message}")]
    PathNotAllowed { message: String },

    #[error("{message}")]
    NotFound { message: String },

    #[error("{message}")]
    NotPreviewed { message: String },

    /// In-memory snapshot gone (e.g. app restart); replan needs a live run (UI #8).
    #[error("{message}")]
    RunNotInMemory { message: String },

    /// A keeper-override path is not a member of its group (UI #8).
    #[error("{message}")]
    InvalidKeeper { message: String },

    #[error("{message}")]
    AlreadyExecuted { message: String },

    #[error("{message}")]
    ValidationFailed {
        message: String,
        details: serde_json::Value,
    },

    #[error("{message}")]
    HistoryEmpty { message: String },

    #[error("{message}")]
    LifoViolation { message: String },

    #[error("{message}")]
    ExternalModification { message: String },

    #[error("{message}")]
    SourcePathOccupied { message: String },

    /// Raised by the gateway when a move target already exists (NFR-3).
    #[error("{message}")]
    DestinationOccupied { message: String },

    /// A required native decoder is unavailable → item skipped (§8.1.5, FR-6).
    #[error("{message}")]
    UnsupportedFormat { message: String },

    /// Thumbnail target is a video / non-image format (FR-40 AC5, §5.13).
    #[error("{message}")]
    MediaUnsupported { message: String },

    /// Thumbnail decode failed for an otherwise-allowed path (FR-40 AC4).
    #[error("{message}")]
    UnreadableMedia { message: String },
}

impl OrganizerError {
    /// Machine-readable error code (frontend keys off this, not the message).
    pub fn code(&self) -> &'static str {
        match self {
            Self::InvalidSourceTree { .. } => "invalid_source_tree",
            Self::PathNotAllowed { .. } => "path_not_allowed",
            Self::NotFound { .. } => "not_found",
            Self::NotPreviewed { .. } => "not_previewed",
            Self::RunNotInMemory { .. } => "run_not_in_memory",
            Self::InvalidKeeper { .. } => "invalid_keeper",
            Self::AlreadyExecuted { .. } => "already_executed",
            Self::ValidationFailed { .. } => "validation_failed",
            Self::HistoryEmpty { .. } => "history_empty",
            Self::LifoViolation { .. } => "lifo_violation",
            Self::ExternalModification { .. } => "external_modification",
            Self::SourcePathOccupied { .. } => "source_path_occupied",
            Self::DestinationOccupied { .. } => "destination_occupied",
            Self::UnsupportedFormat { .. } => "unsupported",
            Self::MediaUnsupported { .. } => "unsupported_media",
            Self::UnreadableMedia { .. } => "unreadable",
        }
    }

    /// A user-initiated STOP that aborted a scan, plan, or batch execute.
    /// Producers raise `ValidationFailed { message: "cancelled" }` — that is
    /// the frozen wire shape (`mo-tools::params::cancelled_err` and friends) —
    /// so this is the one named place that recognises it instead of each
    /// caller string-matching again.
    pub fn is_cancelled(&self) -> bool {
        matches!(self, Self::ValidationFailed { message, .. } if message == "cancelled")
    }
}

/// Wire form of [`OrganizerError`] returned to the frontend.
#[derive(Serialize, Clone, Debug)]
pub struct ApiError {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<serde_json::Value>,
}

impl From<&OrganizerError> for ApiError {
    fn from(err: &OrganizerError) -> Self {
        let message = err.to_string();
        let details = match err {
            OrganizerError::ValidationFailed { details, .. } => Some(details.clone()),
            _ => None,
        };
        Self {
            code: err.code().to_string(),
            message,
            details,
        }
    }
}

// ---------------------------------------------------------------------------
// Enums — serde renames preserve the exact Python StrEnum values
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Hash)]
#[serde(rename_all = "lowercase")]
#[derive(Default)]
pub enum MediaKind {
    #[default]
    Photo,
    Video,
}

/// FR-13/14/15 keeper election strategies.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RetentionStrategy {
    #[default]
    #[serde(rename = "Original")]
    Original,
    #[serde(rename = "MostRecent")]
    MostRecent,
    #[serde(rename = "Largest")]
    Largest,
}

/// FR-17..20 organization modes.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum OrganizationMode {
    #[serde(rename = "ByDate")]
    ByDate,
    #[serde(rename = "ByLocation")]
    ByLocation,
    #[serde(rename = "ByExtension")]
    ByExtension,
    #[default]
    #[serde(rename = "InPlace")]
    InPlace,
}

/// Filename rename schemes (items 9.4/9.5/9.6); composes with OrganizationMode.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RenameScheme {
    #[default]
    #[serde(rename = "None")]
    None,
    #[serde(rename = "Location")]
    Location,
    #[serde(rename = "Custom")]
    Custom,
    #[serde(rename = "Date")]
    Date,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum DateGranularity {
    Year,
    #[serde(rename = "month")]
    MonthDefault,
    Day,
}

/// What a run does — the two tools runnable standalone or together.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum RunMode {
    #[serde(rename = "Dedupe")]
    Dedupe,
    #[serde(rename = "Organize")]
    Organize,
    #[default]
    #[serde(rename = "Dedupe+Organize")]
    Both,
}

/// Detection strictness preset (maps onto matcher thresholds / czkawka similarity).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Sensitivity {
    #[serde(rename = "Balanced-Strict")]
    Strict,
    #[default]
    #[serde(rename = "Balanced")]
    Balanced,
    #[serde(rename = "Balanced-Loose")]
    Loose,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum RunState {
    Created,
    Scanning,
    Detecting,
    Planning,
    Previewed,
    Confirming,
    Executing,
    Executed,
    Failed,
    Discarded,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum OperationKind {
    /// No destination; inverse is itself (FR-28).
    Keep,
    /// source -> destination; inverse is Move(destination, source).
    Move,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "lowercase")]
pub enum BatchState {
    /// Row written before any side effect; the batch is mid-execute or was
    /// interrupted. Not undoable, and excluded from the LIFO chain.
    Pending,
    Executed,
    Undone,
    /// Record retained, never deleted (FR-37).
    Superseded,
}

// ---------------------------------------------------------------------------
// Value objects
// ---------------------------------------------------------------------------

/// BC-7 value object. Both fields None == metadata absent (FR-7).
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
pub struct GeoLocation {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latitude: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub longitude: Option<f64>,
}

/// Resolved place for reverse geocoding (rename-by-location, item 9.4).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug, Default)]
pub struct Place {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub city: Option<String>,
    /// admin1 / state
    #[serde(skip_serializing_if = "Option::is_none")]
    pub region: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub country: Option<String>,
}

/// BC-7 value object returned by MetadataReader (all nullable → FR-7).
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct MediaMetadata {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture_date: Option<String>,
    #[serde(default)]
    pub geo: GeoLocation,
    pub size_bytes: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub width: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub height: Option<u64>,
    /// Videos (FR-10).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_seconds: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mtime: Option<String>,
}

// ---------------------------------------------------------------------------
// Run configuration (NFR-10: every option has a documented default)
// ---------------------------------------------------------------------------

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RunConfig {
    /// Absolute directories to scan (FR-1).
    pub source_trees: Vec<String>,
    /// Output root for quarantined dupes + organization; defaults to source_trees[0].
    #[serde(default)]
    pub destination_root: Option<String>,
    pub retention_strategy: RetentionStrategy,
    pub organization_mode: OrganizationMode,
    pub date_granularity: DateGranularity,
    pub rename_scheme: RenameScheme,
    /// Base name when rename_scheme == Custom (9.5).
    #[serde(default)]
    pub rename_custom_name: Option<String>,
    pub run_mode: RunMode,
    pub sensitivity: Sensitivity,
    pub photo_formats: Vec<String>,
    pub video_formats: Vec<String>,
    /// FR-3, A12 (opt-in).
    #[serde(default)]
    pub include_raw: bool,
    pub raw_formats: Vec<String>,
    /// FR-4, A14.
    #[serde(default = "default_true")]
    pub exclude_dupes_found: bool,
    /// FR-27, A13.
    #[serde(default = "default_true")]
    pub sidecar_relocation: bool,
    pub sidecar_formats: Vec<String>,
    /// FR-25, A6.
    #[serde(default = "default_dupes_dir")]
    pub dupes_found_dir: String,

    // Detection thresholds (defaults calibrated in SPEC §11):
    pub photo_phash_threshold: u32,
    pub photo_ahash_threshold: u32,
    pub photo_histogram_correlation: f64,
    pub video_duration_tolerance: f64,
    pub video_keyframe_match_ratio: f64,
    pub video_keyframe_sample_count: u32,
    pub video_color_histogram_correlation: f64,
}

fn default_true() -> bool {
    true
}
fn default_dupes_dir() -> String {
    "dupes-found".to_string()
}

impl Default for RunConfig {
    fn default() -> Self {
        Self {
            source_trees: vec!["/".into()],
            destination_root: None,
            retention_strategy: RetentionStrategy::default(),
            organization_mode: OrganizationMode::default(),
            date_granularity: DateGranularity::MonthDefault,
            rename_scheme: RenameScheme::default(),
            rename_custom_name: None,
            run_mode: RunMode::default(),
            sensitivity: Sensitivity::default(),
            photo_formats: DEFAULT_PHOTO_FORMATS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            video_formats: DEFAULT_VIDEO_FORMATS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            include_raw: false,
            raw_formats: DEFAULT_RAW_FORMATS.iter().map(|s| s.to_string()).collect(),
            exclude_dupes_found: true,
            sidecar_relocation: true,
            sidecar_formats: DEFAULT_SIDECAR_FORMATS
                .iter()
                .map(|s| s.to_string())
                .collect(),
            dupes_found_dir: default_dupes_dir(),
            photo_phash_threshold: 6,
            photo_ahash_threshold: 2,
            photo_histogram_correlation: 0.98,
            video_duration_tolerance: 0.02,
            video_keyframe_match_ratio: 0.9,
            video_keyframe_sample_count: 10,
            video_color_histogram_correlation: 0.95,
        }
    }
}

impl RunConfig {
    /// Accepted extensions: photos + videos (+ RAW when opted in).
    pub fn allowed_extensions(&self) -> Vec<String> {
        let mut exts: Vec<String> = self
            .photo_formats
            .iter()
            .chain(self.video_formats.iter())
            .cloned()
            .collect();
        if self.include_raw {
            exts.extend(self.raw_formats.iter().cloned());
        }
        exts
    }
}

// ---------------------------------------------------------------------------
// Operations, batches, previews
// ---------------------------------------------------------------------------

/// One intended filesystem action (AG-3 entity).
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct Operation {
    /// Deterministic plan order (NFR-4).
    pub seq: u64,
    pub kind: OperationKind,
    /// Absolute original path.
    pub source: String,
    /// None iff kind == Keep.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub destination: Option<String>,
    pub media_kind: MediaKind,
    /// Set for non-keepers (AG-2).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    /// e.g. "dupe-1" (FR-23/24); None for keepers/organize.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dupe_label: Option<String>,
    /// Exactly one true per group (FR-12).
    #[serde(default)]
    pub is_keeper: bool,
    // Inverse is always derivable (FR-28); serialized for audit (NFR-12):
    pub inverse_kind: OperationKind,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inverse_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub inverse_destination: Option<String>,
    // Undo-safety snapshot captured at execute time (FR-35); None until executed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dest_size_at_exec: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dest_fingerprint_at_exec: Option<String>,
}

/// One file in a duplicate group, with the per-file metadata the UI shows.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct GroupMember {
    pub path: String,
    pub media_kind: MediaKind,
    pub size_bytes: u64,
    /// EXIF DateTimeOriginal (§8.2), None if absent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub capture_date: Option<String>,
}

/// One detected group + the elected Keeper + labeled Dupes (AG-2).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct DuplicateGroupPreview {
    pub group_id: String,
    /// Canonical signature string (§8.1).
    pub fingerprint: String,
    /// All members, lexicographically sorted (FR-24).
    pub member_paths: Vec<String>,
    /// Exactly one (FR-12).
    pub keeper_path: String,
    /// Non-keepers, each labeled dupe-<n> in plan (FR-23/24).
    pub dupes: Vec<String>,
    /// Per-file metadata for the UI (size, EXIF date).
    #[serde(default)]
    pub members: Vec<GroupMember>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Eq, Debug)]
pub struct SkippedItem {
    pub path: String,
    /// "unreadable" | "unsupported" | "parse_error" (FR-6).
    pub reason: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct RunSummary {
    /// |groups| (FR-9).
    pub duplicate_groups: usize,
    /// Non-keepers (FR-23).
    pub dupes_to_quarantine: usize,
    /// One per group (FR-12).
    pub keepers: usize,
    /// Singletons + keepers retained (FR-21).
    pub unique_files: usize,
    /// |{op : op.kind == Move}| (FR-29).
    pub moves_planned: usize,
    /// Companion files relocated (FR-27).
    pub sidecars_planned: usize,
}

/// The dry-run plan returned at state=previewed (FR-30, NFR-5).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RunPreview {
    pub run_id: String,
    pub state: RunState,
    /// First scanned tree (display / back-compat).
    pub source_tree: String,
    /// All scanned trees (FR-1).
    pub source_trees: Vec<String>,
    /// Admitted Media Items (FR-2/3/5).
    pub inventory_count: usize,
    /// Unreadable/unsupported (FR-6, NFR-14).
    #[serde(default)]
    pub skipped: Vec<SkippedItem>,
    /// Zero or more (FR-9).
    pub groups: Vec<DuplicateGroupPreview>,
    /// Validated, collision-free batch (FR-28).
    pub operations: Vec<Operation>,
    pub summary: RunSummary,
}

/// Event payload for long-running phases (FR-39).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ProgressEvent {
    pub run_id: String,
    /// scanning | detecting | planning | executing.
    pub phase: RunState,
    /// Items processed in this phase.
    pub current: u64,
    /// Known total, else None.
    pub total: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

/// History entry; substantive fields are immutable (FR-37).
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct BatchRecord {
    pub batch_id: String,
    pub run_id: String,
    /// Global monotonic LIFO order (FR-33/34).
    pub seq: u64,
    pub state: BatchState,
    /// ISO-8601 UTC.
    pub created_at: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub executed_at: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub undone_at: Option<String>,
    pub operations: Vec<Operation>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct RunCreated {
    pub run_id: String,
    pub state: RunState,
    /// First scanned tree (display / back-compat).
    pub source_tree: String,
    /// All scanned trees (FR-1).
    pub source_trees: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct HistoryList {
    pub batches: Vec<BatchRecord>,
    pub total: usize,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct ReportResponse {
    pub run_id: String,
    pub skipped: Vec<SkippedItem>,
}

/// A computed content signature (§8.1).
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct ContentFingerprint {
    /// Canonical, comparable string (§8.1).
    pub signature: String,
    pub media_kind: Option<MediaKind>,
    /// Decomposed values used by the two-stage matcher (§8.1.1 / §8.1.2).
    #[serde(default)]
    pub detail: serde_json::Value,
}
