from __future__ import annotations

from dataclasses import dataclass
from datetime import UTC, datetime
from enum import StrEnum
from typing import Any

from fastapi import status
from pydantic import BaseModel, ConfigDict, Field, model_validator

_DEFAULT_PHOTO_FORMATS = ["jpg", "jpeg", "png", "heic", "webp"]  # FR-3 / A12
_DEFAULT_VIDEO_FORMATS = ["mp4", "mov", "mkv", "avi", "m4v", "webm"]  # FR-3 / A12
_DEFAULT_RAW_FORMATS = ["cr2", "nef", "arw", "dng", "rw2"]  # FR-3 / A12 (opt-in)
_DEFAULT_SIDECAR_FORMATS = ["xmp", "aae", "on1", "on2", "mie"]  # FR-27 / A13


class OrganizerError(Exception):
    """Base for domain failures. ``code`` is the machine-readable Error code."""

    code: str = "error"
    http_status: int = status.HTTP_400_BAD_REQUEST

    def __init__(self, message: str, *, details: dict[str, Any] | None = None) -> None:
        super().__init__(message)
        self.message = message
        self.details = details or {}


class InvalidSourceTree(OrganizerError):
    code = "invalid_source_tree"
    http_status = status.HTTP_400_BAD_REQUEST


class PathNotAllowed(OrganizerError):
    code = "path_not_allowed"
    http_status = status.HTTP_403_FORBIDDEN


class NotFound(OrganizerError):
    code = "not_found"
    http_status = status.HTTP_404_NOT_FOUND


class NotPreviewed(OrganizerError):
    code = "not_previewed"
    http_status = status.HTTP_409_CONFLICT


class RunNotInMemory(OrganizerError):
    """In-memory snapshot gone (e.g. backend restart); replan needs a live run (UI #8)."""

    code = "run_not_in_memory"
    http_status = status.HTTP_409_CONFLICT


class InvalidKeeper(OrganizerError):
    """A keeper-override path is not a member of its group (UI #8)."""

    code = "invalid_keeper"
    http_status = status.HTTP_400_BAD_REQUEST


class AlreadyExecuted(OrganizerError):
    code = "already_executed"
    http_status = status.HTTP_409_CONFLICT


class ValidationFailed(OrganizerError):
    code = "validation_failed"
    http_status = status.HTTP_409_CONFLICT


class HistoryEmpty(OrganizerError):
    code = "history_empty"
    http_status = status.HTTP_409_CONFLICT


class LifoViolation(OrganizerError):
    code = "lifo_violation"
    http_status = status.HTTP_409_CONFLICT


class ExternalModification(OrganizerError):
    code = "external_modification"
    http_status = status.HTTP_409_CONFLICT


class SourcePathOccupied(OrganizerError):
    code = "source_path_occupied"
    http_status = status.HTTP_409_CONFLICT


class DestinationOccupied(OrganizerError):
    """Raised by the gateway when a move target already exists (NFR-3)."""

    code = "destination_occupied"
    http_status = status.HTTP_409_CONFLICT


class UnsupportedFormat(OrganizerError):
    """A required native decoder is unavailable → item skipped (§8.1.5, FR-6)."""

    code = "unsupported"
    http_status = status.HTTP_400_BAD_REQUEST


class MediaUnsupported(OrganizerError):
    """Thumbnail target is a video / non-image format (FR-40 AC5, §5.13)."""

    code = "unsupported_media"
    http_status = status.HTTP_415_UNSUPPORTED_MEDIA_TYPE


class UnreadableMedia(OrganizerError):
    """Thumbnail decode failed for an otherwise-allowed path (FR-40 AC4)."""

    code = "unreadable"
    http_status = status.HTTP_422_UNPROCESSABLE_CONTENT


class MediaKind(StrEnum):
    PHOTO = "photo"
    VIDEO = "video"


class RetentionStrategy(StrEnum):
    ORIGINAL = "Original"  # FR-13
    MOST_RECENT = "MostRecent"  # FR-14
    LARGEST = "Largest"  # FR-15


class OrganizationMode(StrEnum):
    BY_DATE = "ByDate"  # FR-18
    BY_LOCATION = "ByLocation"  # FR-19
    BY_EXTENSION = "ByExtension"  # group into Photos/ Videos/ RAW/ Other (item 9.3)
    IN_PLACE = "InPlace"  # FR-20 (default)


class RenameScheme(StrEnum):
    """Filename rename scheme applied to retained files (items 9.4/9.5/9.6).

    Composes with the folder ``OrganizationMode`` (e.g. ByDate folders + rename
    by date). ``NONE`` preserves the original filename.
    """

    NONE = "None"
    LOCATION = "Location"  # 9.4: "<city> - <region> NN"
    CUSTOM = "Custom"  # 9.5: "<user name> NN"
    DATE = "Date"  # 9.6: "Oct 13 2026 NN"


class DateGranularity(StrEnum):
    YEAR = "year"  # YYYY/
    MONTH = "month"  # YYYY/YYYY-MM/ (default, A7)
    DAY = "day"  # YYYY/YYYY-MM/YYYY-MM-DD/


class RunMode(StrEnum):
    """What a run does — the two tools runnable standalone or together.

    DEDUPE: scan + quarantine duplicates (keepers untouched).
    ORGANIZE: skip duplicate detection entirely; organize ALL files by the
    configured folder mode + rename scheme.
    BOTH: today's combined behavior (default).
    """

    DEDUPE = "Dedupe"
    ORGANIZE = "Organize"
    BOTH = "Dedupe+Organize"


class Sensitivity(StrEnum):
    """Detection strictness preset — maps onto the matcher thresholds.

    STRICT: only near-identical pairs group (fewer false positives).
    BALANCED: the SPEC §11 calibrated defaults.
    LOOSE: also catches re-saves/edits more aggressively (more groups).
    """

    STRICT = "Balanced-Strict"
    BALANCED = "Balanced"
    LOOSE = "Balanced-Loose"


class RunState(StrEnum):
    CREATED = "created"
    SCANNING = "scanning"
    DETECTING = "detecting"
    PLANNING = "planning"
    PREVIEWED = "previewed"
    CONFIRMING = "confirming"
    EXECUTING = "executing"
    EXECUTED = "executed"
    FAILED = "failed"
    DISCARDED = "discarded"


class OperationKind(StrEnum):
    KEEP = "keep"  # no destination; inverse is itself (FR-28)
    MOVE = "move"  # source -> destination; inverse is MOVE(destination, source)


class BatchState(StrEnum):
    EXECUTED = "executed"
    UNDONE = "undone"
    SUPERSEDED = "superseded"  # record retained, never deleted (FR-37)


class GeoLocation(BaseModel):
    """BC-7 value object. Both fields None == metadata absent (FR-7)."""

    model_config = ConfigDict(extra="forbid")
    latitude: float | None = None
    longitude: float | None = None


class Place(BaseModel):
    """Resolved place for reverse geocoding (rename-by-location, item 9.4).

    All parts optional; ``city``/``region`` are the two used in the rename key.
    """

    model_config = ConfigDict(extra="forbid")
    city: str | None = None
    region: str | None = None  # admin1 / state
    country: str | None = None


class MediaItemSummary(BaseModel):
    """Projection of a Media Item for API responses."""

    model_config = ConfigDict(extra="forbid")
    path: str
    media_kind: MediaKind
    size_bytes: int
    capture_date: str | None = None  # ISO-8601 local civil time or None
    geo: GeoLocation = Field(default_factory=GeoLocation)


class RunConfig(BaseModel):
    """Per-Run options. All have documented defaults (NFR-10)."""

    model_config = ConfigDict(extra="forbid")

    @model_validator(mode="before")
    @classmethod
    def _accept_legacy_source_tree(cls, data: object) -> object:
        """Accept the legacy single ``source_tree`` (str|list) as ``source_trees``.

        Runs before ``extra="forbid"`` so ``RunConfig(source_tree=...)`` and the
        JSON form ``{"source_tree": "/x"}`` keep working unchanged.
        """
        if isinstance(data, dict) and "source_trees" not in data and "source_tree" in data:
            st = data["source_tree"]
            data = {k: v for k, v in data.items() if k != "source_tree"}
            data["source_trees"] = [st] if isinstance(st, str) else list(st)
        return data

    source_trees: list[str] = Field(
        ..., min_length=1, description="Absolute directories to scan (FR-1)."
    )
    destination_root: str | None = Field(
        default=None,
        description="Output root for quarantined dupes + organization; "
        "defaults to source_trees[0].",
    )
    retention_strategy: RetentionStrategy = RetentionStrategy.ORIGINAL  # FR-12
    organization_mode: OrganizationMode = OrganizationMode.IN_PLACE  # FR-17
    date_granularity: DateGranularity = DateGranularity.MONTH  # FR-18, A7
    rename_scheme: RenameScheme = RenameScheme.NONE  # items 9.4/9.5/9.6
    rename_custom_name: str | None = None  # base name when rename_scheme == CUSTOM (9.5)
    run_mode: RunMode = RunMode.BOTH  # Dedupe | Organize | both (standalone tools)
    sensitivity: Sensitivity = Sensitivity.BALANCED  # detection strictness preset
    photo_formats: list[str] = Field(
        default_factory=lambda: list(_DEFAULT_PHOTO_FORMATS)
    )  # FR-3, A12
    video_formats: list[str] = Field(
        default_factory=lambda: list(_DEFAULT_VIDEO_FORMATS)
    )  # FR-3, A12
    include_raw: bool = False  # FR-3, A12 (opt-in)
    raw_formats: list[str] = Field(default_factory=lambda: list(_DEFAULT_RAW_FORMATS))  # FR-3, A12
    exclude_dupes_found: bool = True  # FR-4, A14
    sidecar_relocation: bool = True  # FR-27, A13
    sidecar_formats: list[str] = Field(
        default_factory=lambda: list(_DEFAULT_SIDECAR_FORMATS)
    )  # FR-27, A13
    dupes_found_dir: str = "dupes-found"  # FR-25, A6

    # Detection thresholds (defaults calibrated in SPEC §11):
    photo_phash_threshold: int = 6  # FR-8
    photo_ahash_threshold: int = 2  # Stage-2 aHash gate (FR-8, NFR-1)
    photo_histogram_correlation: float = 0.98  # Stage-2 luminance gate (FR-8, NFR-1)
    video_duration_tolerance: float = 0.02  # ±2% (FR-10)
    video_keyframe_match_ratio: float = 0.9  # ≥90% aligned keyframes (FR-10)
    video_keyframe_sample_count: int = 10  # keyframes per video (NFR-9)
    video_color_histogram_correlation: float = 0.95  # min color-hist correlation (FR-10)


class Operation(BaseModel):
    """One intended filesystem action (AG-3 entity)."""

    model_config = ConfigDict(extra="forbid")

    seq: int  # deterministic plan order (NFR-4)
    kind: OperationKind  # FR-28
    source: str  # absolute original path
    destination: str | None = None  # None iff kind == KEEP
    media_kind: MediaKind
    group_id: str | None = None  # set for non-keepers (AG-2)
    dupe_label: str | None = None  # e.g. "dupe-1" (FR-23/24); None for keepers/organize
    is_keeper: bool = False  # exactly one True per group (FR-12)
    # Inverse is always derivable (FR-28); serialized for audit (NFR-12):
    inverse_kind: OperationKind
    inverse_source: str | None = None
    inverse_destination: str | None = None
    # Undo-safety snapshot captured at execute time (FR-35); None until executed.
    dest_size_at_exec: int | None = None
    dest_fingerprint_at_exec: str | None = None


class GroupMember(BaseModel):
    """One file in a duplicate group, with the per-file metadata the UI shows."""

    model_config = ConfigDict(extra="forbid")
    path: str
    media_kind: MediaKind
    size_bytes: int
    capture_date: str | None = None  # EXIF DateTimeOriginal (§8.2), None if absent


class DuplicateGroupPreview(BaseModel):
    """One detected group + the elected Keeper + labeled Dupes (AG-2)."""

    model_config = ConfigDict(extra="forbid")
    group_id: str
    fingerprint: str  # canonical signature string (§8.1)
    member_paths: list[str]  # all members, lexicographically sorted (FR-24)
    keeper_path: str  # exactly one (FR-12)
    dupes: list[str]  # non-keepers, each labeled dupe-<n> in plan (FR-23/24)
    members: list[GroupMember] = []  # per-file metadata for the UI (size, EXIF date)


class SkippedItem(BaseModel):
    model_config = ConfigDict(extra="forbid")
    path: str
    reason: str  # "unreadable" | "unsupported" | "parse_error" (FR-6)


class RunSummary(BaseModel):
    model_config = ConfigDict(extra="forbid")
    duplicate_groups: int  # |groups| (FR-9)
    dupes_to_quarantine: int  # non-keepers (FR-23)
    keepers: int  # one per group (FR-12)
    unique_files: int  # singletons + keepers retained (FR-21)
    moves_planned: int  # |{op : op.kind == MOVE}| (FR-29)
    sidecars_planned: int  # companion files relocated (FR-27)


class RunPreview(BaseModel):
    """The dry-run plan returned at state=previewed (FR-30, NFR-5)."""

    model_config = ConfigDict(extra="forbid")
    run_id: str
    state: RunState
    source_tree: str  # first scanned tree (display / back-compat)
    source_trees: list[str]  # all scanned trees (FR-1)
    inventory_count: int  # admitted Media Items (FR-2/3/5)
    skipped: list[SkippedItem] = []  # unreadable/unsupported (FR-6, NFR-14)
    groups: list[DuplicateGroupPreview]  # zero or more (FR-9)
    operations: list[Operation]  # validated, collision-free batch (FR-28)
    summary: RunSummary


class ProgressEvent(BaseModel):
    """SSE/poll payload for long-running phases (FR-39)."""

    model_config = ConfigDict(extra="forbid")
    run_id: str
    phase: RunState  # scanning | detecting | planning | executing
    current: int  # items processed in this phase
    total: int | None = None  # known total, else None
    message: str | None = None


class BatchRecord(BaseModel):
    """History entry; substantive fields are immutable (FR-37)."""

    model_config = ConfigDict(extra="forbid")
    batch_id: str
    run_id: str
    seq: int  # global monotonic LIFO order (FR-33/34)
    state: BatchState
    created_at: str  # ISO-8601 UTC
    executed_at: str | None = None
    undone_at: str | None = None
    operations: list[Operation]


class Error(BaseModel):
    model_config = ConfigDict(extra="forbid")
    code: str  # machine-readable, e.g. "lifo_violation"
    message: str  # human-readable
    details: dict | None = None


class RunCreated(BaseModel):
    model_config = ConfigDict(extra="forbid")
    run_id: str
    state: RunState
    source_tree: str  # first scanned tree (display / back-compat)
    source_trees: list[str]  # all scanned trees (FR-1)


class HistoryList(BaseModel):
    model_config = ConfigDict(extra="forbid")
    batches: list[BatchRecord]
    total: int


class ReportResponse(BaseModel):
    model_config = ConfigDict(extra="forbid")
    run_id: str
    skipped: list[SkippedItem]


class ContentFingerprint(BaseModel):
    """A computed content signature (§8.1)."""

    model_config = ConfigDict(extra="forbid")
    signature: str  # canonical, comparable string (§8.1)
    media_kind: MediaKind
    # Decomposed values used by the two-stage matcher (§8.1.1 / §8.1.2):
    detail: dict[str, Any] = Field(default_factory=dict)


class MediaMetadata(BaseModel):
    """BC-7 value object returned by MetadataReader (all nullable → FR-7)."""

    model_config = ConfigDict(extra="forbid")
    capture_date: str | None = None
    geo: GeoLocation = Field(default_factory=GeoLocation)
    size_bytes: int = 0
    width: int | None = None
    height: int | None = None
    duration_seconds: float | None = None  # videos (FR-10)
    mtime: str | None = None


def _parse_dt(value: str | None) -> datetime | None:
    """Parse an ISO-8601 (naive or aware) string; return None if unparseable."""
    if not value:
        return None
    try:
        return datetime.fromisoformat(value.replace("Z", "+00:00"))
    except ValueError:
        return None


def _dt_ordinal(dt: datetime | None) -> float:
    """Comparable scalar for a datetime (smaller = earlier); None → +inf."""
    if dt is None:
        return float("inf")
    if dt.tzinfo is not None:
        dt = dt.astimezone(UTC).replace(tzinfo=None)
    return (dt - datetime.min).total_seconds()


@dataclass
class _Item:
    """Internal planning view of one admitted media item (mutable: signature
    is filled in after metadata extraction, during the fingerprint phase)."""

    path: str
    media_kind: MediaKind
    size_bytes: int
    capture_date: str | None
    mtime: str | None
    latitude: float | None
    longitude: float | None
    signature: str
    fingerprint: ContentFingerprint


@dataclass
class DuplicateGroup:
    group_id: str
    signature: str
    media_kind: MediaKind
    members: list[_Item]  # sorted by path ascending (FR-11/16)
