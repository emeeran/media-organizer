# ADR 08: In-process async job manager with polling + SSE progress

- **Status:** Superseded by ADR 11 (events replace SSE)
- **Date:** 2026-08-12
- **Resolves deferred item:** Run lifecycle / progress-delivery integration pattern (FR-38/39)
- **Requirements:** FR-30, FR-31, FR-38, FR-39, NFR-5, NFR-10, NFR-14

## Context

A Run is a multi-phase, potentially long pipeline (Scan → Detect → Select → Organize → plan →
Preview → [on confirm] Execute → record) with a target of ≤ 10 minutes over 10 000 items
(NFR-8). The HTTP request that starts a Run must return immediately (FR-30: `POST /runs` only
plans and produces no side effects), while the caller must be able to observe which phase is
active and that it has not stalled (FR-39). Two design questions follow: *where* does the
long-running work execute, and *how* is progress delivered to the client?

**Decision drivers:**

- FR-38 (one Run orchestrated as the stated pipeline) and FR-39 (observable progress).
- NFR-5 (no side effects before confirm — preview and execute must be cleanly separable phases).
- NFR-10 (minimal operational surface — no extra infrastructure).
- NFR-14 (a bad item must not abort the Run — the worker must be resilient).

## Decision

Drive each Run as an **in-process `asyncio.Task`** managed by `infra/jobs.py`, modeled as an
explicit asynchronous state machine
(`created → scanning → detecting → planning → previewed →[confirm]→ confirming → executing → executed`,
plus `failed`/`discarded`). `POST /runs` enqueues the task and returns `202` + `run_id` instantly;
the task performs Scan→…→Preview and persists the plan at `previewed` with **zero** filesystem
side effects (FR-30, NFR-5). The single mutating transition is triggered later by
`POST /runs/{id}/confirm` (FR-31).

**Progress delivery** supports two clients:
- **Server-Sent Events** at `GET /runs/{id}/events` — emits `ProgressEvent` payloads on phase
  transitions and every N processed items (FR-39), closing at a terminal state.
- **Polling fallback** at `GET /runs/{id}` for clients that cannot consume SSE.

Blocking decode work (PyAV/Pillow, ADR 10) is run off the event loop (thread/subprocess) so the
control plane (status polling, `/health`) stays responsive and a single unreadable item is
reported/skipped rather than killing the task (NFR-14).

## Consequences

**Positive:**

- No broker/queue infrastructure (NFR-10): the lifecycle, state machine, and progress bus all
  live in one process, consistent with the single-deployable choice (ADR 02).
- Clean preview/confirm separation maps onto the state machine: `previewed` is a real, validated,
  persisted checkpoint with no side effects (FR-30/31, NFR-5).
- Both push (SSE) and pull (poll) clients are supported with one progress model (FR-39).

**Negative:**

- In-memory task state is lost on process crash. This is acceptable because *committed* state
  (Run rows, persisted plans, history) is in SQLite (ADR 04): a crashed Run is `failed` on
  restart; an executed batch survives and is still undoable (FR-36). Only a not-yet-persisted
  in-flight preview must be re-submitted.
- `asyncio` tasks share one event loop; unguarded blocking work would stall progress. Mitigated
  by off-loading decode and by NFR-14 skip-on-error discipline.
- SSE adds a long-lived connection per observing client; fine for a single-user local service.

**Risks & mitigations:**

- *Crash mid-Run* → durable DB is the source of truth; no side effects occurred before confirm, so
  a crash during planning is fully recoverable by re-running (NFR-5).
- *Stalled task* → progress events every N items (FR-39) make stalls observable; `failed` state
  records the error.
- *Concurrency* → single-process single-writer history (ADR 04) avoids write contention.

## Alternatives Considered

### Option A — External task queue (Celery / RQ / Dramatiq + Redis)
Offload Run execution to a broker-backed worker pool.

- **Pros:** Durable jobs; horizontal workers; mature retry.
- **Cons:** Adds a broker (Redis) and worker process to operate — violates NFR-10 minimal surface
  for a local single-user tool; complicates the atomic execute+history transaction (ADR 04)
  across process boundaries. **Rejected** (kept conceptually as a future path if ADR 02's split
  trigger fires).

### Option B — Synchronous blocking request
`POST /runs` blocks until preview is complete, then returns the full `RunPreview`.

- **Pros:** Simplest possible control flow.
- **Cons:** Blocks the caller for up to ~10 minutes (NFR-8) with no way to observe progress →
  violates FR-39 and gives a poor (apparent-hang) UX; HTTP timeouts would kill long Runs.
  **Rejected.**

### Option C — WebSocket instead of SSE
Bidirectional stream for progress (and maybe control).

- **Pros:** Bidirectional; richer than SSE.
- **Cons:** Overkill for a one-way progress feed; SSE is simpler, auto-reconnects, and needs no
  client library; WebSocket adds framing/keepalive complexity for no current benefit. **Rejected**
  in favor of SSE + polling fallback.

## Compliance trace

FR-30 (preview, no side effects — `previewed` checkpoint), FR-31 (confirm triggers execute),
FR-38 (Run pipeline as a state machine), FR-39 (ProgressEvent via SSE + polling), NFR-5 (no
mutation before confirm), NFR-10 (no extra infra), NFR-14 (skip-on-error, non-aborting).
Implemented in SPEC §2.3, §5.2–5.4, §9.
