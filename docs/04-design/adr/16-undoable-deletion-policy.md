# ADR 16: All mutations flow through Operation batches — undoable deletion

- **Status:** Accepted
- **Date:** 2026-08-16
- **Requirements:** FR-23..37, FR-47

## Context

czkawka's UI deletes selected files directly (its `delete_files`). Our entire
safety posture — preview → confirm → atomic execute with rollback → append-only
history → LIFO undo with fingerprint refusal (FR-28..37) — depends on every
filesystem mutation being a recorded, reversible `Operation`.

## Decision

**Golden rule: czkawka is a scanner only.** Its destructive helpers are never
called and are not re-exported by `mo-tools`. Every mutation from every tool
(dedupe quarantine, tool "delete", organize moves, converter cleanup) becomes:

1. A validated `Operation` batch (FR-28: collision-free, one keeper per group).
2. Executed with inverse rollback on failure (FR-29), live progress (FR-39).
3. Recorded append-only (FR-37).
4. Undoable under LIFO discipline with fingerprint/size refusal (FR-35).

"Delete" in the entry bar means **move to an app-data trash folder** —
restorable via the same undo pipeline (and out of the library immediately).
Permanent deletion does not exist in v1.0.

## Consequences

- No new unsafe paths; 14 tools inherit the existing safety guarantees.
- Trash accumulates in app data; maintenance (`run_maintenance`) prunes it.
- Slightly more I/O than unlink — acceptable for a safety-first organizer.
