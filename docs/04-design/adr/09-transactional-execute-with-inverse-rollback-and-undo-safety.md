# ADR 09: Transactional execute with inverse-rollback and fingerprint undo-safety

- **Status:** Accepted
- **Date:** 2026-08-12
- **Resolves deferred item:** Atomicity & reversibility strategy for a destructive filesystem tool
- **Requirements:** FR-28, FR-29, FR-32, FR-33, FR-34, FR-35, NFR-3, NFR-15

## Context

This is the safety-critical core. The product's dominant quality attribute is *reversibility*
(NFR-3): every executed batch must be fully invertible, and Undo must never destroy a file it
did not create. But execution is a batch of real `MOVE`s on a local filesystem that the tool
does not exclusively own — the user (or another process) can change the tree between preview and
confirm, between confirm and undo, and across restarts (FR-36). Three hazards must be handled:

1. A move fails partway through a batch → the tree is left half-mutated (violates FR-29/NFR-3).
2. Between execute and undo, the destination file is edited externally → a naive undo would
   overwrite the user's edit (violates FR-35).
3. Between execute and undo, a *new* file lands on the original (now-empty) source path →
   moving back would clobber it (a gap in NFR-3).

**Decision drivers:**

- FR-29 (atomic execution — on-disk state matches the validated plan exactly).
- FR-35 / NFR-3 (refuse Undo on external modification; never overwrite a file the tool didn't
  create; after a successful Undo, affected paths match pre-batch state).
- NFR-15 (any valid execution order yields the same final state).

## Decision

Execute and undo as **transactional batches of invertible MOVEs** with reverse-order rollback,
guarded by a **content-fingerprint undo-safety snapshot** and an **original-source-path-free
check**. All real mutation goes through the single `FilesystemGateway` (ADR 07).

**Execute (FR-29):**
1. **Pre-execution validation (FR-28):** before any side effect, assert the set of destinations
   is globally duplicate-free (NFR-15), no destination collides with a pre-existing on-disk path
   that isn't a source being moved away, every non-KEEP op has a well-formed inverse (MOVE's
   inverse is `MOVE(dst, src)`), and every source/destination is rooted under an allowed root
   (ADR 06). Failure ⇒ refuse, change nothing.
2. **Apply in `seq` order.** Same-disk moves use a single atomic `rename`; copy+delete fallback
   is allowed only within the same allowed root.
3. **Rollback on failure:** on any exception, apply the inverse of already-applied ops in
   *reverse* `seq` order, transition the Run to `failed`, and write **no** History batch — the
   batch is all-or-nothing (NFR-3). On success, append exactly one History batch (FR-32) in the
   same transaction (ADR 04).

**Undo-safety snapshot (FR-35):** at execute time, store `dest_size_at_exec` and
`dest_fingerprint_at_exec` on each operation. Before inverting a MOVE, re-read the destination
and compare `(size, quick_fingerprint)`; any mismatch ⇒ refuse with `external_modification`,
leave the file intact, append no `undo_events` row.

**Original-source-path-free check (NFR-3):** the forward MOVE left the original `source` empty;
before moving back, the gateway asserts that path is *still* empty. If it is now occupied (a new
capture landed there between execute and undo — realistic because history persists across
restarts, FR-36), refuse with `source_path_occupied`, leave the destination intact, and append
no `undo_events` row. This closes the last gap in "Undo never overwrites a file it did not
create."

**Order independence (NFR-15):** because the validated batch is collision-free and each op's
source is distinct from every other op's destination, any topological order yields the same
final state.

## Consequences

**Positive:**

- A mid-batch failure cannot leave a half-mutated tree: rollback restores the pre-batch state and
  nothing is recorded (FR-29, NFR-3).
- Undo is safe against both external edits (FR-35) and externally-occupied original paths
  (NFR-3) — it fails closed rather than destroying data.
- MOVE (not copy) keeps execute fast and keeps disk usage flat; the atomic `rename` is the
  natural filesystem primitive for reversible relocation.
- The snapshot columns give auditors the data to see *why* an undo was refused (NFR-12).

**Negative:**

- Inverse-rollback is best-effort against filesystem errors: if rollback itself fails (e.g.
  permissions changed mid-batch), the tree may be partially reverted. This is inherent to any
  filesystem transaction; mitigated by validation-before-touch (FR-28) and by leaving the Run in
  `failed` with full error detail for manual recovery.
- `source_path_occupied` / `external_modification` refusals mean Undo is *not* unconditional — by
  design (FR-35). Users may need to resolve conflicts manually; this is the correct
  safety-over-convenience tradeoff.
- Copy+delete fallback (cross-volume within an allowed root) is not a single atomic primitive;
  its failure window is handled by the same rollback discipline.

**Risks & mitigations:**

- *Partial rollback failure* → validate-first discipline minimizes the surface; `failed` state
  with diagnostics; atomic `rename` preferred.
- *TOCTOU between snapshot read and move* → accept a tiny window; the snapshot is a safety net,
  not a lock, and precision/safety posture prefers refusing over guessing.
- *Destination quietly swapped for an identical-bytes file* → `quick_fingerprint` (size + partial
  hash) catches size/structure changes; full content equality is out of scope for the safety
  check.

## Alternatives Considered

### Option A — Copy-then-delete-on-confirm (non-destructive until "delete originals")
Copy files to destinations on confirm; delete originals only in a later "commit" step.

- **Pros:** Trivially reversible until the second step; original deletion is explicit.
- **Cons:** Doubles disk usage during the window (severe for 10 000+ items / multi-GB videos,
  NFR-8/9); a two-phase user model conflicts with FR-31's single confirm; leaves duplicate
  copies that the user must remember to clean up. **Rejected.**

### Option B — Send duplicates to an OS "trash"/recycle bin
Rely on the platform trash for reversibility instead of bespoke Undo.

- **Pros:** Reuses OS-level restore.
- **Cons:** Loses LIFO batch undo (FR-33/34), the append-only audit history (FR-37), and
  cross-restart Undo of a specific batch (FR-36); trash semantics differ across Linux/macOS/
  Windows (NFR-11); organized (non-quarantine) moves aren't "trash." **Rejected** as the primary
  mechanism.

### Option C — Journaling/WAL at the filesystem level
Rely on a transactional/overlay filesystem.

- **Pros:** Strongest atomicity.
- **Cons:** Not portable or reliably available across the three OSes (NFR-11); would force an OS
  dependency and bypass the `FilesystemGateway` seam. **Rejected** (relies on platform features
  we cannot assume).

### Option D — Two-phase copy + manifest, no inverse math
Maintain a manifest and replay it forward/backward without computing per-op inverses.

- **Cons:** Essentially reinvents the inverse/rollback design with less locality; the per-op
  inverse (kept in the `Operation`/`OperationRow`) is already required for audit (NFR-12) and is
  the natural unit for LIFO undo (FR-33/34). **Rejected** as duplicative.

## Compliance trace

FR-28 (pre-execution validation, change nothing on failure), FR-29 (atomic execute with
rollback), FR-32 (one history batch on success, none on failure), FR-33/34 (LIFO undo of the
latest batch), FR-35 (refuse on external modification), NFR-3 (full reversibility except where
FR-35 safety refusal applies), NFR-15 (order-independent, collision-free batch). Implemented in
SPEC §7.1, §7.2, §8.5, §8.6.
