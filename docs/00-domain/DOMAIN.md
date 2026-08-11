# DOMAIN.md — Media Organizer

> Stage 1 artifact (SDD domain model). Strictly conceptual: this document describes
> the *problem space* — sub-domains, Ubiquitous Language, and Aggregates. It deliberately
> avoids prescribing algorithms, libraries, data formats, or UI. Those belong to
> `02-spec` / `04-design`. Each sub-domain carries a stable ID (`SD-x`) so downstream
> requirements (`FR-x` / `NFR-x`) can trace to their origin.

**Source:** `raw_idea.txt`. **Scope confirmed so far:** recursively find duplicate
photos & videos with a "high-precision methodology"; keep the original / most-recent /
largest of each set; optionally re-organize retained files by date or location (or leave
in place); label duplicates `dupe-[increment number]`; flatten-relocate duplicates into a
`dupes-found/` directory; provide an undo function.

---

## 1. Problem Statement

The user owns a large, messy media library (photographs **and** videos) in which the same
asset exists many times under different (or identical) filenames, scattered across a
recursive directory tree. They want a **lightweight, high-precision** tool that, in one
pass:

1. **Detects** true duplicates (not visually-similar-but-distinct files) — precision is the
   product's reason for existing; a false positive means a unique memory gets quarantined.
2. **Selects** one keeper per duplicate set, per a chosen retention strategy.
3. **Disposes** of the non-keepers: renames them `dupe-[n]` and moves them, *flattened*
   (no subdirectories), into `dupes-found/`.
4. **Organizes** the retained files by date or by location — or leaves them in place.
5. **Reverses** any of the above via an **undo** function, because the operations are
   destructive and trust-dependent.

The dominant quality attribute is **precision/safety**: it is far worse to quarantine a
unique file than to keep a redundant one.

### 1.1 Out of Scope (negative boundary)

To sharpen what this product *is*, the following are explicitly **not** part of the domain
and must not creep in as implicit requirements (flag if any appear in later stages):

- **Viewing / previewing** media — no gallery, no thumbnail rendering as a domain concern.
- **Editing / transcoding / transforming** media content — no re-encoding, resizing, or
  format conversion.
- **Cloud sync / backup / sharing** — the tool operates on a local library; it is not a
  sync engine.
- **Acquiring / importing** media from devices or cameras — the library pre-exists on disk.
- **General cataloging / search / tagging** beyond what duplicate detection and
  date/location organization strictly require.
- **Visual-similarity search** — *unless* Q1 resolves to interpretation (c). Until then,
  "duplicate" means strict equivalence, not "looks alike."

---

## 2. Sub-Domain Classification

DDD strategic design separates the problem into **core** (competitive advantage, the reason
the product exists), **supporting** (essential but not differentiating — build in-house
because tightly coupled to the model), and **generic** (commodity, everyone needs them).

| ID   | Sub-domain                 | Type        | Why this classification                                                                                                          |
| ---- | -------------------------- | ----------- | -------------------------------------------------------------------------------------------------------------------------------- |
| SD-1 | **Duplicate Detection**    | **Core**    | "High-precision methodology" is the explicit differentiator. The equivalence relation that defines a *duplicate* is the heart of the product. |
| SD-2 | **Scanning & Cataloging**  | Supporting  | Recursive discovery + format filtering feeds detection; bespoke enough to own its own model, but not where value lives.          |
| SD-3 | **Selection & Retention**  | Supporting  | "Keep original / most-recent / largest" is product-specific policy applied to each duplicate set.                                 |
| SD-4 | **Organization & Arrangement** | Supporting | "By date / by location / in place" re-shelves retained files; the bucketing rules are bespoke.                                |
| SD-5 | **Disposition & Quarantine** | Supporting | The `dupe-[n]` labeling + flatten-relocate-into-`dupes-found/` rules are entirely bespoke business logic.                      |
| SD-6 | **Undo & Operation History** | Supporting | Reversibility is a stated feature and must be modeled as a first-class concept, not an afterthought.                          |
| SD-7 | **Metadata Extraction**    | Generic     | EXIF/GPS capture-time/geo and video container metadata are solved problems (libraries exist). A candidate Anti-Corruption Layer.  |
| SD-8 | **Filesystem I/O**         | Generic     | Primitive move / rename / copy / delete. Commodity; isolated behind a port so the domain stays pure.                             |

> Sub-domains (problem space, §2) and Bounded Contexts (solution space, see
> `CONTEXT_MAP.md`) are largely 1:1 here and share these `SD-x` IDs. Deviations are noted
> in the context map.

---

## 3. Ubiquitous Language

A shared, unambiguous vocabulary. Every term below should be used verbatim in code, specs,
tests, and conversation. **Terms flagged ⚠ have unresolved business meaning** — see §6.

### 3.1 Nouns — the things in the model

| Term                  | Definition                                                                                                          | Aliases / Notes                                                                                   |
| --------------------- | ------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| **Media Item**        | A single photograph or video file under consideration, together with its discovered attributes.                     | *Asset*. An entity (see AG-1 / AG-2).                                                             |
| **Media Kind**        | The discriminator `Photo` vs. `Video`. Drives which detection method applies.                                       | Value object.                                                                                     |
| **Source Tree**       | The root directory (and everything beneath it) that is recursively scanned.                                         | *Library*, *input root*.                                                                          |
| **Scan**              | The recursive traversal that enumerates candidate Media Items in a Source Tree.                                     | Produces a **Scan Run**.                                                                           |
| **Scan Run**          | One execution of a Scan over a Source Tree, yielding the discovered inventory.                                      | Aggregate AG-1.                                                                                   |
| **Content Fingerprint** | A stable signature of a Media Item's *content* used to test equivalence (e.g., cryptographic hash, perceptual signature, video keyframe digest). | Value object; *not* the filename. ⚠ **Specific signature is design, not domain.**       |
| **Duplicate Group**   | The set of ≥ 2 Media Items deemed content-equivalent by the precision methodology — the unit the user decides among. | *Cluster*. Aggregate AG-2.                                                                        |
| **Keeper**            | The single Media Item in a Duplicate Group elected to remain in the library.                                        | *Retained item*. Exactly one per group after selection.                                           |
| **Duplicate / Dupe**  | A non-keeper member of a Duplicate Group. ⚠ "Similar" (raw idea) is treated as a synonym for "a member of the same Duplicate Group," but see Open Question Q1. |                                                                                                   |
| **Retention Strategy**| The rule that elects the Keeper: `Original`, `MostRecent`, or `Largest`.                                            | A policy (Strategy pattern), see §4.                                                              |
| **Dupe Identifier**   | The `dupe-[increment number]` suffix appended to a Duplicate's filename upon relocation.                            | e.g., `dupe-1`, `dupe-2`.                                                                         |
| **Increment Number**  | The `[increment number]` counter in a Dupe Identifier. ⚠ Scope/order undefined — see Q4.                             |                                                                                                   |
| **Dupes-Found Directory** | The single, flattened destination folder into which all Duplicates are relocated.                               | `dupes-found/`.                                                                                   |
| **Flatten (relocation)** | Moving files into the Dupes-Found Directory *without* preserving their original subdirectory structure.          | A directory-depth collapse.                                                                       |
| **Organization Mode** | How retained files are placed after a run: `ByDate`, `ByLocation`, or `InPlace`.                                    | Value object.                                                                                     |
| **By Date**           | Arrange retained files into a date-derived structure. ⚠ Granularity & timestamp source undefined — see Q5.          |                                                                                                   |
| **By Location**       | Arrange retained files into a location-derived structure. ⚠ "Location" semantics undefined — see Q6.                |                                                                                                   |
| **In Place**          | Leave retained files where they are (only Duplicates are moved).                                                    | The default-ish option.                                                                           |
| **Operation**         | A single reversible filesystem action derived from a disposition (move / rename / keep).                            | Entity inside an Operation Batch.                                                                 |
| **Operation Batch**   | The set of Operations produced by one run, executed atomically and reversible as a unit.                            | Aggregate AG-3.                                                                                   |
| **Operation History** | The append-only ledger of executed Operation Batches that makes Undo possible.                                      | Aggregate AG-4.                                                                                   |
| **Undo**              | Reversal of previously applied Operations by inverting one or more Operation Batches.                               | ⚠ Granularity undefined — see Q7.                                                                 |
| **Run**               | One end-to-end pass: Scan → Detect → Select → Organize → Dispose (→ record History).                               | *Session*, *Transaction*.                                                                         |

### 3.2 Verbs — the behaviors

**Scan** (a tree) · **Detect** (duplicates) · **Group** (items into a Duplicate Group) ·
**Elect / Select** (a Keeper) · **Label** (a Dupe with its Identifier) · **Quarantine /
Relocate** (a Dupe into `dupes-found/`) · **Flatten** (collapse subdirs on relocate) ·
**Organize / Arrange** (place retained files by mode) · **Execute** (an Operation Batch) ·
**Invert** (an Operation Batch → its undo) · **Undo** (apply an inversion).

---

## 4. Domain Services & Policies (not Aggregates)

Logic that does not belong inside a single aggregate's transactional boundary:

| Concept                  | Kind              | Responsibility                                                                                           |
| ------------------------ | ----------------- | -------------------------------------------------------------------------------------------------------- |
| **Duplicate Detector**   | Core Domain Service | Consumes a Scan Run, computes Content Fingerprints, applies the precision methodology, and emits Duplicate Groups. This is the core algorithm — kept abstract at this stage. |
| **Retention Strategy**   | Policy (Strategy) | `Original` / `MostRecent` / `Largest` — given a Duplicate Group, returns the Keeper. Pluggable (Open/Closed). |
| **Organizer**            | Policy            | `ByDate` / `ByLocation` / `InPlace` — given a retained item, returns its destination path scheme.        |
| **Metadata Extractor**   | Generic service (ACL candidate) | Reads EXIF/GPS/video-container metadata into domain value objects, isolating the domain from third-party libraries. |
| **Content Fingerprinter**| Supporting service | Produces a Content Fingerprint for a Media Item (delegates photo vs. video methods).                      |
| **Filesystem Gateway**   | Generic port      | The only place side-effecting move/rename/delete happen; everything else reasons about *intended* Operations. |

---

## 5. Aggregates

Each aggregate is a **consistency boundary**: one root (the only entry point), a cluster of
entities/value objects, and **invariants** the root guarantees. In a file-processing tool
the natural unit of consistency is *a set of related files decided together*, so the model
centers on the **Duplicate Group**.

### AG-1 — `ScanRun`  *(root)* · owns SD-2

The discovered inventory of one recursive scan.

- **Entities:** `MediaItem` (path, media kind, size, mtime, optional metadata, optional fingerprint).
- **Value objects:** `FilePath`, `MediaKind`, `FileBytes`, `Mtime`, `SupportedFormat`.
- **Invariants:**
  - Every `MediaItem` path is **unique** within the run and rooted under the Source Tree.
  - Only **Supported Formats** (photo + video) are admitted; others are ignored (not errors). ⚠ See Q12.
  - The run is **immutable** once discovered (detection reads it; it does not mutate it).
- **Key behaviors:** `enumerate()` · `filterSupported()` · expose items to the detector.

### AG-2 — `DuplicateGroup`  *(root — CORE)* · owns SD-1, SD-3

The heart of the model: the set of equivalent items among which a Keeper is elected.

- **Entities:** its member `MediaItem`s (by reference/identity, not copied).
- **Value objects:** `ContentFingerprint`, `KeeperId`, `DupeLabel` (`dupe-[n]`), `Confidence`/`MatchType`.
- **Invariants:**
  - A group has **≥ 2** members (a singleton is a unique file, not a group).
  - All members are **content-equivalent** per the precision methodology (the defining relation).
  - After selection, **exactly one** member is the Keeper.
  - Every non-keeper receives a **unique** Dupe Label within the group. ⚠ Uniqueness *scope* (per-group vs. global across the run) is unresolved — see Q4.
- **Key behaviors:** `electKeeper(strategy)` · `assignDupeLabels()` · `planDisposition()` (emits intended Operations for the non-keepers).

### AG-3 — `OperationBatch`  *(root)* · owns SD-5, SD-4 (contributes)

The reversible set of filesystem actions produced from dispositions + organization, executed
as a unit.

- **Entities:** `Operation` (kind = Move | Rename | Keep, source path, destination path, inverse).
- **Value objects:** `SourcePath`, `DestinationPath`, `IncrementNumber`, `OperationKind`.
- **Invariants:**
  - **Destination collision-freedom:** every destination path in the batch is unique ⚠ — critical once flattening + `dupe-[n]` meet arbitrary source trees; see Q8 (quarantine path) and Q17 (organization path).
  - **Reversibility:** every non-Keep Operation has a well-defined inverse, so the whole batch can be undone. This invariant *enables* Undo.
  - Operations are **idempotent-ish / sequenced** so order does not corrupt state.
- **Key behaviors:** `execute(gateway)` · `invert()` → undo batch.

### AG-4 — `OperationHistory`  *(root)* · owns SD-6

The append-only ledger making Undo real.

- **Entities:** executed `OperationBatch` entries (in application order).
- **Value objects:** `BatchId`, `Timestamp` (supplied by caller/infra), `RunId`.
- **Invariants:**
  - **Append-only** — past batches are never edited; only superseded by an Undo batch.
  - Each retained batch stores **enough to invert** (source + destination + kind).
- **Key behaviors:** `record(batch)` · `undoLast()` · `undo(batchId)` ⚠ — granularity/scope unresolved, see Q7.

### Not aggregates (deliberately)

- **`MediaItem`** is an *entity*, not a root: it has no invariant that isn't already owned by `ScanRun` (uniqueness) or `DuplicateGroup` (equivalence + keeper election). Decisions are per-group. (Considered making it a root; rejected — see Q in `CONTEXT_MAP.md` re: shared kernel.)
- **`OrganizationScheme`** is a *policy/concept*, not an aggregate: it produces destination paths but holds no transactional invariant of its own; its output is absorbed into AG-3.

---

## 6. Domain Events (lifecycle of a Run)

Useful for sequencing, auditability, and — critically — driving Undo:

1. `ScanRunCompleted` — inventory ready.
2. `DuplicateGroupFormed` — one per detected group.
3. `KeeperElected` — strategy applied.
4. `OrganizationPlanned` — destinations resolved for retained items.
5. `DispositionPlanned` — `dupe-[n]` labels + flatten-relocate targets resolved.
6. `OperationBatchExecuted` — filesystem side effects applied; **recorded into History**.
7. `OperationBatchUndone` — an inversion applied.

---

## 7. Open Questions — missing / ambiguous business logic

These are **business-logic** gaps (not tech choices) that materially shape the model. They
are intentionally surfaced here rather than guessed. Priority reflects impact on the core
domain and on aggregate invariants.

### Core-affecting (must resolve before spec)

- **Q1 — "Similar" vs "Duplicate" vs "Near-Duplicate".** `raw_idea.txt` uses "duplicate" and
  "similar" interchangeably. Is a Duplicate Group (a) byte-identical files only, (b)
  perceptually identical (same pixels/frames, different bytes — re-saves, format changes),
  or (c) *visually similar* (burst shots, edits, crops)? This single decision defines the
  precision methodology and the cost of false positives. **Blocks SD-1.**

- **Q2 — "Original" strategy semantics.** "Retain the original" — original = earliest EXIF
  capture date? first file written to disk? a user-designated source? **Blocks SD-3.**

- **Q4 — `dupe-[increment number]` scope & ordering.** Is the counter per Duplicate Group
  (resetting to 1 each group), or global/continuous across the whole Run? What order
  determines the numbering (date, size, path)? This directly affects the AG-2 uniqueness
  invariant and AG-3 collision-freedom after flattening. **Blocks SD-5.**

- **Q7 — Undo granularity & safety.** Is Undo per-Run (LIFO), per-Operation, or selectable
  per Duplicate Group? What happens if a file was *externally* modified after the Run — is
  Undo refused, or destructive? How long is History retained? **Blocks SD-6.**

- **Q8 — Collision resolution under flatten + rename.** When two unrelated groups each
  contain a file that, after flattening + `dupe-[n]`, wants the same path in
  `dupes-found/`, what wins? Required to satisfy AG-3's collision-free invariant. **Blocks SD-5.**

### Clarifying (resolve before/with spec)

- **Q3 — "Most Recent" basis.** File mtime vs EXIF capture date vs container encoding date?
- **Q5 — "By Date" granularity & timestamp.** Year / year-month / year-month-day? EXIF
  capture vs file mtime? Timezone handling?
- **Q6 — "By Location" semantics.** Reverse-geocoded place name (city)? raw GPS cluster?
  country? Fallback when no GPS exists? (Implies an external geocoding dependency to flag in design.)
- **Q9 — Destructive default vs dry-run.** Does the tool *move* (destructive) by default, or
  *copy*? Is there a mandatory preview/confirm step before an Operation Batch executes?
- **Q10 — Keeper-vs-Dupe interaction with Organization.** When `ByDate`/`ByLocation` is
  chosen, the Keeper is *also* re-shelved; under `InPlace` only Duplicates move. Confirm the
  keeper is subject to Organization and Duplicates are always quarantined regardless.
- **Q11 — Video precision methodology.** Videos are large; is the equivalence test the same
  as for photos (likely infeasible byte-wise) or does it use keyframe/codec/container
  fingerprints? Affects SD-1 design.
- **Q12 — Supported formats.** Which photo (jpg/png/heic/webp/raw/…) and video
  (mp4/mov/mkv/avi/…) extensions are in scope? Are camera RAW files first-class?
- **Q13 — Sidecar / companion files.** Should a duplicate's companions (`.xmp`, RAW+JPG
  pairs) be relocated together with it?
- **Q14 — Scope of Organization.** Are *unique* (non-duplicate) files also re-organized, or
  only the retained Keepers? Does Organization touch files that had no duplicates at all?
- **Q15 — Re-runs / incremental state.** Can the library change between Runs? Is any state
  persisted? Does a later Run re-detect already-quarantined dupes inside `dupes-found/`?
- **Q16 — Deployment / interface model (boundary-shaping).** The product reads like a local,
  filesystem-operating tool, yet the project scaffold is a FastAPI service. Is "the library"
  local disk scanned recursively per request, or uploaded blobs? This shapes the SD-8
  Filesystem context and the meaning of "recursive scan." (Borderline architecture, but it
  changes the domain model's boundaries, so flagged here.)
- **Q17 — Organization-bucket collision for retained files.** Q8 covers collisions inside
  `dupes-found/` only. The parallel case is unaddressed: under `ByDate`/`ByLocation`, two
  *retained* (unique, non-dupe) files — e.g. `IMG_001.jpg` from two different cameras on the
  same day — can resolve to the same destination path in a date/location bucket. What wins?
  Required to keep AG-3's collision-free invariant honest on the *organization* path, not
  just the quarantine path. **Affects SD-4, AG-3.**

---

*Next stage: `01-requirements/REQUIREMENTS.md` will derive testable `FR-x` / `NFR-x` from
the sub-domains above, referencing the originating `SD-x` IDs. Resolve the Core-affecting
open questions (Q1, Q2, Q4, Q7, Q8) before or during requirements authoring.*
