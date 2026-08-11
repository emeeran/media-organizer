# CONTEXT_MAP.md — Media Organizer

> Stage 1 artifact (SDD context map). Companion to `DOMAIN.md`. This document describes the
> **solution-space** decomposition: Bounded Contexts, the Ubiquitous Language each owns, and
> the **relationships** between them (DDD integration patterns). Context IDs (`BC-x`) align
> with the sub-domain IDs (`SD-x`) in `DOMAIN.md §2` wherever the two are 1:1.

---

## 1. Purpose

Bounded Contexts carve the model into regions with **one ubiquitous language each**, so that
a term means exactly one thing inside a context (e.g., "Keeper" belongs to the Selection
context; "Operation" belongs to the Disposition/Undo contexts). The context map then states
how these regions talk to each other — which is upstream/downstream, and what translation
(or protection) sits between them.

The guiding architectural principle here: **the domain reasons only about *intended*
Operations; the only place real filesystem side effects occur is behind the Filesystem
Gateway (BC-8).** Everything else is pure and reversible until execution.

---

## 2. Bounded Contexts

| ID   | Bounded Context            | Type        | Owns (Ubiquitous Language)                                                          | Key aggregate(s) / services            |
| ---- | -------------------------- | ----------- | ----------------------------------------------------------------------------------- | -------------------------------------- |
| BC-1 | **Duplicate Detection**    | **Core**    | Content Fingerprint, Duplicate Group, Match Type, Precision Methodology, Equivalence | `DuplicateGroup` (AG-2); `Duplicate Detector` svc |
| BC-2 | **Scanning & Cataloging**  | Supporting  | Source Tree, Scan, Scan Run, Media Item, Media Kind, Supported Format               | `ScanRun` (AG-1)                       |
| BC-3 | **Selection & Retention**  | Supporting  | Keeper, Retention Strategy, Original / MostRecent / Largest                         | `Retention Strategy` policy            |
| BC-4 | **Organization & Arrangement** | Supporting | Organization Mode, By Date, By Location, In Place, Date Bucket, Location Bucket | `Organizer` policy                     |
| BC-5 | **Disposition & Quarantine** | Supporting | Dupe, Dupe Identifier, Increment Number, Dupes-Found Directory, Flatten, Quarantine | (contributes to) `OperationBatch` (AG-3) |
| BC-6 | **Undo & Operation History** | Supporting | Operation, Operation Batch, Operation History, Invert, Undo, Run                    | `OperationBatch` (AG-3), `OperationHistory` (AG-4) |
| BC-7 | **Metadata Extraction**    | Generic     | Capture Date, Geo Location, Codec, Duration, EXIF                                   | `Metadata Extractor` (ACL candidate)   |
| BC-8 | **Filesystem I/O**         | Generic     | Move, Rename, Copy, Delete, Path                                                    | `Filesystem Gateway` port              |

> **Note on BC-5 / BC-6 sharing AG-3.** Disposition *produces* an Operation Batch (labels +
> flatten targets); Undo *consumes and inverts* it. They share the `OperationBatch`/`Operation`
> language (see Shared Kernel §5) but each owns distinct verbs over it.

---

## 3. Context Details

### BC-1 — Duplicate Detection *(CORE)*
Decides what counts as "the same media." Ingests a Scan Run's Media Items, computes Content
Fingerprints, applies the precision methodology, and emits Duplicate Groups. **This is where
the product's value lives** and where false-positive/false-negative tradeoffs are made.
Owns: `ContentFingerprint`, `DuplicateGroup`, `MatchType`, the equivalence relation.
*Keeps the signature algorithm abstract at this stage (see DOMAIN Q1, Q11).*

### BC-2 — Scanning & Cataloging
Recursively walks a Source Tree and admits only Supported-Format Media Items. Upstream
supplier of inventory to BC-1. Owns: `ScanRun`, `SourceTree`, `MediaItem` (as a discovered
entity), `MediaKind`, `SupportedFormat`.

### BC-3 — Selection & Retention
Given a Duplicate Group, elects exactly one Keeper per a Retention Strategy
(`Original` / `MostRecent` / `Largest`). Pure policy; no side effects. Owns: `Keeper`,
`RetentionStrategy`, the three strategy names. (Semantics unresolved — see DOMAIN Q2, Q3.)

### BC-4 — Organization & Arrangement
Decides *where retained files go* after a run: `ByDate`, `ByLocation`, or `InPlace`. Emits
destination-path schemes consumed by Disposition. Owns: `OrganizationMode`, `DateBucket`,
`LocationBucket`. (Bucketing rules + destination collision resolution unresolved — DOMAIN Q5, Q6, Q10, Q14, Q17.)

### BC-5 — Disposition & Quarantine
Translates "these are the Dupes" into concrete intended Operations: append the
`dupe-[increment number]` label and flatten-relocate each Dupe into `dupes-found/`. Owns:
`Dupe`, `DupeIdentifier`, `IncrementNumber`, `DupesFoundDirectory`, `Flatten`. (Numbering
scope + collision rules unresolved — DOMAIN Q4, Q8.)

### BC-6 — Undo & Operation History
Records executed Operation Batches in an append-only Operation History and inverts them on
Undo. Owns: `Operation`, `OperationBatch`, `OperationHistory`, `Invert`, `Undo`, `Run`.
(Granularity/safety unresolved — DOMAIN Q7.)

### BC-7 — Metadata Extraction *(generic, ACL candidate)*
Reads EXIF/GPS/photo metadata and video-container metadata (codec, duration, capture time)
into domain value objects. Wraps third-party libraries behind an Anti-Corruption Layer so
library churn never leaks into BC-1/BC-4. Owns: `CaptureDate`, `GeoLocation`, `Codec`,
`Duration`.

### BC-8 — Filesystem I/O *(generic port)*
The **only** context that performs real move/rename/copy/delete. Exposes a `Filesystem
Gateway` port; the domain passes intended Operations and receives confirmation. Keeps the
entire domain side-effect-free and testable. Owns: `Move`, `Rename`, `Copy`, `Delete`,
`Path`.

---

## 4. Relationships (DDD Integration Patterns)

| #  | Upstream → Downstream            | Pattern              | Rationale / translation                                                                                         |
| -- | -------------------------------- | -------------------- | --------------------------------------------------------------------------------------------------------------- |
| R1 | BC-2 Scanning → BC-1 Detection   | **Customer/Supplier** (partnership) | Scanning supplies Media Items; Detection depends on a stable inventory contract. Co-developed in one product → partnership, with Scanning clearly upstream. |
| R2 | BC-7 Metadata → BC-1 Detection   | **Supplier + ACL**   | Detection needs capture time/geo, but must not be coupled to a specific EXIF/video library. An ACL translates library types into domain value objects. |
| R3 | BC-7 Metadata → BC-4 Organization | **Supplier + ACL**   | Same protection for ByDate (CaptureDate) and ByLocation (GeoLocation) inputs.                                  |
| R4 | BC-1 Detection → BC-3 Selection  | **Customer/Supplier** | Detection upstream supplies Duplicate Groups; Selection is downstream customer electing the Keeper.            |
| R5 | BC-3 Selection → BC-5 Disposition | **Customer/Supplier** | Selection supplies Keeper decisions; Disposition quarantines the non-keepers.                                  |
| R6 | BC-4 Organization → BC-5 Disposition | **Customer/Supplier** | Organization supplies destination schemes for retained files; Disposition folds them into the same Operation Batch. |
| R7 | BC-5 Disposition → BC-6 Undo     | **Customer/Supplier** (shared language) | Disposition emits the Operation Batch; Undo records and inverts it. They share AG-3's language (§5). |
| R8 | BC-5/BC-6 → BC-8 Filesystem      | **Conformist + ACL** | The domain conforms to a thin Path/Operation vocabulary; an ACL isolates it from OS/filesystem specifics. BC-8 is the sole side-effecting context. |
| R9 | BC-2 Scanning → BC-7 Metadata    | **Customer/Supplier** | Scanning triggers metadata extraction per discovered item; Metadata is a generic supplier.                     |

> No **Shared Kernel** spanning the whole map is proposed (too much coupling for a small
> product). The one deliberate shared kernel is narrow — see §5.

---

## 5. Diagram

```mermaid
flowchart TD
  subgraph Generic[Generic contexts]
    BC7[BC-7 Metadata Extraction]
    BC8[BC-8 Filesystem I/O]
  end
  subgraph Supporting[Supporting contexts]
    BC2[BC-2 Scanning & Cataloging]
    BC3[BC-3 Selection & Retention]
    BC4[BC-4 Organization & Arrangement]
    BC5[BC-5 Disposition & Quarantine]
    BC6[BC-6 Undo & Operation History]
  end
  subgraph Core[Core context]
    BC1[<b>BC-1 Duplicate Detection</b>]
  end

  BC2 -->|Customer/Supplier R1| BC1
  BC7 -.->|Supplier + ACL R2| BC1
  BC7 -.->|Supplier + ACL R3| BC4
  BC1 -->|Customer/Supplier R4| BC3
  BC3 -->|Customer/Supplier R5| BC5
  BC4 -->|Customer/Supplier R6| BC5
  BC5 -->|Customer/Supplier R7| BC6
  BC5 -->|Conformist + ACL R8| BC8
  BC6 -->|Conformist + ACL R8| BC8
  BC2 -->|Customer/Supplier R9| BC7

  classDef core fill:#fde68a,stroke:#b45309,color:#000;
  class BC1 core;
```

**Reading the flow:** `BC-2 Scan → BC-1 Detect → BC-3 Select Keeper → BC-5 Dispose (folding in BC-4 Organization) → BC-6 record + (later) Undo`, with `BC-7` feeding metadata and `BC-8` as the sole executor of real filesystem effects.

---

## 6. Shared Kernel & ACL Notes

- **Narrow shared kernel (proposed):** `OperationBatch` / `Operation` + the `FilePath` value
  object are shared between **BC-5 (Disposition)** and **BC-6 (Undo)**. Both contexts must
  agree on what an Operation is so an emitted batch is invertible. This is intentionally the
  *only* shared kernel; it is small and stable.
  - ⚠ **Alternative to evaluate in design:** instead of a shared kernel, publish an
    **Operation schema as a Published Language** (a stable DTO) and let each context map via
    an ACL. Preferred if BC-5 and BC-6 ever evolve independently.
- **`MediaItem` is NOT a shared kernel.** Although BC-1, BC-2, BC-3, and BC-5 all reference a
  media item, they should exchange it **by identity + the attributes each context needs**
  (e.g., Detection needs the Content Fingerprint; Selection needs timestamps/size; Disposition
  needs the path), not by a single god-object. This avoids the classic "one MediaItem to rule
  them all" coupling. (See `DOMAIN.md` — `MediaItem` is an entity, not a root.)
- **Anti-Corruption Layers** sit in front of BC-7 (library isolation) and BC-8 (OS/filesystem
  isolation). The domain never imports a third-party EXIF/ffmpeg type or a raw `os.*` call.

---

## 7. Open Questions (context-boundary shaping)

These overlap with `DOMAIN.md §7` but are framed here as *boundary* decisions:

- **CQ1 — Is BC-7 in-process or external?** If "By Location" (Q6) requires reverse-geocoding
  via a network service, BC-7 may need to be an **Open Host Service** with an external
  dependency — affecting offline behavior, latency, and privacy (GPS leaving the machine).
- **CQ2 — One product or split services?** All eight contexts are assumed to live in a single
  deployable (the SDD scaffold is one FastAPI app). If Detection (BC-1) ever becomes
  CPU-heavy and separable, R1 likely becomes an **Open Host Service** boundary. Out of scope
  for now — flagged for the ADR stage.
- **CQ3 — Where does Operation History live?** BC-6's `OperationHistory` must persist across
  process restarts for Undo to survive (DOMAIN Q7). Whether that persistence is a file, a
  SQLite db, etc. is design — but the *context* owns the contract, and BC-8 must not be the
  one remembering it.
- **CQ4 — Filesystem context semantics (ties to DOMAIN Q16).** If the deployment model is a
  web service rather than a local tool, BC-8's "Path/Move/Rename" vocabulary may need to
  abstract local-disk paths vs. object-storage keys — which changes R8's ACL and the meaning
  of "recursive scan." Resolve the deployment model before spec.

---

*Next stage: `01-requirements/REQUIREMENTS.md` consumes this map and `DOMAIN.md` to derive
testable, traceable `FR-x` / `NFR-x`, referencing the originating `SD-x` / `BC-x` IDs.*
