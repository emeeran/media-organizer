# SPEC.md — Media Organizer

> Stage 3 artifact (SDD specification). Consumes `docs/01-requirements/REQUIREMENTS.md`
> (and the stage-1 `DOMAIN.md` / `CONTEXT_MAP.md`). Produces the **concrete, buildable design**
> that satisfies every `FR-x` / `NFR-x`: data schemas, API contracts (OpenAPI 3.1 style), and
> ORM/data models, plus the algorithms and the deferred decisions that REQUIREMENTS §8 pushed
> to this stage.
>
> **Dominant quality attribute: precision / safety** (REQUIREMENTS §1, NFR-1/3/5). Every
> destructive design choice below is therefore paired with preview, confirm, validation, and a
> reversible Undo. No requirement is satisfied by a placeholder; each cites the `FR-x` / `NFR-x`
> it implements.

---

## 1. Purpose, Inputs, and Compliance Posture

This document is the single source of truth for implementation (`04-code`) and tests (`05-tests`).
It prescribes concrete algorithms, on-the-wire data formats, persistence models, and the HTTP
surface — everything REQUIREMENTS §1 deliberately left open.

- **Inputs:** `REQUIREMENTS.md` (`FR-1…FR-39`, `NFR-1…NFR-15`), the resolved assumptions
  `A1…A15`, and the domain model (`SD-1…SD-8`, `BC-1…BC-8`, `AG-1…AG-4`).
- **Compliance rule (from `CLAUDE.md`):** every design element traces to ≥ 1 `FR-x` / `NFR-x`.
  No requirement untraceable to the requirements is introduced. Negative requirements
  (REQUIREMENTS §6) are enforced as explicit exclusions (§13).
- **Tech stack (fixed by `CLAUDE.md` / `backend/pyproject.toml`):** Python 3.12, FastAPI,
  Pydantic v2, SQLAlchemy 2.x over SQLite, `uv`-managed. Ruff (lint, line-length 100) + Black
  (format) + pytest/httpx (tests). Media decoders are `uv`-managed wheels — Pillow, pillow-heif,
  rawpy (opt-in RAW), PyAV (video) — see §8.1.5; no external system binary is required.

### 1.1 Deferred decisions resolved here

Every item in REQUIREMENTS §8 ("Deferred to SPEC / ADR") is closed below. Each row gives the
decision, the section that specifies it, and the requirements it satisfies.

| Deferred item | Decision in this SPEC | Section | Satisfies |
| ------------- | --------------------- | ------- | --------- |
| Q16 / CQ4 — Deployment & interface model | **Local FastAPI service operating on local filesystem paths** (paths supplied by client, resolved server-side). No blob upload. | §2, §3 | FR-1, FR-38, NFR-11 |
| CQ1 — BC-7 locality & geocoder source | **Bundled offline reverse geocoder** (shipped cities dataset behind a port); no network call. | §8.4 | FR-19, NFR-6, NFR-7 |
| CQ2 — Single vs. split services | **Single FastAPI deployable** now; revisit only if BC-1 becomes CPU-bound (ADR). | §2 | FR-38 |
| CQ3 — History storage medium | **SQLite** (single local DB file) via SQLAlchemy 2.x; transactional + append-only. | §7 | FR-32, FR-36, FR-37 |
| Q1/Q11 — Concrete detection signature | **Two-stage perceptual signature**: photos = DCT pHash + aHash + histogram correlation with exact-dimension guard; videos = sampled keyframe pHash vector + duration + keyframe color-histogram correlation, decoded by streaming (PyAV, §8.1.5). | §8.1, §8.1.5 | FR-8, FR-10, FR-11, NFR-1, NFR-2, NFR-9 |
| A7 — `ByDate` timezone handling | **Bucket by the local civil date recorded in the capture timestamp** (no UTC normalization); mtime fallback. | §8.3 | FR-18 |
| FR-22/FR-26 — Collision token format | **` ({c})` counter**, `c` from 2, inserted before the extension; dupe label is ` dupe-{n}` before the counter. | §8.2, §8.5 | FR-22, FR-26 |
| NFR-8 / NFR-9 — Performance calibration | Reference corpus + reference machine defined; thresholds are config with documented defaults and a calibration target. | §11 | NFR-8, NFR-9 |

---

## 2. Architecture Overview

### 2.1 Deployment model (resolves Q16 / CQ4)

The product is a **local FastAPI HTTP service** that operates on **local filesystem paths**. The
client supplies one or more `source_trees` (absolute local directories; optionally a
`destination_root` for output) ; the server scans, detects, plans,
and (on confirm) mutates that local tree. There is no media upload, no object storage, no cloud
sync (REQUIREMENTS §6). All long-running work is asynchronous: `POST /runs` returns immediately
with a `run_id`; the client observes progress via polling or Server-Sent Events (FR-39) and
confirms execution separately (FR-30/31).

**Loopback-only binding (security, NFR-7):** the service binds **loopback exclusively** —
`127.0.0.1` and/or `[::1]` (e.g. `uvicorn app:app --host 127.0.0.1`); binding to any other
interface is **out of scope and unsupported**. This is a mandate, not a default to be overridden:
the only mutating endpoint (`POST /runs/{id}/confirm`) performs real filesystem moves within
`ALLOWED_ROOTS`, and report/preview/error payloads disclose absolute local paths, so a
broadly-bound instance would let any reachable client trigger destructive relocation and enumerate
the filesystem. Should a non-loopback binding ever be required, it must be fronted by an
authentication/authorization layer — **none is specified here**, because the design assumes the
same local user owns the service and the Source Tree.

This model satisfies NFR-11 (Linux/macOS/Windows) because all path handling is OS-agnostic
(`pathlib`) and all side effects are local filesystem operations behind a port (§6).

### 2.2 Layering (resolves NFR-13 — Domain Isolation)

The package layout enforces the DDD context map: the domain layer is pure, and every third-party
or OS-coupled concern sits behind an Anti-Corruption Layer / port (NFR-13). A static import check
of `domain/` must show zero third-party EXIF/video imports and zero side-effecting `os.*` calls.

```
backend/
  app.py                      # FastAPI app factory + lifespan (DB engine, job manager)
  api/                        # FastAPI routers (BC-agnostic HTTP boundary)
    runs.py                   # POST/GET /runs, confirm, events, report
    undo.py                   # /undo/last, /undo/{batch_id}
    history.py                # /history, /history/{batch_id}
    health.py                 # GET /health (existing)
  domain/                     # PURE — no third-party, no os.* side effects (NFR-13)
    model.py                  # value objects: MediaKind, RetentionStrategy, OrgMode, ...
    aggregates.py             # ScanRun, DuplicateGroup, OperationBatch (AG-1..AG-3)
    detector.py               # DuplicateDetector (BC-1) — pure over fingerprints
    selection.py              # Retention strategies (BC-3)
    organization.py           # ByDate/ByLocation/InPlace path schemes (BC-4)
    disposition.py            # dupe labeling + flatten + collision (BC-5)
    batch.py                  # validation + atomic execution planning (BC-5/6)
    history.py                # OperationHistory domain service (BC-6)
    undo.py                   # invert + LIFO discipline (BC-6)
    ports.py                  # Protocol interfaces (Fingerprinter, MetadataReader,
                              #   FilesystemGateway, Geocoder, Clock, HistoryStore)
  adapters/                   # ACLs / port implementations
    fs.py                     # FilesystemGateway (BC-8) — sole os.* side-effect site
    exif.py                   # MetadataReader for photos (BC-7 ACL)
    video.py                  # MetadataReader + keyframe sampler for videos (BC-7 ACL)
    fingerprint.py            # ContentFingerprinter (pHash/aHash/histogram) (BC-1/7)
    geocode.py                # Offline reverse geocoder (bundled dataset) (BC-4/7)
    clock.py                  # Wall-clock for timestamps (injectable for determinism)
  infra/
    db.py                     # SQLAlchemy engine/session, SQLite URL from HISTORY_DB_PATH
    models.py                 # ORM tables (§7)
    jobs.py                   # In-process async job manager for Run lifecycle
  config.py                   # Settings (Pydantic Settings) — §10
```

**Side-effect boundary (CONTEXT_MAP §1):** the domain reasons only about *intended* Operations;
the only place real filesystem mutation occurs is `adapters/fs.py` (BC-8). Detection, selection,
organization, disposition, and planning are pure functions of persisted/extracted data.

### 2.3 Run lifecycle (resolves FR-38)

A Run is the pipeline `Scan → Detect → Select → Organize → plan Disposition → Preview →
[on confirm] Execute → record History`, modeled as an asynchronous state machine driven by
`infra/jobs.py`:

```
created → scanning → detecting → planning → previewed
                                               │
                           (POST /runs/{id}/confirm, FR-31)
                                               ▼
                                       confirming → executing → executed
                                                            │
                           (POST /undo/*, FR-33/34)         │
                                     └─────► history updated (append-only)
```

- `previewed` means a complete, validated Operation Batch plan is persisted and **zero** filesystem
  side effects have occurred (FR-30, NFR-5).
- `confirming`/`executing` apply the plan atomically (FR-29) and append one History batch (FR-32).
- Any unrecoverable error transitions to `failed`; a previewed-but-discarded run transitions to
  `discarded` (DB cleanup only, no FS effect).

---

## 3. Conventions

### 3.1 Paths and identifiers (resolves NFR-11, FR-5)

- All paths exchanged over the API are **absolute, OS-native strings**; internally they are
  manipulated with `pathlib.PurePath` / `pathlib.Path` and joined with OS-agnostic operators so
  the same plan is correct on Linux, macOS, and Windows (NFR-11).
- Every Media Item path in a Run is **unique within the run** and **rooted under the Source Tree**
  (FR-5). Rooting is enforced by resolving the path with `Path.resolve()` and asserting it is a
  descendant of the resolved Source Tree root.
- `run_id`, `batch_id`, `group_id` are **UUIDv4** strings (generated by the application; the
  domain accepts an injected ID provider so tests are deterministic — no `Math.random`/`Date.now`
  analogue in the pure domain).

### 3.2 Timestamps (resolves FR-7, A7, A3)

- Capture timestamps are extracted as **naive local civil time** from EXIF `DateTimeOriginal`
  (photos) or container creation time (videos); when an explicit UTC offset is present it is
  applied to derive the local civil date used for `ByDate` bucketing (§8.3).
- File `mtime` fallback (A2/A3) is the filesystem modification time. Missing metadata is
  represented as SQL `NULL` / Pydantic `None` — never fabricated (FR-7 AC2).
- All persisted timestamps (`created_at`, `executed_at`, `undone_at`) are **ISO-8601 UTC** strings
  with `Z` suffix, produced by the injected `Clock` port (deterministic in tests).

### 3.3 Determinism (resolves FR-11, FR-16, NFR-4)

Planning is a pure function of `(inventory, strategy, mode, config)`. Duplicate Groups are keyed by
fingerprint and members are sorted by lexicographic path before any numbering/election, so
identical inputs always yield byte-identical plans regardless of traversal order (NFR-4 AC).

---

## 4. Data Schemas (Pydantic v2)

These types are the contract between the HTTP boundary (`api/`), the domain (`domain/`), and the
ORM (`infra/models.py`). Enums use `str` + `enum.Enum` so they serialize as strings in JSON and
OpenAPI.

### 4.1 Shared enums and value objects

```python
from enum import Enum
from pydantic import BaseModel, Field, ConfigDict


class MediaKind(str, Enum):
    PHOTO = "photo"
    VIDEO = "video"


class RetentionStrategy(str, Enum):
    ORIGINAL = "Original"      # FR-13
    MOST_RECENT = "MostRecent" # FR-14
    LARGEST = "Largest"        # FR-15


class OrganizationMode(str, Enum):
    BY_DATE = "ByDate"         # FR-18
    BY_LOCATION = "ByLocation" # FR-19
    IN_PLACE = "InPlace"       # FR-20 (default)


class DateGranularity(str, Enum):
    YEAR = "year"       # YYYY/
    MONTH = "month"     # YYYY/YYYY-MM/   (default, A7)
    DAY = "day"         # YYYY/YYYY-MM/YYYY-MM-DD/


class RunState(str, Enum):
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


class OperationKind(str, Enum):
    KEEP = "keep"   # no destination; inverse is itself (FR-28 reversibility)
    MOVE = "move"   # source -> destination; inverse is MOVE(destination, source)
    # "rename" from DOMAIN §5 is modeled as MOVE with the same parent directory.


class BatchState(str, Enum):
    EXECUTED = "executed"
    UNDONE = "undone"
    SUPERSEDED = "superseded"  # record retained, never deleted (FR-37)


class GeoLocation(BaseModel):
    """BC-7 value object. Both fields None == metadata absent (FR-7)."""
    model_config = ConfigDict(extra="forbid")
    latitude: float | None = None
    longitude: float | None = None


class MediaItemSummary(BaseModel):
    """Projection of a Media Item for API responses (not a god-object, per CONTEXT_MAP §6)."""
    model_config = ConfigDict(extra="forbid")
    path: str
    media_kind: MediaKind
    size_bytes: int
    capture_date: str | None = None   # ISO-8601 local civil time or None
    geo: GeoLocation = Field(default_factory=GeoLocation)
```

### 4.2 Run configuration (request schema)

```python
class RunConfig(BaseModel):
    """Per-Run options. All have documented defaults (NFR-10 minimal surface)."""
    model_config = ConfigDict(extra="forbid")

    source_trees: list[str] = Field(..., min_length=1,
                                    description="Absolute directories to scan (FR-1).")
    destination_root: str | None = None  # output root; defaults to source_trees[0] (§8.3/§8.4)
    retention_strategy: RetentionStrategy = RetentionStrategy.ORIGINAL   # FR-12
    organization_mode: OrganizationMode = OrganizationMode.IN_PLACE      # FR-17
    date_granularity: DateGranularity = DateGranularity.MONTH            # FR-18, A7
    photo_formats: list[str] = Field(
        default_factory=lambda: ["jpg", "jpeg", "png", "heic", "webp"]
    )                                                                     # FR-3, A12
    video_formats: list[str] = Field(
        default_factory=lambda: ["mp4", "mov", "mkv", "avi", "m4v", "webm"]
    )                                                                     # FR-3, A12
    include_raw: bool = False                                             # FR-3, A12 (opt-in)
    raw_formats: list[str] = Field(
        default_factory=lambda: ["cr2", "nef", "arw", "dng", "rw2"]
    )                                                                     # FR-3, A12
    exclude_dupes_found: bool = True                                      # FR-4, A14
    sidecar_relocation: bool = True                                       # FR-27, A13
    sidecar_formats: list[str] = Field(
        default_factory=lambda: ["xmp", "aae", "on1", "on2", "mie"]
    )                                                                     # FR-27, A13
    dupes_found_dir: str = "dupes-found"                                  # FR-25, A6

    # Detection thresholds (defaults calibrated in §11; configurable for NFR-1/NFR-2 tuning):
    photo_phash_threshold: int = 6       # max Hamming distance for a photo candidate (FR-8)
    photo_ahash_threshold: int = 2       # Stage-2 aHash Hamming gate (FR-8, NFR-1)
    photo_histogram_correlation: float = 0.98  # Stage-2 luminance-histogram Pearson gate (FR-8, NFR-1)
    video_duration_tolerance: float = 0.02  # ±2% duration window for a video candidate (FR-10)
    video_keyframe_match_ratio: float = 0.9  # ≥90% aligned keyframes must match (FR-10)
    video_keyframe_sample_count: int = 10    # keyframes sampled per video (NFR-9 streaming)
    video_color_histogram_correlation: float = 0.95  # min keyframe color-hist correlation (FR-10, NFR-1)
```

### 4.3 Preview (Operation Batch plan) — resolves FR-30

The preview is the validated, **side-effect-free** Operation Batch. It is what `POST /runs`
produces and what `POST /runs/{id}/confirm` consumes unchanged.

```python
class Operation(BaseModel):
    """One intended filesystem action (AG-3 entity)."""
    model_config = ConfigDict(extra="forbid")
    seq: int                            # deterministic plan order (NFR-4)
    kind: OperationKind                 # FR-28
    source: str                         # absolute original path
    destination: str | None = None      # None iff kind == KEEP
    media_kind: MediaKind
    group_id: str | None = None         # set for non-keepers (AG-2)
    dupe_label: str | None = None       # e.g. "dupe-1" (FR-23/24); None for keepers/organize
    is_keeper: bool = False             # exactly one True per group (FR-12)
    # Inverse is always derivable (FR-28); serialized for audit (NFR-12):
    inverse_kind: OperationKind
    inverse_source: str | None = None
    inverse_destination: str | None = None


class DuplicateGroupPreview(BaseModel):
    """One detected group + the elected Keeper + labeled Dupes (AG-2)."""
    model_config = ConfigDict(extra="forbid")
    group_id: str
    fingerprint: str                    # canonical signature string (§8.1)
    member_paths: list[str]             # all members, lexicographically sorted (FR-24)
    keeper_path: str                    # exactly one (FR-12)
    dupes: list[str]                    # non-keepers, each labeled dupe-<n> in plan (FR-23/24)


class RunPreview(BaseModel):
    """The dry-run plan returned at state=previewed (FR-30, NFR-5)."""
    model_config = ConfigDict(extra="forbid")
    run_id: str
    state: RunState
    source_tree: str
    inventory_count: int                # admitted Media Items (FR-2/3/5)
    skipped: list[SkippedItem] = []     # unreadable/unsupported (FR-6, NFR-14)
    groups: list[DuplicateGroupPreview] # zero or more (FR-9)
    operations: list[Operation]         # the validated, collision-free batch (FR-28)
    summary: RunSummary
```

### 4.4 Supporting response models

```python
class SkippedItem(BaseModel):
    model_config = ConfigDict(extra="forbid")
    path: str
    reason: str                         # "unreadable" | "unsupported" | "parse_error" (FR-6)


class RunSummary(BaseModel):
    model_config = ConfigDict(extra="forbid")
    duplicate_groups: int               # |groups| (FR-9)
    dupes_to_quarantine: int            # non-keepers (FR-23)
    keepers: int                        # one per group (FR-12)
    unique_files: int                   # singletons + keepers retained (FR-21)
    moves_planned: int                  # |{op : op.kind == MOVE}| (FR-29)
    sidecars_planned: int               # companion files relocated (FR-27)


class ProgressEvent(BaseModel):
    """SSE/poll payload for long-running phases (FR-39)."""
    model_config = ConfigDict(extra="forbid")
    run_id: str
    phase: RunState                     # scanning | detecting | planning | executing
    current: int                        # items processed in this phase
    total: int | None = None            # known total, else None
    message: str | None = None


class BatchRecord(BaseModel):
    """History entry; substantive fields are immutable (FR-37)."""
    model_config = ConfigDict(extra="forbid")
    batch_id: str
    run_id: str
    seq: int                            # global monotonic LIFO order (FR-33/34)
    state: BatchState
    created_at: str                     # ISO-8601 UTC
    executed_at: str | None = None
    undone_at: str | None = None
    operations: list[Operation]


class Error(BaseModel):
    model_config = ConfigDict(extra="forbid")
    code: str                           # machine-readable, e.g. "lifo_violation"
    message: str                        # human-readable
    details: dict | None = None
```

---

## 5. API Contracts (OpenAPI 3.1 style)

FastAPI auto-generates `GET /openapi.json` and `GET /docs` from the Pydantic models above; the
contracts below are the canonical specification the implementation must satisfy. Every response
that returns data cites the requirements it implements. JSON examples are illustrative but
schema-conformant. The surface is deliberately minimal (NFR-10): only Scan/Detect/Select/Organize
controls, Preview, Confirm, Undo, History.

### 5.1 `GET /health`

Liveness probe (existing in `backend/app.py`).

- **Responses:** `200 OK` → `{"status": "ok"}`.

### 5.2 `POST /runs` — create Run and produce preview (FR-30, FR-38)

Creates a Run, executes `Scan → Detect → Select → Organize → plan Disposition` asynchronously,
and persists a **non-destructive preview** (NFR-5). Returns `202 Accepted` with the initial
state; the client polls `GET /runs/{run_id}` or subscribes to `GET /runs/{run_id}/events` until
`state == previewed` (or `failed`).

- **Request body:** `RunConfig` (§4.2).
- **Responses:**
  - `202 Accepted` → `{"run_id": "f1b0c2e1-9d44-4f7a-a61c-7e3b2c0a1234", "state": "created", "source_tree": "/home/em/Pictures"}`.
  - `400 Bad Request` → `Error` (e.g. `source_tree` is not an existing directory).
  - `403 Forbidden` → `Error` (`source_tree` outside configured `ALLOWED_ROOTS`, §12).
- **Side effects:** DB rows for the Run and (on completion) its plan. **Zero filesystem mutation**
  (FR-30 AC: a snapshot diff before vs. after this call is identical).

```jsonc
// Request
{
  "source_tree": "/home/em/Pictures",
  "retention_strategy": "Original",
  "organization_mode": "ByDate",
  "date_granularity": "month"
}
// 202 Response
{ "run_id": "f1b0c2e1-9d44-4f7a-a61c-7e3b2c0a1234", "state": "created", "source_tree": "/home/em/Pictures" }
```

### 5.3 `GET /runs/{run_id}` — Run status + preview (FR-30, FR-39)

- **Path param:** `run_id` (UUID string).
- **Responses:**
  - `200 OK` → `RunPreview` when `state ∈ {previewed, executing, executed, failed}`, or a
    `ProgressEvent`-compatible status object while in `scanning/detecting/planning`.
  - `404 Not Found` → `Error`.
- **Includes** the full `operations` list and `groups` only once `state == previewed`; earlier
  states return progress counts (FR-39).

### 5.4 `GET /runs/{run_id}/events` — progress stream (FR-39)

- **Responses:** `200 OK` with `Content-Type: text/event-stream`; emits `ProgressEvent` payloads
  as SSE (`data: {...}\n\n`) on phase transitions and every N processed items. The stream closes
  when the Run reaches a terminal state (`previewed`, `executed`, `failed`).
- **Fallback:** clients that cannot consume SSE poll `GET /runs/{run_id}`.

### 5.5 `POST /runs/{run_id}/confirm` — execute (FR-31, FR-29, FR-32)

Destructive relocation (**move**, not copy) occurs only here, after explicit confirmation (A9,
FR-31). The persisted preview plan is re-validated (FR-28), applied atomically (FR-29), and one
History batch is appended (FR-32).

- **Path param:** `run_id`.
- **Request body:** none (the plan is already persisted). A client may send `{}`.
- **Responses:**
  - `200 OK` → `BatchRecord` (`state == executed`) with the applied `operations`.
  - `409 Conflict` → `Error` (`code: not_previewed` if state ≠ `previewed`; `code: validation_failed`
    if pre-execution validation now fails, e.g. the tree changed — FR-28 AC1).
  - `404 Not Found` → `Error`.
- **Atomicity:** if any MOVE fails mid-batch, already-applied ops are rolled back in reverse
  `seq` order via their inverses and the Run transitions to `failed`; History records nothing
  (the batch is all-or-nothing — FR-29, NFR-3).

### 5.6 `GET /runs/{run_id}/report` — skip/unreadable report (FR-6, NFR-14)

- **Responses:** `200 OK` → `{"run_id": "...", "skipped": [ SkippedItem, ... ]}`.

### 5.7 `DELETE /runs/{run_id}` — discard preview (FR-30)

Discards a `previewed`-but-unconfirmed Run. **No filesystem effect** (nothing was moved); only the
DB plan rows are deleted. Refused (`409`) if the Run is already `executed` (use Undo instead).

- **Responses:** `204 No Content`; `409 Conflict` → `Error` (`code: already_executed`).

### 5.8 `POST /undo/last` — undoLast (FR-33, NFR-3)

Inverts and applies the most-recently-executed, not-yet-undone batch (LIFO).

- **Responses:**
  - `200 OK` → `BatchRecord` with `state == undone`.
  - `409 Conflict` → `Error` (`code: history_empty`; `code: external_modification` per FR-35;
    `code: source_path_occupied` per §8.6/NFR-3).

### 5.9 `POST /undo/{batch_id}` — undo specific under LIFO (FR-34)

- **Path param:** `batch_id`.
- **Responses:**
  - `200 OK` → `BatchRecord` (`state == undone`).
  - `409 Conflict` → `Error` (`code: lifo_violation` if `batch_id` is not the latest non-undone
    batch — FR-34 AC; `code: external_modification` per FR-35; `code: source_path_occupied` per
    §8.6/NFR-3).
  - `404 Not Found` → `Error`.

### 5.10 `GET /history` — list batches (FR-32, NFR-12)

- **Query params:** `?limit=100&offset=0&state=executed|undone`.
- **Responses:** `200 OK` → `{"batches": [ BatchRecord, ... ], "total": int}`. Each `BatchRecord`
  includes its `operations`, so an auditor can reconstruct every move and its inverse (NFR-12 AC).

### 5.11 `GET /history/{batch_id}` — batch detail (NFR-12)

- **Responses:** `200 OK` → `BatchRecord`; `404 Not Found` → `Error`.

### 5.12 Compact OpenAPI 3.1 paths object (reference)

```yaml
openapi: 3.1.0
info:
  title: media-organizer2
  version: "0.1.0"
paths:
  /health: { get: { responses: { "200": { description: liveness } } } }
  /runs:
    post:
      requestBody: { required: true, content: { application/json: { schema: { $ref: "#/components/schemas/RunConfig" } } } }
      responses:
        "202": { description: Run created, preview in progress }
        "400": { description: Invalid source_tree }
        "403": { description: source_tree outside ALLOWED_ROOTS }
  /runs/{run_id}:       { get:    { responses: { "200": { description: status or RunPreview }, "404": { description: unknown run } } } }
  /runs/{run_id}/events:{ get:    { responses: { "200": { description: SSE ProgressEvent stream } } } }
  /runs/{run_id}/confirm:{ post:  { responses: { "200": { description: BatchRecord executed }, "409": { description: not previewed / validation_failed } } } }
  /runs/{run_id}/report:{ get:    { responses: { "200": { description: skipped items } } } }
  /runs/{run_id}:       { delete: { responses: { "204": { description: preview discarded }, "409": { description: already_executed } } } }
  /undo/last:           { post:   { responses: { "200": { description: BatchRecord undone }, "409": { description: history_empty | external_modification | source_path_occupied } } } }
  /undo/{batch_id}:     { post:   { responses: { "200": { description: BatchRecord undone }, "409": { description: lifo_violation | external_modification | source_path_occupied }, "404": { description: unknown batch } } } }
  /history:             { get:    { responses: { "200": { description: paginated BatchRecord list } } } }
  /history/{batch_id}:  { get:    { responses: { "200": { description: BatchRecord }, "404": { description: unknown batch } } } }
components:
  schemas:
    RunConfig:      { $ref: "§4.2" }
    RunPreview:     { $ref: "§4.3" }
    Operation:      { $ref: "§4.3" }
    BatchRecord:    { $ref: "§4.4" }
    ProgressEvent:  { $ref: "§4.4" }
    Error:          { $ref: "§4.4" }
```

### 5.13 `GET /media/thumb` — resized thumbnail (FR-40, §13 carve-out)

Server-resized JPEG thumbnail of a local file, for the organizer UI. **Security:** the path must
resolve under a configured `ALLOWED_ROOTS` entry; an empty allowlist is refused. Serves only resized
bytes (never full-size originals), loopback-only (§2.1), with `Cache-Control: private, max-age=300`.

- **Query params:** `path` (absolute local path), `size` (max dimension px; default
  `Settings.thumbnail_size`).
- **Responses:**
  - `200 OK` → `image/jpeg` (resized thumbnail).
  - `403 Forbidden` → `Error` (`code: path_not_allowed` — path outside `ALLOWED_ROOTS`, or
    `ALLOWED_ROOTS` empty).
  - `415 Unsupported Media Type` → `Error` (`code: unsupported` — video / non-image format).
  - `422 Unprocessable Entity` → `Error` (`code: unreadable` — decode failure).

---

## 6. Ports (domain interfaces) — resolves NFR-13

The domain defines `Protocol`s in `domain/ports.py`; adapters implement them. This is the
contract surface the pure domain depends on (upstream of all ACLs in CONTEXT_MAP §4).

```python
from typing import Protocol, Iterable


class ContentFingerprint(Protocol):
    signature: str        # canonical, comparable string (§8.1)
    media_kind: MediaKind


class Fingerprinter(Protocol):            # BC-1/BC-7 boundary
    def fingerprint(self, path: str, media_kind: MediaKind) -> ContentFingerprint: ...


class MetadataReader(Protocol):           # BC-7 ACL (R2/R3/R9)
    def read(self, path: str, media_kind: MediaKind) -> MediaMetadata: ...


class FilesystemGateway(Protocol):        # BC-8 — SOLE side-effect site (R8)
    def move(self, source: str, destination: str) -> None: ...
    def exists(self, path: str) -> bool: ...
    def size(self, path: str) -> int: ...
    def quick_fingerprint(self, path: str) -> str: ...   # size + partial hash, for FR-35


class Geocoder(Protocol):                 # BC-4/BC-7 ACL — offline only (CQ1)
    def reverse(self, latitude: float, longitude: float) -> str | None: ...


class Clock(Protocol):                    # injectable; deterministic in tests
    def now_utc_iso(self) -> str: ...


class HistoryStore(Protocol):             # BC-6 persistence (CQ3)
    def append_batch(self, batch: BatchRecord) -> None: ...
    def latest_executed_batch_id(self) -> str | None: ...
    def mark_undone(self, batch_id: str, at: str) -> None: ...
    def get(self, batch_id: str) -> BatchRecord | None: ...
    def list(self, *, limit: int, offset: int) -> list[BatchRecord]: ...
```

`MediaMetadata` (BC-7 value object returned by `MetadataReader`) carries `capture_date`,
`geo: GeoLocation`, `size_bytes`, and (for video) `duration_seconds`, `width`, `height` — all
nullable so absence is explicit (FR-7).

---

## 7. ORM / Data Models (SQLAlchemy 2.x over SQLite) — resolves CQ3, FR-32/36/37

Operation History persists in **SQLite** (`HISTORY_DB_PATH`, default
`~/.media-organizer/history.db`) because it is transactional (atomic execute FR-29), survives
restarts (FR-36), supports ordered/LIFO queries (FR-33/34), and is auditable (NFR-12). Run plans
(the preview) are persisted in the same DB so `confirm` need not re-scan and the tree cannot
change silently between preview and confirm.

### 7.1 Tables

```python
# infra/models.py  (SQLAlchemy 2.0 declarative)
from sqlalchemy import ForeignKey, Index, UniqueConstraint, text
from sqlalchemy.orm import DeclarativeBase, Mapped, mapped_column


class Base(DeclarativeBase): ...


class RunRow(Base):
    __tablename__ = "runs"
    run_id:          Mapped[str] = mapped_column(primary_key=True)          # UUIDv4
    source_tree:     Mapped[str]
    retention_strategy: Mapped[str]                                         # FR-12
    organization_mode:  Mapped[str]                                         # FR-17
    date_granularity:   Mapped[str]                                         # FR-18
    config_json:     Mapped[str]           # full RunConfig snapshot (NFR-4)
    state:           Mapped[str]           # RunState                       # FR-38
    created_at:      Mapped[str]           # ISO-8601 UTC
    executed_at:     Mapped[str | None]    # set on confirm
    summary_json:    Mapped[str | None]    # RunSummary once previewed
    error_json:      Mapped[str | None]    # failure detail (FR-6/14)


class MediaItemRow(Base):
    __tablename__ = "media_items"
    __table_args__ = (UniqueConstraint("run_id", "path", name="uq_run_path"),)  # FR-5
    item_id:     Mapped[str] = mapped_column(primary_key=True)
    run_id:      Mapped[str] = mapped_column(ForeignKey("runs.run_id", ondelete="CASCADE"))
    path:        Mapped[str]
    media_kind:  Mapped[str]                                                 # FR-2/3
    size_bytes:  Mapped[int]
    mtime:       Mapped[str | None]
    capture_date: Mapped[str | None]                                         # FR-7/A7
    latitude:    Mapped[float | None]
    longitude:   Mapped[float | None]
    width:       Mapped[int | None]
    height:      Mapped[int | None]
    duration_seconds: Mapped[float | None]                                   # videos (FR-10)
    signature:   Mapped[str | None]                                          # §8.1 fingerprint
    readable:    Mapped[bool] = mapped_column(default=True)                   # FR-6
    skip_reason: Mapped[str | None]


class DuplicateGroupRow(Base):
    __tablename__ = "duplicate_groups"
    __table_args__ = (Index("ix_groups_run", "run_id"),)
    group_id:      Mapped[str] = mapped_column(primary_key=True)
    run_id:        Mapped[str] = mapped_column(ForeignKey("runs.run_id", ondelete="CASCADE"))
    signature:     Mapped[str]                                                # shared fingerprint
    keeper_item_id: Mapped[str] = mapped_column(ForeignKey("media_items.item_id"))  # FR-12
    member_count:  Mapped[int]                                                # ≥ 2 (FR-9)


class OperationRow(Base):
    """AG-3 entity. Substantive columns are IMMUTABLE after insert (FR-37); only the
    FK to a batch is backfilled when the plan is confirmed/executed."""
    __tablename__ = "operations"
    __table_args__ = (Index("ix_ops_batch", "batch_id"), Index("ix_ops_run", "run_id"))
    operation_id:      Mapped[str] = mapped_column(primary_key=True)
    run_id:            Mapped[str] = mapped_column(ForeignKey("runs.run_id", ondelete="CASCADE"))
    batch_id:          Mapped[str | None] = mapped_column(ForeignKey("batches.batch_id"))
    seq:               Mapped[int]                                           # NFR-4 order
    group_id:          Mapped[str | None] = mapped_column(ForeignKey("duplicate_groups.group_id"))
    kind:              Mapped[str]                                           # OperationKind
    source:            Mapped[str]
    destination:       Mapped[str | None]
    media_kind:        Mapped[str]
    dupe_label:        Mapped[str | None]                                    # FR-23/24
    is_keeper:         Mapped[bool]
    inverse_kind:      Mapped[str]
    inverse_source:    Mapped[str | None]
    inverse_destination: Mapped[str | None]
    # Undo-safety snapshot captured at execute time (FR-35):
    dest_size_at_exec:        Mapped[int | None]
    dest_fingerprint_at_exec: Mapped[str | None]


class BatchRow(Base):
    """AG-4 entity. One row per executed Operation Batch. `seq` is globally monotonic and
    unique, encoding LIFO order (FR-33/34)."""
    __tablename__ = "batches"
    __table_args__ = (UniqueConstraint("seq", name="uq_batch_seq"),)
    batch_id:    Mapped[str] = mapped_column(primary_key=True)
    run_id:      Mapped[str] = mapped_column(ForeignKey("runs.run_id", ondelete="RESTRICT"))
    seq:         Mapped[int]                                                 # 1, 2, 3, ... (LIFO)
    created_at:  Mapped[str]
    executed_at: Mapped[str | None]
    # `state`/`undone_at` are CACHED projections of undo_events (see below); the events table
    # is the append-only source of truth (FR-37).
    state:       Mapped[str] = mapped_column(default=BatchState.EXECUTED.value)
    undone_at:   Mapped[str | None]


class UndoEventRow(Base):
    """Append-only ledger of undo transitions — makes History truly append-only (FR-37).
    A batch is 'undone' iff a row exists with its batch_id."""
    __tablename__ = "undo_events"
    __table_args__ = (Index("ix_undo_batch", "batch_id"),)
    event_id:   Mapped[int] = mapped_column(primary_key=True, autoincrement=True)
    batch_id:   Mapped[str] = mapped_column(ForeignKey("batches.batch_id", ondelete="RESTRICT"))
    undone_at:  Mapped[str]
```

### 7.2 Integrity rules enforced at this layer

- **Append-only (FR-37):** `batches`, `operations`, and `undo_events` are INSERT-only in the
  application code path. There is no `UPDATE`/`DELETE` on historical `operations` rows ever; the
  only transition is appending an `undo_events` row (and refreshing the cached projection on
  `batches`). A SQLite trigger `tr_no_update_operations` raises on any `UPDATE` of `operations`.
- **LIFO (FR-33/34):** `batches.seq` is `UNIQUE`; the latest executed-and-not-undone batch is
  `max(seq) where not exists undo_events`. `undo(batch_id)` requires
  `batch_id == that latest` else `lifo_violation`.
- **Atomic execute (FR-29):** execute writes the batch + operations inside a single SQLite
  transaction (`BEGIN … COMMIT`); a mid-batch filesystem failure triggers rollback and an
  inverse-rollback of already-applied moves.
- **Undo safety (FR-35):** at execute time, `dest_size_at_exec` and `dest_fingerprint_at_exec`
  are stored; at undo time, the gateway re-reads the destination and compares — mismatch ⇒
  `external_modification`, undo refused, file left intact (FR-35 AC). The gateway additionally
  asserts the original `source` path is still empty before the inverse move; occupancy ⇒
  `source_path_occupied` (§8.6, NFR-3).

---

## 8. Core Algorithms

### 8.1 Content Fingerprinting & Duplicate Detection (BC-1) — resolves FR-8/9/10/11, NFR-1/2/9, A1/A11

**Goal (A1):** resaves/re-encodes ARE duplicates; crops, edits, and burst shots are NOT.
Precision dominates (NFR-1): when in doubt, do **not** flag.

#### 8.1.1 Photo signature

For each photo, compute (via the `Fingerprinter` adapter, streaming-decoded thumbnail):

1. **Normalized luminance thumbnail** — decode, convert to grayscale, resize to 32×32 (area-average).
2. **`phash`** — 64-bit DCT perceptual hash of the 32×32 thumbnail (keep the low-frequency 8×8 of
   the DCT, threshold at the median).
3. **`ahash`** — 64-bit average hash of an 8×8 downsample (spatial-structure guard).
4. **`histogram`** — 64-bin luminance histogram, L1-normalized.
5. **Dimensions** — exact `(width, height)` of the decoded frame.

`signature` (canonical string) = `"ph:{phash};ah:{ahash};dim:{w}x{h};hist:{histogram}"`.

Two photos `a`, `b` are **equivalent** iff **all** hold (two-stage matcher):

- **Stage 1 (candidate):** `a.dim == b.dim` AND `Hamming(a.phash, b.phash) ≤ photo_phash_threshold` (default 6).
- **Stage 2 (confirm):** `Hamming(a.ahash, b.ahash) ≤ photo_ahash_threshold` (default 2) AND
  `histogram_correlation(a, b) ≥ photo_histogram_correlation` (default 0.98).

Rationale tied to requirements: a re-save/re-encode preserves dimensions, pHash, aHash, and
luminance histogram ⇒ confirmed duplicate (FR-8 AC1). A crop changes dimensions ⇒ rejected at
Stage 1 (FR-8 AC2); a color/brightness edit shifts the histogram/pHash ⇒ rejected at Stage 2
(FR-8 AC2). Burst shots are distinct captures — their fine pixel structure differs enough to
exceed the pHash/aHash thresholds ⇒ rejected (FR-8 AC3). The conjunction (all-true) is the
**conservative, high-precision** choice (NFR-1): a candidate that passes Stage 1 but fails Stage 2
is **not** flagged.

#### 8.1.2 Video signature (resolves A11, NFR-9 streaming)

Videos are decoded by **streaming keyframe sampling** — never whole-file buffering (NFR-9). The
`MetadataReader`/`Fingerprinter` adapters decode frames one at a time via **PyAV**'s streaming
iterator (§8.1.5), so peak RSS is bounded by one decoded frame + thumbnails, independent of file
size (NFR-9 AC).

1. Read `duration_seconds`, `width`, `height` from the container.
2. Sample `video_keyframe_sample_count` (default 10) frames at evenly spaced relative timestamps
   `t_i = i/N · duration` for `i ∈ [0, N)`.
3. For each sampled frame, compute the same `phash` as a photo (§8.1.1 step 2). The ordered vector
   `[phash_0 … phash_{N-1}]` is the **keyframe digest**.
4. Compute a coarse **keyframe color-histogram** (per-frame 8-bin-per-channel, averaged) as a
   content-discrimination guard.

`signature` (canonical string) =
`"vid:dur:{duration};n:{N};kf:{phash_0…phash_{N-1}};chist:{color_histogram}"`.

Two videos `a`, `b` are **equivalent** iff **all** hold:

- **Stage 1 (candidate):** `|a.duration − b.duration| / max(a.duration, b.duration) ≤ video_duration_tolerance`
  (default ±2%) AND same sample count `N`.
- **Stage 2 (confirm):** temporally aligned keyframe match — for corresponding index `i`,
  `Hamming(a.kf[i], b.kf[i]) ≤ photo_phash_threshold` for ≥ `video_keyframe_match_ratio` (default
  90%) of the N frames, AND keyframe color-histogram correlation ≥ `video_color_histogram_correlation`
  (default 0.95).

Re-encoded/resaved videos share keyframe content and duration ⇒ confirmed (FR-10 AC). Distinct
videos of the same length fail the keyframe/histogram stage ⇒ rejected. Cross-kind comparison
(photo vs. video) is never attempted (FR-10: detection is Media-Kind-aware).

#### 8.1.3 Group formation (resolves FR-9, FR-11)

1. Bucket items by `(media_kind, signature)`. Singleton buckets ⇒ unique files, no group (FR-9 AC2).
2. Buckets with ≥ 2 members become `DuplicateGroup`s (FR-9 AC1). Membership is keyed by signature,
  not traversal order, so the partition is order-independent (FR-11 AC).
3. Any pair failing Stage 2 confirm never shares a bucket ⇒ they cannot be falsely grouped
  (NFR-1).

#### 8.1.4 Determinism (resolves FR-11)

Within a bucket, members are sorted by `path` ascending before election/labeling, so two runs over
identical content produce identical groups and identical plans (NFR-4 AC).

#### 8.1.5 Media-decode dependency stack (resolves NFR-9 streaming, NFR-11 portability; supports FR-3)

All decoders are **Python-wheel dependencies managed by `uv`** (no external system binary required
for default operation), chosen for cross-OS wheel availability (NFR-11) and frame-at-a-time
streaming (NFR-9):

| Format family | Decoder | `uv` package | Notes |
| ------------- | ------- | ------------ | ----- |
| jpg / png / webp | Pillow | `pillow` | standard photo decode + thumbnail |
| heic | pillow-heif (libheif) | `pillow-heif` | default photo format (FR-3); libheif bundled in the wheel |
| RAW (cr2/nef/arw/dng/rw2) | rawpy (LibRaw) | `rawpy` | **opt-in**, loaded only when `include_raw` (FR-3, A12); LibRaw bundled in the wheel |
| video (mp4/mov/mkv/avi/m4v/webm) | PyAV (FFmpeg libs) | `av` | **streaming keyframe decode** via `av.container` frame iterators (NFR-9); FFmpeg libraries are bundled in the wheel — no separate `ffmpeg` binary |

**Streaming contract (NFR-9):** PyAV yields decoded frames one at a time through its Python
iterator API. The fingerprinter holds at most one decoded frame plus the 32×32 / 8×8 thumbnails in
memory at once, so peak RSS is bounded by a fixed per-frame working set, independent of file size
(NFR-9 AC). The earlier "e.g. `ffmpeg`" phrasing in §8.1.2 is thereby superseded: video decode uses
**PyAV** (`av`), not a spawned `ffmpeg` subprocess — keeping the entire decode stack inside the
`uv`-managed Python environment on all three OSes (NFR-11). If a host lacks a compatible wheel for
`pillow-heif` / `rawpy` / `av`, the affected format is reported as `unsupported` and skipped
(FR-6, NFR-14) rather than aborting the Run. These dependencies are isolated behind the
`Fingerprinter` / `MetadataReader` ports (§6) so the domain stays pure (NFR-13).

### 8.2 Keeper Election (BC-3) — resolves FR-12/13/14/15/16, A2/A3

For each group, members are sorted by `path` ascending first (the final tie-break, FR-16), then the
strategy selects the Keeper as the member **maximizing** a key:

| Strategy | Sort key (keeper = max) | Fallback |
| -------- | ----------------------- | -------- |
| `Original` (FR-13, A2) | earliest capture date (so keeper = **min** capture date) | earliest `mtime`; then min path |
| `MostRecent` (FR-14, A3) | latest capture date (keeper = **max**) | latest `mtime`; then min path |
| `Largest` (FR-15) | greatest `size_bytes` (keeper = **max**) | then earliest capture date; then min path |

**Tie-breaking (FR-16, A2/A3) — reconciled with the table above:** for `Original`/`MostRecent` the
Keeper is elected on capture date (`Original` = earliest, `MostRecent` = latest); when capture date
is absent for the members under comparison, `mtime` is the fallback (`Original` = earliest mtime,
`MostRecent` = latest mtime — A2/A3, **FR-13 AC2**); the final tie-break is lexicographic path
ascending (FR-16 AC). `Largest` elects on greatest `size_bytes`, breaking size ties by earliest
capture date (mtime fallback), then lexicographic path ascending. Note: `size` is **not** a
tie-break for `Original`/`MostRecent` — it has no basis in FR-13/14/16; the table and this prose
state one and only one chain. Exactly one Keeper per group results (FR-12 AC).

### 8.3 Organization path schemes (BC-4) — resolves FR-17/18/19/20/21/22, A7/A8/A10/A15

Applied to **retained files only** (Keepers + unique non-duplicate files) when `mode ≠ InPlace`
(FR-21, A10); Duplicates are always quarantined regardless of mode (FR-20/21). `InPlace` leaves
all retained files where they are (FR-20 AC).

Destination root = `destination_root` (defaults to `source_trees[0]`); organized trees and the
quarantine directory are created beneath it, so paths remain rooted — FR-5. When scanning multiple
`source_trees`, all quarantined dupes and ByDate/ByLocation output go into this single root
(cross-tree duplicates are still detected, since grouping is fingerprint-based).

- **`ByDate` (FR-18, A7):** derive the **local civil date** from `capture_date` (mtime fallback).
  Bucket path:
  - `year` → `<root>/<YYYY>/`
  - `month` (default) → `<root>/<YYYY>/<YYYY>-<MM>/`
  - `day` → `<root>/<YYYY>/<YYYY>-<MM>/<YYYY>-<MM>-<DD>/`
  - `YYYY`/`MM`/`DD` are zero-padded; the date is the recorded local date (no UTC conversion — A7).
  - AC: capture date 2026-03-15, default granularity → `2026/2026-03/` (FR-18 AC).
- **`ByLocation` (FR-19, A8):** reverse-geocode `(lat, lon)` via the offline `Geocoder` to a
  city-level place name; sanitize it to an OS-safe path segment (NFR-11). Files with no GPS →
  `<root>/_unknown_location/` (FR-19 AC2). With GPS → `<root>/<sanitized_place>/` (FR-19 AC1).
- **`InPlace` (FR-20):** retained files keep their exact path (no MOVE op emitted for them).

### 8.4 Disposition & Quarantine (BC-5) — resolves FR-23/24/25/26/27, A4/A6/A13

For each Duplicate Group, in this order:

1. **Dupe numbering (FR-23/24, A4):** sort non-keeper members by `path` ascending; assign
   `dupe-1, dupe-2, …` starting at 1, **per group**, Keeper excluded (FR-24 AC1/AC2).
2. **Flatten relocate (FR-25):** destination directory is `<source_tree>/<dupes_found_dir>/`
   (default `dupes-found/`), with **no** original subdirectory prefix (FR-25 AC).
3. **Quarantine filename grammar (FR-23/26, A6):**
   - Base: `<stem> dupe-<n>.<ext_raw>` (e.g. `IMG_0001 dupe-1.jpg`).
   - `stem` = filename substring before the final `.`; `ext_raw` = substring after the final `.`
     (original case preserved); the token ` dupe-<n>` is inserted **before** the extension.
   - **Collision resolution (FR-26, A6):** if the base name already exists in the quarantine dir
     (either from a prior op in this Run **or** a pre-existing file on disk), append ` (<c>)` before
     the extension with `c` starting at 2 and incrementing until unique **globally across the Run**
     and against the filesystem: `<stem> dupe-<n> (<c>).<ext_raw>`
     (e.g. `IMG_0001 dupe-1 (2).jpg` — FR-26 AC).
4. **Sidecar relocation (FR-27, A13):** for each non-keeper, find companions in the same directory
   with the same `stem` and an extension in `sidecar_formats` (default `.xmp/.aae/...`). When
   `sidecar_relocation == true` (default), emit a MOVE for each sidecar to
   `<quarantine_dir>/<stem> dupe-<n>[ (<c>)].<sidecar_ext>` (FR-27 AC1); when false, only the media
   file is relocated (FR-27 AC2).
5. **Organization-side collision (FR-22, A15):** when two retained files resolve to the same
   destination under `ByDate`/`ByLocation`, disambiguate with the same ` (<c>)` counter on the
   **retained** filename: `<stem> (<c>).<ext_raw>` starting at `c=2`
   (e.g. `IMG_1.jpg` and `IMG_1 (2).jpg` — FR-22 AC). Deterministic because plan order is by `path`.

### 8.5 Operation-Batch integrity & execution (BC-5/6) — resolves FR-28/29, NFR-3/4/15

- **Validation (FR-28):** before any side effect, assert (a) the set of all `destination` paths
  across the batch is duplicate-free (global — FR-26/22, NFR-15), (b) no `destination` collides
  with a pre-existing on-disk path that is not a source being moved-away, (c) every non-KEEP op has
  a well-formed inverse (it does — MOVE inverse is MOVE(dst,src)), and (d) every source is rooted
  under the Source Tree and every destination is rooted under an allowed root (§12). Failure ⇒
  refuse, change nothing (FR-28 AC1).
- **Atomic execution (FR-29):** execute ops in `seq` order via `FilesystemGateway.move`. On any
  exception, apply the inverse of already-applied ops in reverse `seq` order (rollback), transition
  the Run to `failed`, and write **no** History batch — the batch is all-or-nothing (NFR-3). On
  success, append one History batch (FR-32). Same-disk `move` is a single atomic `rename`; the
  gateway falls back to copy+delete only within the same allowed root.
- **Order independence (NFR-15):** because the batch is collision-free and each op's source is
  distinct from every other op's destination, any topological order yields the same final state
  (NFR-15 AC).

### 8.6 Undo & History (BC-6) — resolves FR-30/31/32/33/34/35/36/37, A5/A9

- **Preview-before-execute (FR-30/31, A9, NFR-5):** `POST /runs` only plans; nothing mutates until
  `POST /runs/{id}/confirm` (FR-31 AC).
- **Recording (FR-32):** on successful execute, append a `BatchRow` (`seq = max(seq)+1`) and its
  `OperationRow`s (with inverse + undo-safety snapshot) in one transaction.
- **`undoLast()` (FR-33):** target = batch with `seq = max(seq)` and no `undo_events` row. For each
  of its ops in **reverse** `seq` order, apply the inverse via the gateway; on success append an
  `undo_events` row.
- **`undo(batch_id)` (FR-34):** refuse unless `batch_id == undoLast` target; else proceed as above
  (FR-34 AC).
- **External-modification safety (FR-35):** before inverting a MOVE, recompute the destination's
  `(size, quick_fingerprint)` and compare to `dest_size_at_exec`/`dest_fingerprint_at_exec`. Any
  mismatch ⇒ refuse (`external_modification`), leave the file intact (FR-35 AC).
- **Original-source-path-free safety (NFR-3, FR-35):** a MOVE's inverse is `destination → source`.
  The forward MOVE left the original `source` path empty, so before moving back the gateway asserts
  the original `source` path is **still empty**. If it is now occupied by any file (a realistic case
  between execute and undo — a new capture can land there, and History persists across restarts per
  FR-36), undo is **refused** with `code: source_path_occupied` (sibling to `external_modification`),
  the destination file is left intact, and no `undo_events` row is appended. Undo therefore never
  overwrites a file it did not create, closing the final gap in the NFR-3 reversibility guarantee.
- **Persistence (FR-36):** History lives in SQLite on disk; after a process restart,
  `undoLast()` reads from the DB and still inverts the last batch (FR-36 AC).
- **Append-only integrity (FR-37):** undone batches remain in `batches`/`operations`; their undone
  status is recorded only by appending `undo_events`. No historical row is edited or deleted
  (FR-37 AC).

---

## 9. Run Orchestration (resolves FR-38, FR-39)

`infra/jobs.py` drives one Run as an `asyncio.Task`:

1. **Scan (FR-1/2/3/4/5/6):** recursive walk under `source_tree`; admit `photo_formats` ∪
   `video_formats` ∪ (optionally) `raw_formats`; skip `dupes_found_dir` when `exclude_dupes_found`
   (FR-4); record unreadable files as `SkippedItem` (FR-6). Symlinks are dereferenced via
   `Path.resolve()` before the rooting check (§3.1/§12): a symlink whose real target escapes
   `source_tree` is skipped as `unsupported` (FR-6, NFR-11), and symlink loops are bounded by
   tracking visited real paths so the walk terminates (NFR-14). Emit `ProgressEvent(phase=scanning)`.
2. **Extract metadata (FR-7):** per item, `MetadataReader.read` → capture date / geo / size /
   dimensions / duration. Emit `ProgressEvent(phase=detecting)` after fingerprinting.
3. **Detect (FR-8/9/10/11):** fingerprint all items, bucket, form groups.
4. **Select (FR-12–16):** elect Keeper per group.
5. **Organize + plan Disposition (FR-17–27):** compute retained-file destinations (mode-dependent)
   and dupe quarantine targets; emit `Operation`s with labels, numbering, collision resolution,
   and sidecar moves.
6. **Validate + persist preview (FR-28/30):** validate the batch, persist `RunRow`/groups/ops,
   set `state = previewed`. Emit a final `ProgressEvent`.
7. **[on confirm] Execute + record (FR-29/31/32):** `POST /runs/{id}/confirm` triggers atomic
   execute and History append.

Each phase transition and every N-th item emits a `ProgressEvent`, satisfying FR-39 AC (a caller
can observe the active phase and that it has not stalled).

---

## 10. Configuration (resolves NFR-10, A12)

`backend/config.py` uses Pydantic Settings, loaded from environment / `.env` (never committed —
`.gitignore`). Defaults implement A12 and NFR-10.

| Setting | Default | Purpose / Requirement |
| ------- | ------- | --------------------- |
| `HISTORY_DB_PATH` | `~/.media-organizer/history.db` | SQLite history (CQ3, FR-36) |
| `ALLOWED_ROOTS` | `[]` (must be set in production) | Path allowlist (§12, NFR-11) |
| `DEFAULT_PHOTO_FORMATS` | `jpg,jpeg,png,heic,webp` | FR-3/A12 |
| `DEFAULT_VIDEO_FORMATS` | `mp4,mov,mkv,avi,m4v,webm` | FR-3/A12 |
| `DEFAULT_RAW_FORMATS` | `cr2,nef,arw,dng,rw2` | FR-3/A12 (opt-in) |
| `INCLUDE_RAW_DEFAULT` | `false` | A12 |
| `SIDECAR_FORMATS` | `xmp,aae,on1,on2,mie` | FR-27/A13 |
| `SIDECAR_RELOCATION_DEFAULT` | `true` | A13 |
| `PHOTO_PHASH_THRESHOLD` | `6` | NFR-1/NFR-2 tuning |
| `PHOTO_AHASH_THRESHOLD` | `2` | NFR-1/NFR-2 tuning (Stage-2 gate) |
| `PHOTO_HISTOGRAM_CORRELATION` | `0.98` | NFR-1/NFR-2 tuning (Stage-2 gate) |
| `VIDEO_DURATION_TOLERANCE` | `0.02` | NFR-1/NFR-2 tuning |
| `VIDEO_KEYFRAME_MATCH_RATIO` | `0.9` | NFR-1/NFR-2 tuning |
| `VIDEO_COLOR_HISTOGRAM_CORRELATION` | `0.95` | NFR-1/NFR-2 tuning (Stage-2 gate) |
| `VIDEO_KEYFRAME_SAMPLE_COUNT` | `10` | NFR-9 streaming |
| `PROGRESS_EMIT_EVERY` | `50` | FR-39 cadence |

Run-level overrides come via `RunConfig` (§4.2); server-level defaults come from Settings.

---

## 11. Performance Calibration (resolves NFR-8, NFR-9)

NFR-8/NFR-9 targets are **provisional** per REQUIREMENTS §5; this section fixes the reference and
the calibration harness so they become testable.

- **Reference machine:** x86-64, 8 physical cores, 16 GiB RAM, NVMe SSD, Python 3.12, default
  `uv`-managed deps. (Record actual CPU model in the ADR.)
- **Reference corpus (NFR-8):** `tests/fixtures/reference_corpus/` with exactly **10 000 Media
  Items** — a documented mix of photos (incl. HEIC/WebP) and videos (incl. MKV/HEVC), containing
  (a) known-true duplicate pairs — **resaves and re-encodes that preserve the original pixel
  dimensions (no resize/crop)**, so the exact-dimension Stage-1 gate (§8.1.1) admits them and NFR-2
  recall is demonstrably met; (b) known-distinct near-misses (crops, edits, burst shots); and
  (c) large videos (≥ 2 GiB) for NFR-9.
- **NFR-8 target:** end-to-end Scan+Detect wall-clock ≤ **10 minutes** on the reference
  machine/corpus. Measured by `make perf-nfr8` (a pytest-benchmark-style harness over the corpus).
- **NFR-9 target:** peak RSS while fingerprinting the largest video ≤ **512 MiB**, independent of
  file size (verified by sampling `resource.getrusage` during keyframe streaming).
- **NFR-1/NFR-2 calibration:** `make perf-precision` runs the two-stage matcher over corpus
  subsets (a)/(b); it asserts precision ≥ 99.9 % with **zero** false positives on subset (b), and
  recall ≥ 95 % on subset (a). The calibrated tunables are exactly `PHOTO_PHASH_THRESHOLD`,
  `PHOTO_AHASH_THRESHOLD`, `PHOTO_HISTOGRAM_CORRELATION`, `VIDEO_DURATION_TOLERANCE`,
  `VIDEO_KEYFRAME_MATCH_RATIO`, and `VIDEO_COLOR_HISTOGRAM_CORRELATION` — all surfaced as config in
  §4.2/§10 and tuned here; the §10 values are the calibrated defaults.

---

## 12. Security & Safety (resolves NFR-5/7, FR-28/31/35)

- **No side effects before confirm (NFR-5, FR-31):** the only mutating endpoint is
  `POST /runs/{id}/confirm`; `POST /runs` is a pure plan. Verified by a snapshot-diff test.
- **Path allowlist (`ALLOWED_ROOTS`):** `source_tree` and every computed `destination` must resolve
  under a configured root. Requests outside the allowlist ⇒ `403`. This prevents the
  filesystem-operating service from touching arbitrary paths (e.g. `/etc`, `..` escapes).
- **Rooting invariant (FR-5):** every Media Item path resolves under `source_tree`; quarantine and
  organization destinations resolve under `source_tree` (default) or an allowed root.
- **Loopback-only binding (NFR-7, §2.1):** the HTTP server binds `127.0.0.1`/`[::1]` only; there is
  no authentication layer, so loopback binding **is** the access-control boundary. Because binding
  is loopback, disclosing absolute local paths in `RunPreview` / report / `Error` payloads (§4/§5)
  is acceptable — only the local user who owns the Source Tree can reach the service. No path
  redaction is performed.
- **Local-only data (NFR-7):** media content and metadata never leave the machine. The only
  external-capable component is the geocoder, which is **bundled offline** (no network call) — so
  there is no egress of content, metadata, or paths. A test asserts no outbound sockets are opened
  during a full Run (NFR-7 AC).
- **Thumbnail serving (FR-40, §13 carve-out):** `GET /media/thumb` serves only server-**resized**
  JPEGs (never original bytes) of files that resolve under a non-empty `ALLOWED_ROOTS`; an empty
  allowlist is refused (`403`). Reachable only over loopback (above). `Cache-Control: private,
  max-age=300`. This is the sole pixel-serving surface and exists only to support the local UI.
- **Atomicity & reversibility (NFR-3, FR-29/35):** batches are validated collision-free and
  invertible; execute is transactional with rollback; undo verifies the undo-safety fingerprint
  before reverting (FR-35).
- **No secrets in code (per `CLAUDE.md`):** `HISTORY_DB_PATH` and `ALLOWED_ROOTS` are the only
  configuration; no API keys, tokens, or credentials exist in this design. `.env` is git-ignored.
- **Robustness (NFR-14, FR-6):** unreadable/corrupt/unsupported items are reported and skipped;
  they never abort the Run.

---

## 13. Negative Requirements Enforcement (resolves REQUIREMENTS §6)

To keep later stages compliant, the following are explicitly **out of scope** and must not appear:

- **No media viewing/gallery as a *domain* concern** — detection, history, and the API return paths
  and metadata only. **Carve-out (FR-40):** a single allowlisted, loopback-only `GET /media/thumb`
  endpoint serves server-**resized** thumbnails of files under `ALLOWED_ROOTS` for the local
  organizer UI; it never serves full-size/original bytes or paths outside the allowlist.
- **No editing/transcoding/resizing/format conversion** — moves and renames only; the decoder is
  used solely to compute fingerprints and read metadata, never to write media.
- **No cloud sync/backup/sharing** and **no device import** — the library pre-exists on local disk.
- **No general cataloging/search/tagging** beyond what detection + date/location organization
  require (no free-text search, no tag CRUD).
- **No visual-similarity ("looks alike") search** — equivalence is content-equivalence via the
  two-stage matcher (A1), not soft visual similarity.

---

## 14. Requirements Coverage Matrix

Every `FR-x` / `NFR-x` is implemented by ≥ 1 section above.

| Req | Implemented in | Req | Implemented in |
| --- | -------------- | --- | -------------- |
| FR-1 | §9 step 1 (Scan recursive walk) | FR-30 | §5.2/§5.7/§8.6 (preview, discard, no side effects) |
| FR-2 | §9 step 1 (format admission) | FR-31 | §5.5/§8.6 (confirm before move) |
| FR-3 | §4.2 `RunConfig`, §10 defaults (A12) | FR-32 | §5.5/§7/§8.6 (record batch) |
| FR-4 | §4.2 `exclude_dupes_found`, §9 | FR-33 | §5.8/§8.6 (`undoLast`) |
| FR-5 | §3.1, §7 `uq_run_path` | FR-34 | §5.9/§8.6 (`undo` LIFO) |
| FR-6 | §4.4 `SkippedItem`, §5.6, §9 | FR-35 | §7.1/§8.6 (fingerprint safety) |
| FR-7 | §3.2, §6 `MetadataReader`, §7 | FR-36 | §7 (SQLite persistence) |
| FR-8 | §8.1.1/8.1.3 (two-stage matcher) | FR-37 | §7.1/§7.2 (append-only) |
| FR-9 | §8.1.3 (group formation) | FR-38 | §2.3, §9 (orchestration) |
| FR-10 | §8.1.2 (video signature) | FR-39 | §5.4, §9 (`ProgressEvent`) |
| FR-40 | §5.13 (thumbnail preview, organizer UI) | | |
| FR-11 | §8.1.4, §3.3 (determinism) | NFR-1 | §8.1 (precision matcher), §11 |
| FR-12 | §8.2 (one Keeper) | NFR-2 | §8.1, §11 (recall ≥ 95 %) |
| FR-13 | §8.2 (`Original`) | NFR-3 | §8.5/§8.6 (reversibility) |
| FR-14 | §8.2 (`MostRecent`) | NFR-4 | §3.3, §8.1.4 (deterministic plans) |
| FR-15 | §8.2 (`Largest`) | NFR-5 | §5.2, §12 (no side effects pre-confirm) |
| FR-16 | §8.2 (tie-break) | NFR-6 | §8.3/§6 (offline geocoder) |
| FR-17 | §4.2, §8.3 (modes) | NFR-7 | §6/§12 (local-only) |
| FR-18 | §8.3 (`ByDate`, A7) | NFR-8 | §11 (10 k ≤ 10 min) |
| FR-19 | §8.3 (`ByLocation`, A8) | NFR-9 | §8.1.2 (streaming, bounded RSS) |
| FR-20 | §8.3 (`InPlace`) | NFR-10 | §5 (minimal surface), §10 |
| FR-21 | §8.3 (organize retained) | NFR-11 | §3.1, §12 (OS-agnostic paths) |
| FR-22 | §8.4 step 5 (org collision) | NFR-12 | §5.10/§7 (audit records) |
| FR-23 | §8.4 step 1 (label) | NFR-13 | §2.2/§6 (ports/ACLs) |
| FR-24 | §8.4 step 1 (numbering, A4) | NFR-14 | §9/§12 (non-aborting) |
| FR-25 | §8.4 step 2 (flatten) | NFR-15 | §8.5 (global collision-free) |
| FR-26 | §8.4 step 3 (quarantine collision) | | |
| FR-27 | §8.4 step 4 (sidecars, A13) | | |
| FR-28 | §8.5 (validation) | | |
| FR-29 | §8.5 (atomic execute) | | |

**Coverage check:** all 39 FRs and all 15 NFRs are mapped to ≥ 1 implementing section; all eight
deferred items from REQUIREMENTS §8 are resolved in §1.1 with concrete decisions (no placeholders);
all `A1–A15` assumptions are operationalized (A1/A11 §8.1, A2/A3 §8.2, A4 §8.4, A5 §8.6, A6 §8.4,
A7 §8.3, A8 §8.3, A9 §8.6, A10 §8.3, A12 §4.2/§10, A13 §8.4, A14 §4.2, A15 §8.4).

---

*Next stage: `make review` runs the gatekeeper prompt (`prompts/p3_review.txt`) over this file
against `REQUIREMENTS.md`. On `VERDICT: PASS`, `make code` implements the design above and
`make tests` derives the suite from the FR/NFR acceptance criteria.*
