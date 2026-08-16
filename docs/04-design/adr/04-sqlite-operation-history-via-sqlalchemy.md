# ADR 04: SQLite (via SQLAlchemy 2.x) for Operation History

- **Status:** Extended by ADR 13 (rusqlite, schema reused verbatim)
- **Date:** 2026-08-12
- **Resolves deferred item:** CQ3 — History storage medium
- **Requirements:** FR-29, FR-32, FR-33, FR-34, FR-35, FR-36, FR-37, NFR-3, NFR-12

## Context

Operation History is the backbone of the reversibility guarantee. The *contract* is fixed by
the FRs — on execute, record an append-only batch with enough data to invert every operation
(FR-32); support LIFO `undoLast()` and `undo(batch_id)` (FR-33/34); survive process restarts
(FR-36); and be append-only / never delete past records (FR-37). Execute itself must be atomic
with the history write (FR-29, NFR-3), and records must be auditable (NFR-12). What is *not*
fixed is the storage medium.

The constraints point firmly at a local, transactional store: the product is a single-user
local service (ADR 01/02) that must persist across restarts with strict atomicity and ordering.

**Decision drivers:**

- Atomicity: execute writes the batch + operations in one all-or-nothing transaction (FR-29).
- Append-only integrity with an immutable audit trail (FR-37, NFR-12).
- LIFO ordering queries: "latest executed-and-not-undone batch" (FR-33/34).
- Persistence across restarts with zero extra infrastructure (FR-36, NFR-10).

## Decision

Persist Operation History — and Run plans — in a **single local SQLite database file**
(`HISTORY_DB_PATH`, default `~/.media-organizer/history.db`), accessed through **SQLAlchemy 2.x**
declarative ORM. Both history and the persisted preview live in the same DB so that `confirm`
re-validates and applies the exact stored plan without re-scanning (closing the "tree changed
between preview and confirm" gap).

Integrity is enforced at this layer (SPEC §7.2):

- **Append-only (FR-37):** `batches`, `operations`, and `undo_events` are INSERT-only in the
  application path; undone status is recorded by *appending* an `undo_events` row (a true
  ledger), never by editing history. A SQLite trigger `tr_no_update_operations` raises on any
  `UPDATE` of `operations`.
- **LIFO (FR-33/34):** `batches.seq` is `UNIQUE` and globally monotonic; the undo target is
  `max(seq) where not exists undo_events`; `undo(batch_id)` refuses with `lifo_violation` unless
  the target is the latest.
- **Atomic execute (FR-29):** batch + operations written in a single `BEGIN … COMMIT`.
- **Undo safety (FR-35):** `dest_size_at_exec` and `dest_fingerprint_at_exec` snapshots are
  captured at execute time and re-checked before any inverse move (see ADR 09).

## Consequences

**Positive:**

- Transactions give real atomicity for execute+history (FR-29) and unique-constraint /
  trigger-backed enforcement of append-only (FR-37) and LIFO (FR-33/34) — invariants are
  enforced by the store, not just application discipline.
- A single file is trivially portable, backup-able, and inspection-friendly (`sqlite3` CLI),
  which directly serves auditability (NFR-12) and "survives restarts" (FR-36) with **no
  infrastructure** (NFR-10).
- SQLAlchemy 2.x keeps the ORM typed/Pydantic-aligned and swappable (consistent with NFR-13).

**Negative:**

- SQLite is single-writer; concurrent Runs writing history serialize. Acceptable for a
  single-user local tool; the revisit trigger in ADR 02 covers future scaling.
- Schema evolution requires migrations (Alembic) once shipped; not yet wired but the ORM makes
  it straightforward.
- The DB file is a single point of failure — corruption loses history. Mitigated by the
  transactional/append-only design and by being a plain file users can back up.

**Risks & mitigations:**

- *Concurrent writers* → single-process assumption (ADR 02); `seq` uniqueness + transactions
  make races detectable.
- *Silent history edits* → trigger + INSERT-only discipline (FR-37) make it impossible via the
  application path.

## Alternatives Considered

### Option A — Append-only log file (JSONL / CSV)
One record per line, appended on execute/undo.

- **Pros:** Maximally simple; human-readable; trivially append-only.
- **Cons:** No transactions → cannot make execute+history atomic (FR-29) without a fragile
  custom two-phase scheme; LIFO and "latest not-undone" require scanning the whole file each
  time (FR-33/34); no integrity constraints (FR-37 relies on convention, not enforcement);
  partial writes on crash corrupt the tail. **Rejected** for lacking transactional atomicity.

### Option B — Embedded key-value store (e.g. a `dbm` / flat pickle / per-batch JSON files)
One file/record per batch under a history directory.

- **Pros:** No schema; easy append.
- **Cons:** Same lack of cross-record transactions and ordering queries as Option A; no
  relational constraints; harder to query/audit (NFR-12). **Rejected.**

### Option C — A server database (Postgres/MySQL)
Run a standalone DB server.

- **Pros:** Multi-writer concurrency; richest constraints.
- **Cons:** Requires operating a separate server process — violates the minimal-surface / local
  single-user posture (NFR-10, ADR 01/02) for no benefit at this scale. **Rejected.**

## Compliance trace

FR-29 (atomic execute + one history batch), FR-32 (record batch), FR-33/34 (LIFO undo via
`seq`), FR-35 (undo-safety snapshot columns), FR-36 (on-disk persistence across restart),
FR-37 (append-only + trigger), NFR-3 (reversibility backed by durable records), NFR-12
(auditable per-operation records). Implemented in SPEC §7.
