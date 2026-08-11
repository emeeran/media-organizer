# ADR 05: Bundled offline reverse geocoder behind a port

- **Status:** Accepted
- **Date:** 2026-08-12
- **Resolves deferred item:** CQ1 — BC-7 locality & reverse-geocoder source
- **Requirements:** FR-19, NFR-6, NFR-7

## Context

`ByLocation` organization (FR-19) places retained files under reverse-geocoded place names
(city-level by default, A8). Reverse geocoding is the one feature in the system that *could*
depend on an external service — and that dependency collides directly with two non-functional
requirements: the tool must operate **fully offline** (NFR-6), and media content/metadata must
**not leave the local machine** (NFR-7). Even though GPS coordinates are "metadata, not
content," sending every photo's capture location to a third-party API would be a privacy
regression against the local-only posture, and would make `ByLocation` fail without network
(NFR-6 AC: a full Run including `ByLocation` completes with no network access).

**Decision drivers:**

- NFR-6 (offline operation — `ByLocation` must work with no network).
- NFR-7 (no egress of content or metadata; a test asserts no outbound sockets during a Run).
- FR-19 AC2 (graceful degradation: GPS-less files go to an unknown-location bucket).
- NFR-13 (the geocoder must sit behind an ACL/port so the domain stays pure).

## Decision

Ship a **bundled, offline reverse geocoder** — a cities dataset distributed with the package,
wrapped by the `Geocoder` adapter behind the `Geocoder` port (SPEC §6). The port contract is
`reverse(lat, lon) -> place_name | None`; no network call is ever made. Files lacking GPS
return `None` and are bucketed under `_unknown_location/` (FR-19 AC2). The dataset is
static and versioned with the release, so results are reproducible.

Because the geocoder is behind a port, an alternative adapter (e.g. a richer online service)
could be substituted without touching the domain — but the default and shipped adapter is
offline-only.

## Consequences

**Positive:**

- NFR-6 and NFR-7 are satisfied *structurally*: there is simply no egress code path to disable,
  so the "no outbound sockets" test cannot regress by accident.
- `ByLocation` works identically on a laptop with no connectivity — matching real photo-library
  usage (travel, offline archives).
- Reproducible place names (pinned dataset version) support deterministic organization paths.

**Negative:**

- City-level resolution from a bundled dataset is coarser than a full online geocoder (e.g.
  neighborhood-level). Acceptable: FR-19 defaults to city-level (A8).
- Dataset size adds to the package footprint, and dataset freshness lags real-world changes.
  Acceptable for a personal photo organizer.
- Occasional coordinate miss (a point not near any bundled city) → falls back to
  `_unknown_location/` rather than a best guess. This is the safe, graceful degradation.

**Risks & mitigations:**

- *Coarseness/miss* → documented as city-level (A8); unknown-location bucket is the spec'd
  fallback (FR-19 AC2), never a fabricated name.
- *Future need for richer geocoding* → the port seam allows swapping the adapter without domain
  changes, gated behind explicit user opt-in (to preserve NFR-7).

## Alternatives Considered

### Option A — Online reverse-geocoding API (Open Host Service)
Call an external geocoding service per GPS coordinate.

- **Pros:** Highest accuracy/resolution; always up-to-date.
- **Cons:** Violates NFR-6 (`ByLocation` fails offline) and NFR-7 (coordinates leave the
  machine); adds latency, a network dependency, rate limits, and a key/credential to manage
  (contradicts "no secrets/keys in this design", SPEC §12). **Rejected** for the default; the
  port leaves it open as an explicit, opt-in future adapter.

### Option B — Online service with local cache
Cache results to reduce repeat calls.

- **Pros:** Fewer network calls over time.
- **Cons:** First-run and cache-miss still require network (NFR-6 fails) and still egress
  coordinates (NFR-7 fails). The cache also persists location metadata to disk indefinitely.
  **Rejected** as the default for the same reasons as Option A.

### Option C — Require users to supply their own dataset
No bundled dataset; user points the tool at one.

- **Cons:** Poor default UX (NFR-10 minimal surface); FR-19 would not work out of the box.
  **Rejected.**

## Compliance trace

FR-19 (ByLocation place-name bucketing + unknown-location fallback), NFR-6 (offline
operation), NFR-7 (no egress — offline-only adapter), NFR-13 (behind the `Geocoder` port).
Implemented in SPEC §2.1, §6, §8.3, §12.
