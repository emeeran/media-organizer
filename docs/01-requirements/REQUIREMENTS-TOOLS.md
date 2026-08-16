# Requirements Addendum: Rust Native Engine + czkawka Tool Suite

- **Status:** Draft (supplements `REQUIREMENTS.md`; no existing FR/NFR is renumbered or weakened)
- **Date:** 2026-08-16
- **Scope:** Migration of the Python FastAPI sidecar to an in-process Rust backend
  (Tauri commands + events), adoption of `czkawka_core` as the scanning engine, and
  integration of the 14 czkawka scan tools (ADR-11..16).

## FR-41 — Native in-process backend

The application shall run all scanning, planning, and execution logic inside the
desktop process via Tauri IPC commands and events. No HTTP server, port binding,
or sidecar process shall exist at runtime.

**Acceptance:** installed binary operates fully with no listening sockets
(`ss -tlnp` shows none from the app); all 31 legacy REST routes have command
equivalents; SSE progress is replaced by `run://progress` / `tool://progress` events.

## FR-42 — Duplicate detection engine (czkawka Duplicates)

Exact duplicates shall be detected via content hashing (Blake3 default, CRC32/Xxh3
selectable) with a first-4KB prehash stage and an on-disk hash cache, honoring
included/excluded directories, extension filters, and minimal file size.

**Acceptance:** byte-identical files group (superset of legacy MD5 behavior);
re-scans of unchanged libraries complete without re-hashing (cache hit); a
reference-folder member is never selected for mutation.

## FR-43 — Similar photos (perceptual)

Visually similar photos shall be detected via perceptual image hashing
(`image_hasher`: Mean/Gradient/Blockhash/DifferenceHash, hash sizes 8/16/32) with a
user-visible similarity level. The legacy Sensitivity presets map to similarity
levels: `Balanced-Strict → VeryHigh`, `Balanced → High`, `Balanced-Loose → Medium`.

**Acceptance:** on the SPEC §11 corpus, re-saved/re-encoded pairs group and
distinct captures (crops, bursts) do not (NFR-1/NFR-2 preserved); RAW formats
decode via the bundled Rust decoder when opted in.

## FR-44 — Similar videos

Similar videos shall be detected via the pure-Rust audio-fingerprint engine
(chromaprint) introduced in czkawka 12. Documented limitation: silent videos or
videos with altered audio tracks may be missed (legacy keyframe matcher retired;
fallback remains pluggable per ADR-14).

## FR-45 — Clean/health tool group

The app shall provide: Empty Folders, Empty Files, Temporary Files, Invalid
Symlinks, Broken Files, Bad Extensions scans. `health_check` becomes the composite
of Broken Files + Empty Files + Invalid Symlinks + Bad Extensions and returns a
four-section report superseding `{scanned, zero_byte, unreadable}`.

## FR-46 — Reference folders

Any tool scan shall accept reference directories whose entries are compared against
but locked from selection/mutation (czkawka reference-folder semantics).

## FR-47 — Tool session lifecycle

Each tool invocation shall be a cancellable session: scan (with progress events),
inspect (paginated results), select (rule-based), act. Acting must convert the
selection into a validated, rollback-protected, append-only, undoable Operation
batch (golden rule, ADR-16). Czkawka's own delete helpers shall never be called.

## FR-48 — Paginated tool results

Tool results shall be fetched in pages (200–500 rows) via a session cursor;
result sets of 200 000+ entries must not stall the UI.

## FR-49 — Standalone tool: Same Music

Detect duplicate music by tags (artist/title/album) by default; content
fingerprint comparison available as an explicit opt-in (slow on large libraries).

## FR-50 — Standalone tool: Big Files

List the N largest files under the scanned roots with a configurable N and minimum size.

## FR-51 — Bad Names detection + sanitizer pairing

Detect files with problematic names (czkawka) and offer the existing three rename
styles (lowercase/title/underscore) via the preview→confirm pipeline.

## FR-52 — EXIF removal (non-destructive)

Strip EXIF metadata by writing cleaned copies to a user-chosen output folder.
Originals shall never be mutated in place (FR-30/31 safety posture preserved).

## FR-53 — Legacy history continuity

An existing `~/.media-organizer/history.db` shall be migrated forward on first
run of the Rust build; undo history remains readable (FR-33..37 contracts intact).

## FR-54 — Cancellation semantics

Every scan and run shall be cancellable within ~1s via a stop flag; a cancelled
run transitions to `discarded` and persists no partial mutations.

---

*Existing FR-1..40 and NFR-1..15 remain the governing requirements; this addendum
extends the surface. FR-40's loopback clause is trivially satisfied (no server).*
