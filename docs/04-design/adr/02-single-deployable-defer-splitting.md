# ADR 02: Single deployable now; split only if detection becomes CPU-bound

- **Status:** Accepted (revisit on trigger)
- **Date:** 2026-08-12
- **Resolves deferred item:** CQ2 — Single vs. split services
- **Requirements:** FR-38, NFR-8, NFR-9, NFR-10, NFR-14

## Context

CONTEXT_MAP identifies eight bounded contexts (BC-1 Duplicate Detection … BC-8 Filesystem
Gateway). A natural architectural question is whether each context — or at least the
computationally heavy BC-1 (perceptual fingerprinting of photos and videos) — should be its
own deployable service, or whether the whole pipeline runs in one process.

The detection step is CPU- and I/O-intensive (DCT/hash computation, PyAV keyframe decode —
SPEC §8.1) and has the largest library-scale target: Scan+Detect over 10 000 items in ≤ 10 min
(NFR-8), with bounded memory while streaming multi-GB videos (NFR-9). That is precisely the
kind of workload that *can* later justify extraction to a dedicated worker pool.

**Decision drivers:**

- NFR-10 (minimal interface / operational surface): fewer moving parts, fewer failure modes.
- NFR-14 (non-aborting runs): a single process with one SQLite history store keeps the
  transactional, append-only history (ADR 04) and the executing worker co-located, so atomic
  execute + history append is one transaction (FR-29/32).
- The product is a local, single-user tool (ADR 01) — there is no horizontal-scale demand yet.

## Decision

Ship **one FastAPI deployable** containing all eight BCs (the layered package in SPEC §2.2).
The async job manager (`infra/jobs.py`) runs the Run pipeline as an in-process `asyncio.Task`
(ADR 08). Detection runs in the same process, behind the `Fingerprinter` port so it can be
swapped or offloaded later without touching the domain (NFR-13).

**Revisit trigger (explicit, not vague):** extract BC-1 into a separate worker
service/process pool **only if** the calibrated Scan+Detect target (NFR-8) cannot be met on
the reference corpus, or if detection CPU contention visibly degrades the API control plane.
The `Fingerprinter` port is the seam for that extraction; the domain layer would not change.

## Consequences

**Positive:**

- One process, one SQLite file, one transaction for execute+history — the atomicity and
  reversibility guarantees (FR-29, NFR-3) are simplest to implement and verify with a single
  store co-located with the worker.
- Minimal operational surface (NFR-10): no broker, no inter-service auth, no networked failure
  modes for a single-user local tool.
- The ports-and-adapters boundary (ADR 07) leaves the split option open at low cost.

**Negative:**

- A runaway or long detection job shares the event loop / process with the API; a pathological
  corpus could make `/health` or status polling sluggish. Mitigated by running blocking decode
  in a thread/subprocess off the event loop (ADR 08) and by the robustness rules (NFR-14).
- If the split trigger fires later, the in-process `HistoryStore` assumption (single writer to
  SQLite) must be revisited.

**Risks & mitigations:**

- *Premature optimization* of splitting now would add operational cost with no current benefit —
  deferred deliberately.
- *Single-writer SQLite contention* under future concurrency is bounded by documenting the
  trigger rather than fixing a non-existent problem.

## Alternatives Considered

### Option A — Split BC-1 (detection) into its own service now
Detection as a separate process/queue worker; the API service enqueues fingerprint jobs.

- **Pros:** Isolates CPU-heavy work; independent scaling of detection; clean failure isolation.
- **Cons:** Requires a broker/queue (Redis, or a DB-backed queue), inter-process contracts,
  distributed handling of atomic execute+history (breaks the single-transaction simplicity of
  FR-29/32), and additional operational burden — none of which is justified for a local,
  single-user tool with no measured scaling problem. **Rejected for now** (kept as the revisit
  path).

### Option B — Microservices per bounded context
One service per BC-1…BC-8.

- **Pros:** Maximal decoupling; independent deployability.
- **Cons:** Massive operational overhead and distributed-transaction complexity for a local
  filesystem tool. The bounded contexts here are in-process module boundaries (enforced by
  NFR-13 static checks), not deployment boundaries. **Rejected.**

## Compliance trace

FR-38 (one Run pipeline orchestrated end-to-end), NFR-8/9 (performance addressed by streaming
decode in ADR 10, not by deployment shape), NFR-10 (minimal operational surface), NFR-14
(single-process robustness). Implemented in SPEC §2, §9.
