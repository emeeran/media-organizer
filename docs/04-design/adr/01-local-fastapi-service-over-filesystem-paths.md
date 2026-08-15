# ADR 01: Local FastAPI service operating on filesystem paths

- **Status:** Superseded by ADR 11 (native Tauri commands — sidecar deleted at cutover)
- **Date:** 2026-08-12
- **Resolves deferred item:** Q16 / CQ4 — Deployment & interface model
- **Requirements:** FR-1, FR-5, FR-30, FR-31, FR-38, NFR-7, NFR-11

## Context

REQUIREMENTS §8 deferred the deployment and interface model to the design stage. The
system must recursively scan a **local** Source Tree (FR-1), keep every Media Item path
rooted under that tree (FR-5), never mutate the filesystem before explicit confirm
(FR-30/31), and operate fully offline with no content leaving the machine (NFR-7) on
Linux, macOS, and Windows (NFR-11).

The library pre-exists on local disk (DOMAIN §1.1: no device import, no cloud). So the
fundamental question is: what process boundary mediates between the caller and the local
filesystem, and how is media represented across that boundary?

**Decision drivers:**

- Media volumes are large (videos ≥ 2 GiB, libraries of 10 000+ items — NFR-8/9). Any model
  that copies media across a boundary pays bandwidth and storage it does not need.
- The dominant quality attribute is *precision/safety* (NFR-1/3/5): destructive relocation
  must be previewed, confirmed, and reversible. The interface must separate "plan" from
  "execute" cleanly.
- Privacy is mandatory (NFR-7): media content and metadata must not leave the machine.

## Decision

Ship a **local FastAPI HTTP service that operates directly on local filesystem paths**. The
client supplies an absolute `source_tree`; the server scans, detects, plans, and (on confirm)
mutates that local tree in place via moves. There is **no media upload, no object storage, and
no blob transfer over the wire** — paths are the only media reference exchanged.

Long-running work is asynchronous: `POST /runs` returns `202` with a `run_id` immediately and
produces a **non-destructive preview** (FR-30); the only mutating endpoint is
`POST /runs/{id}/confirm` (FR-31). Progress is observed by polling `GET /runs/{id}` or the
SSE stream (FR-39). See ADR 08 for the job model and ADR 06 for the binding/access boundary.

Paths over the API are absolute, OS-native strings manipulated with `pathlib` so one plan is
correct on all three OSes (NFR-11).

## Consequences

**Positive:**

- Zero media bytes cross the wire — NFR-7 privacy is satisfied structurally, and there is no
  upload latency/storage cost on large libraries (supports NFR-8/9).
- HTTP gives a clean, language-agnostic surface with auto-generated OpenAPI (FastAPI), so any
  local client (CLI, desktop shell, future GUI) can drive the same service.
- Preview/confirm separation maps naturally onto `POST /runs` (plan) vs `POST /runs/{id}/confirm`
  (execute), enforcing NFR-5.

**Negative:**

- The service mutates a real local filesystem, so reachability == destructive power. This
  forces the loopback-only binding + path allowlist decision (ADR 06).
- Absolute local paths appear in `RunPreview`/report/`Error` payloads. This is acceptable only
  because of loopback binding (ADR 06) — it would be a disclosure risk on a broadly-bound host.
- The model assumes one local user owns both the service and the Source Tree; multi-tenant or
  remote use is explicitly out of scope.

**Risks & mitigations:**

- *Accidental remote exposure* → mandated loopback binding documented as a hard requirement,
  not an overridable default (SPEC §2.1).
- *Path manipulation escapes (`..`, symlinks)* → `ALLOWED_ROOTS` allowlist + `Path.resolve()`
  rooting check (ADR 06, FR-5).

## Alternatives Considered

### Option A — CLI / library tool (no service)
Direct in-process invocation (e.g. `organize /home/em/Pictures`).

- **Pros:** No network surface at all; simplest mental model; trivially local-only.
- **Cons:** No way to observe long-running phases or stream progress without a process model
  (FR-39); harder to support a future GUI driving the same logic; no standardized contract
  surface; blocking the caller for a 10-minute Scan+Detect (NFR-8) is poor UX.

### Option B — Web/desktop app with blob upload
Client uploads media to a server/cloud, which scans and returns a plan.

- **Pros:** Decouples client storage from the library; familiar web model.
- **Cons:** Directly violates NFR-7 (content leaves the machine); pays full upload bandwidth
  and duplicate storage for 10 000+ items / multi-GB videos (kills NFR-8/9); contradicts the
  "library pre-exists locally" assumption in DOMAIN §1.1. **Rejected.**

### Option C — gRPC / native IPC service
Local daemon over a binary protocol or Unix domain socket.

- **Pros:** Strong typing; slightly less overhead than HTTP/JSON.
- **Cons:** Loses FastAPI's auto-generated OpenAPI/docs and broad client reach; gains nothing
  for a loopback, low-volume control plane (the media never moves over the wire anyway). The
  complexity is not justified at this scale.

## Compliance trace

FR-1 (recursive scan of a supplied tree), FR-5 (rooted paths), FR-30 (preview with no side
effects), FR-31 (confirm before move), FR-38 (Run orchestration exposed over HTTP), NFR-7
(no egress — content stays local), NFR-11 (OS-agnostic `pathlib` paths). Implemented in
SPEC §2.1, §3.1, §5.
