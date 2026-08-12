# REQUIREMENTS.md — Media Organizer

> Stage 2 artifact (SDD requirements). Consumes `docs/00-domain/DOMAIN.md` and
> `docs/00-domain/CONTEXT_MAP.md`. Produces testable, traceable **Functional Requirements
> (`FR-x`)** and **Non-Functional Requirements (`NFR-x`)**, each tied back to its originating
> sub-domain (`SD-x`) and Bounded Context (`BC-x`).
>
> **Dominant quality attribute: precision / safety.** It is far worse to quarantine a unique
> memory than to keep a redundant one (DOMAIN §1). Every destructive requirement is therefore
> paired with a preview, a confirm, and a reversible Undo.

---

## 1. Purpose & Inputs

Derive the system's externally observable, verifiable behavior from the domain model — without
prescribing algorithms, libraries, data formats, or UI (those belong to `02-spec` / `04-design`).
Each requirement below is **atomic**, **testable**, and **traceable** to a sub-domain and to the
raw idea in `raw_idea.txt`.

- **In scope:** recursive duplicate detection (photos **and** videos) under a high-precision
  methodology; keeper election (`Original` / `MostRecent` / `Largest`); organization of retained
  files (`ByDate` / `ByLocation` / `InPlace`); `dupe-[n]` labeling; flatten-relocation of
  duplicates into `dupes-found/`; a reversible Undo function.
- **Out of scope:** see §6 (mirrors DOMAIN §1.1).

---

## 2. How to Read This Document

- **`FR-x`** = Functional Requirement (behavior the system must exhibit).
- **`NFR-x`** = Non-Functional Requirement (quality attribute / constraint with a measurable target).
- **Origin** = the originating sub-domain (`SD-x`) and Bounded Context (`BC-x`) from DOMAIN §2 /
  CONTEXT_MAP §2. Every requirement carries exactly the IDs it is derived from.
- **AC** = Acceptance Criterion. Written in compact **Given / When / Then** form or as a falsifiable
  statement. An requirement is satisfied only when **all** its ACs pass.
- **Resolves** = the `DOMAIN.md §7` Open Question(s) this requirement closes (so the requirement
  is testable rather than ambiguous).

Requirement IDs are stable and must not be renumbered; downstream `02-spec` / tests cite them
verbatim.

---

## 3. Resolved Assumptions (BA decisions on Open Questions)

DOMAIN §7 flags business-logic gaps that **block testability**. A requirement whose meaning is
undefined cannot be tested, so the following decisions are recorded as **binding assumptions**
for this stage. Each is reversible only via spec change with traceability.

| ID | Open Q | Decision (the "what") | Tech deferred to | Affects |
| -- | ------ | --------------------- | ---------------- | ------- |
| **A1** | Q1 | A **Duplicate** = perceptually/content-equivalent files: resaves and re-encoding (same pixels/frames, different bytes) **are** duplicates; crops, edits, and distinct-but-similar scenes (burst shots) are **not**. (Interpretation (b).) | Exact signature → SPEC/SD-1 | SD-1, FR-8 |
| **A2** | Q2 | **`Original`** = the group member with the **earliest capture date** (file mtime fallback when capture date absent). | — | SD-3, FR-13 |
| **A3** | Q3 | Recency uses **capture date** when present, **file mtime** as fallback. | — | SD-3, FR-14 |
| **A4** | Q4 | `dupe-[n]` numbering is **per Duplicate Group**, starting at 1, in **ascending lexicographic order of the member's original path**; the Keeper is excluded. | — | SD-5, FR-24 |
| **A5** | Q7 | Undo granularity is **per Run (LIFO)**: `undoLast()` inverts the most-recent batch; `undo(batchId)` is allowed only under **LIFO discipline**. **Externally-modified** files refuse Undo (non-destructive). History **persists across restarts**. | History storage medium → SPEC/ADR (CQ3) | SD-6, FR-33–36 |
| **A6** | Q8 | Quarantine destinations are **globally unique across the whole Run** and against pre-existing files; collisions resolved by a disambiguating counter before the extension. | — | SD-5, FR-26 |
| **A7** | Q5 | `ByDate` default granularity = **`YYYY/YYYY-MM/`** (also offers `YYYY/` and `YYYY/YYYY-MM/YYYY-MM-DD/`); timestamp = capture date, mtime fallback. | Timezone handling → SPEC | SD-4, FR-18 |
| **A8** | Q6 | `ByLocation` buckets by **reverse-geocoded place name (city-level default)**; files lacking GPS → a clearly-named **unknown-location** bucket. | Geocoder source / offline → ADR (CQ1) | SD-4, FR-19 |
| **A9** | Q9 | A Run is **non-destructive until confirmed**: it first emits a **preview** (dry-run plan); relocation is **move** (not copy) and happens **only after explicit confirm**. | — | SD-5/6, FR-30/31 |
| **A10** | Q10/Q14 | Organization applies to **all retained files** (Keepers + unique non-duplicate files) when mode ≠ `InPlace`; Duplicates are **always** quarantined regardless of mode. `InPlace` moves nothing except dupes. | — | SD-4, FR-20/21 |
| **A11** | Q11 | Video equivalence uses **keyframe/container/perceptual** signatures (not full byte comparison) so re-encoded/resaved videos are detected. | Method → SPEC/SD-1 | SD-1, FR-10 |
| **A12** | Q12 | Default Supported Formats: photos `jpg/jpeg/png/heic/webp`; videos `mp4/mov/mkv/avi/m4v/webm`. Camera RAW (`cr2/nef/arw/dng/rw2`) is **opt-in**, off by default. Set is configurable. | — | SD-2, FR-3 |
| **A13** | Q13 | A duplicate's **sidecar/companion files** (e.g. `.xmp`, same-stem companions) are **relocated together** with it by default (configurable). | — | SD-5, FR-27 |
| **A14** | Q15 | The Scan **excludes `dupes-found/`** by default so re-runs do not reprocess quarantined duplicates; detection is otherwise stateless across runs. | — | SD-2, FR-4 |
| **A15** | Q17 | Organization destination collisions (two retained files → same `ByDate`/`ByLocation` path) are resolved by a **deterministic disambiguating counter**. | — | SD-4/AG-3, FR-22 |

**Deferred to SPEC / ADR** (do **not** block functional testability): Q16 deployment/interface
model, CQ1 BC-7 locality, CQ2 single-vs-split services, CQ3 history store, CQ4 filesystem-context
semantics — see §8.

---

## 4. Functional Requirements

### 4.1 SD-2 · Scanning & Cataloging (BC-2)

**FR-1 — Recursive Scan** *(origin: SD-2 / BC-2)*
The system shall recursively traverse one or more Source Trees (`source_trees`) and enumerate every
candidate Media Item (photo or video file) beneath them; duplicate detection works **across** all
listed trees.
- **AC1:** Given a Source Tree containing files nested N directories deep, When a Scan is run,
  Then every file at every depth is enumerated.
- **AC2:** Given an empty Source Tree, When a Scan is run, Then the inventory is empty and no error
  is raised.
- **AC3:** Given two Source Trees each containing a copy of the same photo, When a Scan is run,
  Then exactly one Duplicate Group spanning both trees is produced.

**FR-2 — Supported-Format Admission** *(origin: SD-2 / BC-2; AG-1 invariant)*
The system shall admit only Supported Formats into the inventory; unsupported files shall be
**ignored** (not treated as errors).
- **AC:** Given a tree containing a `.txt` and a `.pdf` alongside `.jpg`/`.mp4`, When scanned, Then
  the `.txt`/`.pdf` are excluded from the inventory and the run does not error.

**FR-3 — Supported-Format Set** *(origin: SD-2 / BC-2; resolves A12)*
The default Supported-Format set shall be photos `jpg, jpeg, png, heic, webp` and videos
`mp4, mov, mkv, avi, m4v, webm`; camera RAW (`cr2, nef, arw, dng, rw2`) shall be opt-in (off by
default). The set is configurable.
- **AC1:** Given defaults, a `.heic` photo and a `.mov` video are admitted; a `.cr2` is not.
- **AC2:** Given RAW enabled, a `.cr2` is admitted.

**FR-4 — Exclude Quarantine Output** *(origin: SD-2 / BC-2; resolves A14)*
By default the Scan shall exclude the Dupes-Found Directory (`dupes-found/`) so re-runs do not
re-process already-quarantined files.
- **AC:** Given a tree containing `dupes-found/` with prior quarantined files, When a Scan is run,
  Then none of those files appear in the inventory.

**FR-5 — Inventory Identity & Uniqueness** *(origin: SD-2 / BC-2; AG-1 invariant)*
Each Scan Run shall yield a stable inventory in which every Media Item path is **unique within the
run** and **rooted under the Source Tree**.
- **AC:** Given any tree, When enumerated, Then no two inventory entries share a path and every
  entry's path is a descendant of the Source Tree root.

**FR-6 — Unreadable-File Robustness** *(origin: SD-2 / BC-2)*
Files that cannot be read or parsed shall be **reported and skipped**; they shall not abort the Run.
- **AC:** Given a tree containing one corrupt/unreadable file among valid ones, When scanned, Then
  the unreadable file is listed in a per-run report and the remaining items are enumerated normally.

### 4.2 SD-7 · Metadata Extraction (BC-7)

**FR-7 — Metadata Capture** *(origin: SD-7 / BC-7; resolves A2/A3/A7 basis)*
For each Media Item the system shall extract, **when present**: capture date/time (EXIF or video
container), geographic coordinates (EXIF GPS / video metadata), and file size. Missing metadata
shall be represented as **absent**, never fabricated.
- **AC1:** Given a JPEG with EXIF capture date and GPS, Then both are extracted.
- **AC2:** Given a file with no EXIF, Then capture date/geo are recorded absent and size is still
  captured.

### 4.3 SD-1 · Duplicate Detection — CORE (BC-1)

**FR-8 — Duplicate Definition** *(origin: SD-1 / BC-1; resolves A1)*
Two Media Items shall be deemed duplicates **iff** they represent the same visual content: resaves
and re-encoding (same pixels/frames, different bytes) count as duplicates; crops, edits, and
distinct-but-similar scenes (burst shots) shall **not**.
- **AC1:** Given a photo and a re-saved/re-encoded copy of it, Then they are duplicates.
- **AC2:** Given a photo and a cropped or color-edited variant, Then they are **not** duplicates.
- **AC3:** Given two burst shots of the same scene (distinct captures), Then they are **not**
  duplicates.

**FR-9 — Duplicate-Group Formation** *(origin: SD-1 / BC-1; AG-2 invariant)*
The system shall partition duplicates into Duplicate Groups, each containing **≥ 2**
content-equivalent Media Items; singleton (unique) files form no group.
- **AC1:** Given 3 mutually-equivalent photos and 1 unique photo, Then exactly one Duplicate Group
  of size 3 is produced and the unique file is in no group.
- **AC2:** Given a set of files that are all pairwise distinct, Then zero groups are produced.

**FR-10 — Media-Kind-Aware Detection** *(origin: SD-1 / BC-1; resolves A11)*
Detection shall apply a Media-Kind-appropriate method: photos compared on image content; videos
compared on keyframe/container/perceptual signatures so that re-encoded/resaved videos are detected
**without** requiring byte-identity.
- **AC:** Given an `.mp4` and a re-encoded `.mkv` of the same source video, Then they are detected
  as duplicates.

**FR-11 — Deterministic Detection** *(origin: SD-1 / BC-1)*
Given the same Scan Run input (identical file set and contents), detection shall produce the same
Duplicate Groups regardless of traversal order.
- **AC:** Given the same inventory enumerated in two different orders, Then the resulting groups are
  identical (same membership).

### 4.4 SD-3 · Selection & Retention (BC-3)

**FR-12 — Keeper Election Strategies** *(origin: SD-3 / BC-3; AG-2 invariant)*
For each Duplicate Group the system shall elect **exactly one** Keeper according to a selectable
Retention Strategy: `Original`, `MostRecent`, or `Largest`.
- **AC:** Given a group of size k under any strategy, Then exactly one member is Keeper and the
  other k−1 are Dupes.

**FR-13 — `Original` Semantics** *(origin: SD-3 / BC-3; resolves A2)*
`Original` shall elect the member with the **earliest capture date** (file mtime fallback when
capture date is absent).
- **AC1:** Given members with distinct capture dates, Then the earliest-dated member is Keeper.
- **AC2:** Given members with no capture dates but distinct mtimes, Then the earliest-mtime member
  is Keeper.

**FR-14 — `MostRecent` Semantics** *(origin: SD-3 / BC-3; resolves A3)*
`MostRecent` shall elect the member with the **latest capture date** (mtime fallback).
- **AC:** Given members with distinct capture dates, Then the latest-dated member is Keeper.

**FR-15 — `Largest` Semantics** *(origin: SD-3 / BC-3)*
`Largest` shall elect the member with the **greatest file size**.
- **AC:** Given members with distinct sizes, Then the largest-bytes member is Keeper.

**FR-16 — Deterministic Tie-Breaking** *(origin: SD-3 / BC-3)*
All strategies shall resolve ties deterministically: by capture date, then by lexicographic path
ascending.
- **AC:** Given two otherwise-equal members differing only in path `a/z.jpg` vs `a/b.jpg`, Then the
  lexicographically smaller path is chosen consistently.

### 4.5 SD-4 · Organization & Arrangement (BC-4)

**FR-17 — Organization Modes** *(origin: SD-4 / BC-4)*
The system shall place retained files according to a selectable Organization Mode: `ByDate`,
`ByLocation`, or `InPlace` (default).
- **AC:** Each of the three modes is selectable and produces the behavior defined in FR-18/19/20.

**FR-18 — `ByDate` Bucketing** *(origin: SD-4 / BC-4; resolves A7)*
`ByDate` shall place retained files into a `YYYY/YYYY-MM/` directory structure (default) derived
from capture date (mtime fallback); `YYYY/` and `YYYY/YYYY-MM/YYYY-MM-DD/` are alternative
granularities.
- **AC:** Given a retained file with capture date 2026-03-15 and default granularity, Then its
  destination bucket is `2026/2026-03/`.

**FR-19 — `ByLocation` Bucketing** *(origin: SD-4 / BC-4; resolves A8)*
`ByLocation` shall place retained files into directories derived from reverse-geocoded place names
(city-level by default); files lacking GPS shall go to a clearly-named **unknown-location** bucket.
- **AC1:** Given a retained file with GPS coordinates, Then it is placed under a place-name bucket.
- **AC2:** Given a retained file with no GPS, Then it is placed under the unknown-location bucket.

**FR-20 — `InPlace` Semantics** *(origin: SD-4 / BC-4; resolves A10)*
`InPlace` shall leave **all retained files** in their existing locations; only Duplicates are
relocated.
- **AC:** Given `InPlace` mode and a group with Keeper K and Dupe D, Then K is not moved and D is
  relocated to `dupes-found/`.

**FR-21 — Organization Scope** *(origin: SD-4 / BC-4; resolves A10/A14-of-scope)*
When mode ≠ `InPlace`, Organization shall apply to **all retained files** (elected Keepers **and**
unique non-duplicate files); Duplicates are **always** quarantined regardless of mode.
- **AC:** Given `ByDate` mode and a unique (non-duplicate) file with capture date 2026-03-15, Then
  that file is moved into `2026/2026-03/`.

**FR-22 — Organization Collision Resolution** *(origin: SD-4 / BC-4, AG-3; resolves A15)*
When two retained files resolve to the same destination path under `ByDate`/`ByLocation`, the system
shall disambiguate **deterministically** (e.g., append a counter before the extension) so every
destination is unique.
- **AC:** Given two distinct retained files `IMG_1.jpg` and `IMG_1.jpg` (different source folders)
  both bucketed to `2026/2026-03/`, Then their destinations differ (e.g., `IMG_1.jpg` and
  `IMG_1 (2).jpg`).

### 4.6 SD-5 · Disposition & Quarantine (BC-5)

**FR-23 — Dupe Labeling** *(origin: SD-5 / BC-5; AG-2)*
Each non-keeper shall be labeled with a Dupe Identifier `dupe-<n>` where `<n>` is an Increment
Number.
- **AC:** Given a Dupe, Then its relocated filename contains the token `dupe-<n>`.

**FR-24 — Dupe Numbering Scope & Order** *(origin: SD-5 / BC-5; resolves A4)*
The Increment Number shall be assigned **per Duplicate Group**, starting at 1, in ascending
lexicographic order of the member's original path; the Keeper is excluded.
- **AC1:** Given a group of 3 (paths `c.jpg`, `a.jpg`, `b.jpg`) where `a.jpg` is Keeper, Then the
  Dupes are numbered `b.jpg → dupe-1`, `c.jpg → dupe-2`.
- **AC2:** Given two separate groups each with 2 members, Then each group independently contains a
  `dupe-1`.

**FR-25 — Flatten Relocation** *(origin: SD-5 / BC-5)*
Each non-keeper shall be relocated into the Dupes-Found Directory (`dupes-found/`) **without**
preserving its original subdirectory structure (flattened).
- **AC:** Given a Dupe at `sub/dir/photo.jpg`, When relocated, Then it resides directly under
  `dupes-found/` with no `sub/dir/` prefix.

**FR-26 — Quarantine Collision Resolution** *(origin: SD-5 / BC-5, AG-3; resolves A6)*
Destination filenames inside `dupes-found/` shall be **globally unique across the entire Run** and
against pre-existing files; collisions shall be resolved by appending a disambiguating counter
before the extension.
- **AC:** Given two Dupes from different groups that would both flatten to `dupes-found/IMG_1 dupe-1.jpg`,
  Then the second is written to a distinct path (e.g., `IMG_1 dupe-1 (2).jpg`).

**FR-27 — Sidecar Relocation** *(origin: SD-5 / BC-5; resolves A13)*
A non-keeper's companion/sidecar files (e.g., `.xmp`, same-stem companions) shall be relocated
**together** with it by default; behavior is configurable.
- **AC1:** Given a Dupe `photo.jpg` with sidecar `photo.xmp` and sidecar-relocation enabled, Then
  both are relocated into `dupes-found/`.
- **AC2:** Given sidecar-relocation disabled, Then only `photo.jpg` is relocated.

### 4.7 AG-3 · Operation-Batch Integrity (BC-5/BC-6 shared kernel)

**FR-28 — Pre-Execution Validation** *(origin: SD-5/BC-5, AG-3 invariant)*
Before any filesystem side effect, the system shall validate the planned Operation Batch as
**collision-free** (FR-22, FR-26) and **reversible** (every non-Keep Operation has a defined
inverse). Validation failure shall abort execution with a report and change **nothing**.
- **AC1:** Given a plan containing a destination collision that cannot be auto-resolved, When
  validation runs, Then execution is refused and no file is moved.
- **AC2:** Given a plan where every op is invertible and destinations are unique, Then validation
  passes.

**FR-29 — Atomic Execution** *(origin: SD-5/BC-5, AG-3)*
Execution of an Operation Batch shall apply its Operations as a unit such that the resulting
on-disk state corresponds exactly to the validated plan.
- **AC:** Given a validated batch of N operations, When executed, Then all N intended moves/renames
  are reflected on disk and the batch is recorded in History as one unit.

### 4.8 SD-6 · Undo & Operation History (BC-6)

**FR-30 — Preview / Dry-Run** *(origin: SD-6 / BC-6, AG-3/AG-4; resolves A9)*
A Run shall first produce a **non-destructive preview** — the intended Operation Batch (sources →
destinations, elected Keepers, Dupe labels) — **without performing any side effects**.
- **AC:** Given a Source Tree, When a Run is initiated, Then a preview is produced and a filesystem
  snapshot before vs. after the preview is identical.

**FR-31 — Confirm Before Execute** *(origin: SD-6 / BC-6; resolves A9)*
Destructive relocation (**move**, not copy) shall occur **only after explicit confirmation** of the
preview; the default action is preview, not mutate.
- **AC:** Given a produced preview that is never confirmed, Then no file is moved.

**FR-32 — History Recording** *(origin: SD-6 / BC-6, AG-4)*
Upon execution, the system shall record the executed Operation Batch in an **append-only** Operation
History with enough data (per-Operation source, destination, kind) to invert it.
- **AC:** Given an executed batch, Then History contains an entry from which each Operation's inverse
  is computable.

**FR-33 — Undo Last** *(origin: SD-6 / BC-6, AG-4; resolves A5)*
The system shall support `undoLast()`: invert and apply the most-recently executed Operation Batch,
restoring affected files to their pre-batch locations and names.
- **AC:** Given a just-executed batch that moved K→bucket and D→`dupes-found/`, When `undoLast()` is
  called, Then K and D return to their original paths.

**FR-34 — Undo Specific (LIFO Discipline)** *(origin: SD-6 / BC-6; resolves A5)*
The system shall support `undo(batchId)` subject to **LIFO discipline**: undoing a batch that is not
the latest not-yet-undone batch shall be **refused with a clear error**.
- **AC:** Given History batches [B1, B2] both executed and none undone, When `undo(B1)` is called,
  Then it is refused; When `undo(B2)` then `undo(B1)` are called in order, Then both succeed.

**FR-35 — Undo Safety on External Modification** *(origin: SD-6 / BC-6; resolves A5)*
If a file involved in a batch was modified externally after execution (detected via fingerprint/size
mismatch), the system shall **refuse Undo** for that batch and **report** the conflict rather than
overwrite.
- **AC:** Given an executed batch whose destination file is later modified externally, When Undo is
  attempted, Then Undo is refused and the modified file is left intact.

**FR-36 — History Persistence** *(origin: SD-6 / BC-6; resolves A5 / CQ3 contract)*
Operation History shall **persist across process restarts** so Undo remains available after restart.
- **AC:** Given an executed batch, When the process is restarted, Then `undoLast()` still inverts that
  batch.

**FR-37 — History Append-Only Integrity** *(origin: SD-6 / BC-6, AG-4 invariant)*
History shall be append-only: past batches are never edited; superseded (undone) batches remain
recorded and are never silently dropped.
- **AC:** Given History with an undone batch, Then that batch's record still exists and is marked
  superseded rather than deleted.

### 4.9 Run Orchestration & Interface (deployment-agnostic)

**FR-38 — Run Orchestration** *(origin: DOMAIN §3.1 "Run", §6 lifecycle)*
The system shall orchestrate one Run as the pipeline: **Scan → Detect → Select (strategy) → Organize
(mode) → plan Disposition → Preview → [on confirm] Execute → record History**.
- **AC:** Given a Source Tree, strategy, and mode, When a Run is executed end-to-end with
  confirmation, Then each stage runs in the stated order and History is recorded once.

**FR-39 — Progress / Status Observability** *(origin: DOMAIN §3.1 "Run")*
The system shall expose observable progress/status of long-running phases (Scan, Detect, Execute) so
a caller can monitor a Run.
- **AC:** Given a Run over a large tree, When Scan/Detect/Execute are in progress, Then a caller can
  observe which phase is active and that it has not stalled.

**FR-40 — Thumbnail Preview for Organizer UI** *(origin: SD-2 / BC-2; amends §6)*
The service may serve a **resized thumbnail** of an admitted media item to support a local organizer
UI, provided the path is **under a configured `ALLOWED_ROOTS` entry** and the service is
**loopback-only**. Full-size/original bytes and paths outside the allowlist are never served; this is
a presentation concern, not a domain/cataloging concern.
- **AC1:** Given an allowed photo under `ALLOWED_ROOTS`, When `GET /media/thumb?path=…&size=n`, Then
  a `200` `image/jpeg` resized thumbnail is returned.
- **AC2:** Given a path outside `ALLOWED_ROOTS`, Then the request is refused (`403`).
- **AC3:** Given `ALLOWED_ROOTS` is empty, Then thumbnail requests are refused (`403`).
- **AC4:** Given an unreadable/corrupt item, Then the request fails (`422`) without crashing.
- **AC5:** Given a video or unsupported format, Then the request returns `415` (no thumbnail), not a crash.

---

## 5. Non-Functional Requirements

> **Precision/safety is dominant (NFR-1, NFR-3, NFR-5).** Performance targets are *provisional* and
> will be calibrated in `02-spec` against a reference machine/corpus.

**NFR-1 — Precision (dominant)** *(origin: SD-1 / BC-1, DOMAIN §1)*
On a reference duplicate-detection corpus with **known-true duplicates** and **known-distinct
near-misses** (resaves, re-encodes, crops, edits, burst shots), precision shall be **≥ 99.9 %**
(≤ 1 false positive per 1000 decisions). A false positive — quarantining a unique file — is the
most severe defect class.
- **AC:** On the reference corpus, measured precision ≥ 99.9 %; zero false positives in the
  "crops/edits/bursts" subset.

**NFR-2 — Recall** *(origin: SD-1 / BC-1)*
Recall on the same reference corpus shall be **≥ 95 %** (resaved/re-encoded duplicates that a naive
byte-compare would miss are still detected).
- **AC:** Measured recall ≥ 95 % on the reference corpus.

**NFR-3 — Reversibility Guarantee** *(origin: SD-6 / BC-6, AG-3/AG-4)*
Every executed Operation Batch shall be fully invertible, except where FR-35 safety refusal applies.
After a successful Undo, the on-disk state of affected paths shall match the pre-batch state.
- **AC:** For each executed batch, `undoLast()` restores every affected path's pre-batch content and
  location, verified by content fingerprint.

**NFR-4 — Deterministic Planning** *(origin: AG-3)*
Re-planning the same Run inputs (identical tree contents, strategy, mode) shall yield **identical**
Operation Batches.
- **AC:** Two plans produced from identical inputs are byte-for-byte equal in their
  source→destination mapping.

**NFR-5 — No Side Effects Before Confirm** *(origin: SD-5/6, AG-3)*
No filesystem mutation shall occur before explicit confirmation (FR-31).
- **AC:** A filesystem snapshot diff taken before Run and after an unconfirmed preview shows zero
  changes.

**NFR-6 — Offline Operation** *(origin: SD-4/SD-7, BC-4/BC-7; DOMAIN out-of-scope cloud sync)*
The tool shall operate **fully offline**. Features depending on external services (reverse geocoding
for `ByLocation`) shall degrade gracefully (unknown-location bucket) or use a bundled/offline-capable
source.
- **AC:** With no network access, a full Run including `ByLocation` completes, placing GPS-less
  files in the unknown-location bucket.

**NFR-7 — Privacy / Local-Only Data** *(origin: DOMAIN §1.1, CQ1)*
Media content and metadata shall **not leave the local machine**, except the optional
reverse-geocoding lookup. No telemetry of file contents or paths.
- **AC:** A network-egress check during a Run shows no outbound transfer of media content or
  file-path data.

**NFR-8 — Performance — Library Scale (provisional)** *(origin: SD-1/SD-2, DOMAIN §1 "large library")*
A Scan + Detect pass shall complete on a reference library of **10 000 Media Items** within **≤ 10
minutes** on a defined reference machine (target to be calibrated in spec).
- **AC:** On the reference corpus/machine, end-to-end Scan+Detect wall-clock ≤ 10 min.

**NFR-9 — Memory Boundedness for Large Files** *(origin: SD-1/SD-7, BC-1/BC-7; resolves A11 cost)*
Detection and metadata extraction shall **stream** large video files; peak memory footprint shall be
bounded regardless of file size (whole-file buffering forbidden).
- **AC:** Processing a multi-GB video does not increase peak RSS beyond a fixed bound independent of
  file size.

**NFR-10 — Minimal Interface Clutter** *(origin: `raw_idea.txt` "minimal interface clutter")*
The interface shall expose only the documented Run controls: Source Tree, Retention Strategy,
Organization Mode, Supported Formats, Preview, Confirm, Undo. No unrelated surface.
- **AC:** A review of the exposed controls finds exactly the listed set; nothing extraneous.

**NFR-11 — Portability** *(origin: SD-8 / BC-8)*
The tool shall run on **Linux, macOS, and Windows** for local Source Trees; path handling shall be
OS-agnostic.
- **AC:** The same Run succeeds and produces correct flattened/organized paths on all three OSes.

**NFR-12 — Auditability** *(origin: SD-6 / BC-6, AG-4; DOMAIN §6 events)*
Each Run and each Undo shall produce a **machine-readable record** (per-Operation source→destination,
elected Keepers, Dupe labels) sufficient for audit and for Undo.
- **AC:** From the record alone, an auditor can reconstruct every move and its inverse.

**NFR-13 — Domain Isolation (maintainability)** *(origin: CONTEXT_MAP §6 ACL notes, BC-7/BC-8)*
Third-party metadata libraries and OS/filesystem APIs shall be isolated behind Anti-Corruption
Layers / ports (BC-7, BC-8). The domain shall contain **no** direct third-party type or raw `os.*`
coupling.
- **AC:** A static import analysis of the domain layer shows zero imports of third-party EXIF/video
  libraries and zero `os.*`/`pathlib`-side-effect calls outside BC-8.

**NFR-14 — Robustness / Non-Aborting Runs** *(origin: SD-2, FR-6)*
A single unreadable/corrupt file or unsupported item shall not abort the Run; the Run completes with
a per-item report of skips.
- **AC:** A Run over a corpus containing corrupt/unsupported files completes and lists every skip.

**NFR-15 — Concurrency / Batch Safety** *(origin: AG-3 invariant)*
Destination-collision detection shall be **global within the batch** (FR-28); no two Operations in a
batch target the same path, and ordering shall not corrupt state.
- **AC:** For any validated batch, the set of destination paths has no duplicates, and executing in
  any valid order yields the same final state.

---

## 6. Negative Requirements (Out of Scope)

The following are **explicitly not required** and shall not appear as implicit behavior (mirrors
DOMAIN §1.1). Any later-stage artifact introducing them is non-compliant.

| Negative requirement | Trace |
| -------------------- | ----- |
| No media viewing / preview-rendering / gallery as a **domain** concern. (Carve-out: server-resized **thumbnails** for the local organizer UI are permitted via an `ALLOWED_ROOTS`-allowlisted, loopback-only endpoint — FR-40. Full-size bytes remain unserved.) | DOMAIN §1.1, FR-40 |
| No editing / transcoding / resizing / format conversion of media content. | DOMAIN §1.1 |
| No cloud sync / backup / sharing. | DOMAIN §1.1 |
| No acquiring / importing from devices or cameras. | DOMAIN §1.1 |
| No general cataloging / search / tagging beyond what detection + date/location organization require. | DOMAIN §1.1 |
| No visual-similarity ("looks alike") search — duplicates are content-equivalent (A1), not visually similar. | DOMAIN §1.1, A1 |

---

## 7. Traceability Matrix

| Req | Origin (SD) | Origin (BC) | Resolves Q | Raw-idea feature |
| --- | ----------- | ----------- | ---------- | ---------------- |
| FR-1 | SD-2 | BC-2 | — | "Recursively search" |
| FR-2 | SD-2 | BC-2 | Q12 | (format filtering) |
| FR-3 | SD-2 | BC-2 | Q12 | (format set) |
| FR-4 | SD-2 | BC-2 | Q15 | (re-run sanity) |
| FR-5 | SD-2 | BC-2 | — | (recursive search) |
| FR-6 | SD-2 | BC-2 | — | (robustness) |
| FR-7 | SD-7 | BC-7 | Q3/Q5/Q6 basis | (date/location inputs) |
| FR-8 | SD-1 | BC-1 | **Q1** | "duplicate … high-precision" |
| FR-9 | SD-1 | BC-1 | — | "duplicate photographs and videos" |
| FR-10 | SD-1 | BC-1 | Q11 | "videos" |
| FR-11 | SD-1 | BC-1 | — | (determinism) |
| FR-12 | SD-3 | BC-3 | — | "retain original/most recent/largest" |
| FR-13 | SD-3 | BC-3 | **Q2** | "retain the original" |
| FR-14 | SD-3 | BC-3 | Q3 | "most recent" |
| FR-15 | SD-3 | BC-3 | — | "largest" |
| FR-16 | SD-3 | BC-3 | — | (determinism) |
| FR-17 | SD-4 | BC-4 | — | "organize … date or location, or leave" |
| FR-18 | SD-4 | BC-4 | Q5 | "organize … by date" |
| FR-19 | SD-4 | BC-4 | Q6 | "organize … by location" |
| FR-20 | SD-4 | BC-4 | Q10 | "leave them in their current location" |
| FR-21 | SD-4 | BC-4 | Q10/Q14 | "organize retained" |
| FR-22 | SD-4 | BC-4 | **Q17** | (collision safety) |
| FR-23 | SD-5 | BC-5 | — | "append … dupe-[increment number]" |
| FR-24 | SD-5 | BC-5 | **Q4** | "increment number" |
| FR-25 | SD-5 | BC-5 | — | "relocate … dupes-found … without subdirectories" |
| FR-26 | SD-5 | BC-5 | **Q8** | (collision safety) |
| FR-27 | SD-5 | BC-5 | Q13 | (sidecars) |
| FR-28 | SD-5 | BC-5/6 | Q8/Q17 | (batch integrity) |
| FR-29 | SD-5 | BC-5 | — | (atomicity) |
| FR-30 | SD-6 | BC-6 | **Q9** | (safety) |
| FR-31 | SD-6 | BC-6 | **Q9** | (safety) |
| FR-32 | SD-6 | BC-6 | — | (history) |
| FR-33 | SD-6 | BC-6 | **Q7** | "incorporate an undo function" |
| FR-34 | SD-6 | BC-6 | **Q7** | (undo) |
| FR-35 | SD-6 | BC-6 | **Q7** | (undo safety) |
| FR-36 | SD-6 | BC-6 | Q7/CQ3 | (undo across restart) |
| FR-37 | SD-6 | BC-6 | — | (history integrity) |
| FR-38 | SD-1..6 | BC-1..6 | — | (full pipeline) |
| FR-39 | SD-1..6 | BC-1..6 | — | (observability) |
| FR-40 | SD-2 | BC-2 | — | (organizer UI thumbnails) |
| NFR-1 | SD-1 | BC-1 | Q1 | "high-precision" |
| NFR-2 | SD-1 | BC-1 | Q1 | "high-precision" |
| NFR-3 | SD-6 | BC-6 | Q7 | "undo function" |
| NFR-4 | AG-3 | BC-5/6 | — | (determinism) |
| NFR-5 | SD-5/6 | BC-5/6 | Q9 | (safety) |
| NFR-6 | SD-4/7 | BC-4/7 | CQ1 | (offline) |
| NFR-7 | SD-7 | BC-7 | CQ1 | (privacy) |
| NFR-8 | SD-1/2 | BC-1/2 | — | "lightweight" / large library |
| NFR-9 | SD-1/7 | BC-1/7 | Q11 | (video scale) |
| NFR-10 | — | — | — | "minimal interface clutter" |
| NFR-11 | SD-8 | BC-8 | Q16/CQ4 | (portability) |
| NFR-12 | SD-6 | BC-6 | — | (audit) |
| NFR-13 | SD-7/8 | BC-7/8 | — | (DDD isolation) |
| NFR-14 | SD-2 | BC-2 | — | (robustness) |
| NFR-15 | AG-3 | BC-5/6 | Q8/Q17 | (batch safety) |

**Coverage check:** every sub-domain SD-1 … SD-8 and every bounded context BC-1 … BC-8 is the origin
of ≥ 1 requirement. All five Core-affecting Open Questions (Q1, Q2, Q4, Q7, Q8) are resolved (§3)
and carried by specific FRs/NFRs.

---

## 8. Deferred to SPEC / ADR

These do **not** block functional testability and are carried forward as design decisions:

- **Q16 / CQ4 — Deployment & interface model.** Local-filesystem CLI/tool vs. FastAPI service vs.
  web; meaning of "recursive scan" and Path semantics under each. → **SPEC / ADR.**
- **CQ1 — BC-7 locality & reverse-geocoder source.** Bundled/offline geocoder vs. Open Host Service;
  affects NFR-6/NFR-7. → **ADR.**
- **CQ2 — Single deployable vs. split services.** Out of scope now (one FastAPI app); revisit if
  BC-1 becomes CPU-heavy. → **ADR (deferred).**
- **CQ3 — Operation-History storage medium.** File vs. SQLite vs. other (the *contract* is fixed by
  FR-32/36/37; the medium is design). → **SPEC.**
- **Concrete detection signature (Q1/Q11 "how").** Perceptual hash vs. keyframe digest vs. other;
  must satisfy NFR-1/NFR-2. → **SPEC (SD-1).**
- **`ByDate` timezone handling (A7).** Bucket by recorded local date vs. normalized. → **SPEC.**
- **Exact collision-disambiguation token format** (FR-22/26, e.g., ` (2)` vs. `_2`). → **SPEC.**
- **Performance calibration** (NFR-8 reference machine/corpus; NFR-9 memory bound). → **SPEC.**

---

*Next stage: `02-spec/SPEC.md` will design concrete algorithms, data formats, and the interface
surface that satisfy these `FR-x` / `NFR-x`, and `make review` will gate on every requirement being
covered and testable.*
