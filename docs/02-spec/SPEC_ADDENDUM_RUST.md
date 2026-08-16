# SPEC Addendum: Rust Native Engine (v1.0)

- **Status:** Accepted (implements ADRs 11–16; satisfies FR-41..54)
- **Date:** 2026-08-16
- **Scope:** Command/event contracts replacing the REST/SSE surface, the
  czkawka detection mapping, tool-session semantics.

## 1. Command surface (supersedes §38 REST routes)

Runs: `app_health`, `get_settings`, `create_run`, `get_run`, `cancel_run`,
`confirm_run`, `override_keepers`, `discard_run`, `list_resumable`,
`resume_run`, `discard_checkpoint`, `run_report`, `undo_last`, `undo_batch`,
`list_history`, `get_history_entry`, `get_thumbnail` (binary IPC).

Tool sessions: `tool_scan(tool, params) -> ticket`, `tool_stop`,
`tool_results(ticket, offset, limit)` (paginated), `tool_selection_apply(rule)`,
`tool_toggle_select`, `tool_act_quarantine`, `tool_discard`.

Utilities: `convert_preview/run`, `empty_dirs_preview/run`, `health_check`,
`sanitize_preview/run`, `exif_remove`, presets CRUD, `run_maintenance`,
`get/put_schedule`.

Error values keep the `OrganizerError.code` strings (`lifo_violation`,
`path_not_allowed`, …) one-for-one with the Python era.

## 2. Events (replace SSE)

- `run://progress` — `{run_id, phase, current, total, message}`; phase
  vocabulary unchanged (`scanning|detecting|planning|executing|previewed`).
- `run://state` — terminal transitions: previewed / executed / failed /
  discarded.
- `tool://state` — `{ticket, state: running|done|stopped|failed, groups, flats}`.

## 3. Detection mapping (ADR-12)

| Legacy | Rust engine |
|---|---|
| MD5 exact dupes | czkawka Duplicates, Blake3 + 4KB prehash + cache (FR-42) |
| DCT-pHash + aHash + histogram | SimilarImages, Gradient hash 16×16, Lanczos3 |
| Keyframe pHash videos | SimilarVideos (similario visual windows) (FR-44) |

Sensitivity → max Hamming distance at hash 16: `Balanced-Strict→2`,
`Balanced→4`, `Balanced-Loose→8`. Acceptance: corpus precision/recall
(NFR-1/2) — the M4/M5 test corpora encode the gates.

## 4. Tool sessions

Scans run on blocking threads with an `AtomicBool` stop flag wired into
czkawka's cancellation check (FR-54). Results persist in-memory behind
per-session mutexes and serve paginated (FR-48). Every mutation from any tool
converts the selection into a validated Operation batch executed with inverse
rollback and appended to history (ADR-16) — `tool_act_quarantine` is the
reference implementation.
