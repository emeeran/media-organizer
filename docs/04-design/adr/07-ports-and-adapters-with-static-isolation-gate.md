# ADR 07: Ports & Adapters with a static isolation gate for domain purity

- **Status:** Accepted
- **Date:** 2026-08-12
- **Resolves deferred item:** Architectural enforcement of NFR-13 (Domain Isolation)
- **Requirements:** NFR-13, NFR-4, FR-11, FR-36

## Context

The domain model (DOMAIN/CONTEXT_MAP) is the asset that must stay stable as decoders, storage,
and OS specifics change. NFR-13 requires that the domain layer contain **no** direct
third-party EXIF/video library imports and **no** raw `os.*`/side-effecting calls — all such
concerns sit behind Anti-Corruption Layers (BC-7 metadata, BC-8 filesystem). This is not just
tidiness: it is what makes the *decoder-independent test strategy* possible (the core algorithms
can be tested with fake fingerprinters and pure domain calls, without Pillow/PyAV), and what
makes future swaps (a new video decoder, a different history store, splitting BC-1 per ADR 02)
local to their adapter.

The risk is that without enforcement, "pure domain" erodes: a stray `import` or `os.stat` in
`domain/` silently couples the core to a library or the OS, and the property is lost.

**Decision drivers:**

- NFR-13 (AC: static import analysis of `domain/` shows zero third-party EXIF/video imports and
  zero `os.*` side-effect calls).
- NFR-4 / FR-11 (deterministic planning depends on the domain being a pure function of inputs).
- Testability and swap-ability (the basis for ADR 02's revisit trigger and ADR 03's calibrated
  thresholds).

## Decision

Adopt **Ports & Adapters (hexagonal) layering** with a **machine-checked isolation gate**:

- `domain/` is pure: value objects, aggregates, and the pure algorithms (detection over
  fingerprints, selection, organization, disposition, batch planning, history/undo services).
  It depends only on its own `ports.py` `Protocol` interfaces (`Fingerprinter`,
  `MetadataReader`, `FilesystemGateway`, `Geocoder`, `Clock`, `HistoryStore`) — never on a
  concrete adapter, third-party lib, or `os.*`.
- `adapters/` are the ACLs: the *sole* place third-party decoders (Pillow/pillow-heif/rawpy/PyAV
  — ADR 10), the offline geocoder (ADR 05), the clock, and the **sole** `os.*` filesystem side
  effects (`adapters/fs.py`, BC-8) live.
- `infra/` holds DB engine/models and the job manager; `api/` holds the FastAPI routers.

**The gate:** a static analysis check (CI / `make`) asserts that `domain/` imports no
third-party package and calls no side-effecting `os.*`/`pathlib` function. This makes NFR-13's
AC an enforced invariant, not a convention. Side effects and timestamps enter the domain only
through injected ports — including an injectable `Clock` and ID provider, so the pure domain
contains no `Date.now()`/`Math.random()` analogue (this is also what makes plans deterministic,
NFR-4/FR-11).

## Consequences

**Positive:**

- The core (detection, selection, planning, undo) is unit-testable with fakes/stubs — fast,
  deterministic, no media decoders required (decoder-independent tests). This is essential given
  the precision calibration in ADR 03.
- Swapping an adapter (new decoder, online geocoder, different store, splitting BC-1) cannot
  touch the domain — exactly the seam ADR 02 relies on.
- The "sole side-effect site is `adapters/fs.py`" rule makes the safety reasoning in ADR 09
  tractable: there is exactly one place real mutation happens.

**Negative:**

- Indirection cost: more files, Protocol definitions, and dependency injection wiring than a
  flat script. Acceptable given the safety/testability payoff and the project's stated DDD
  posture.
- Discipline required to route every new external dependency through a port rather than importing
  it directly — mitigated by the static gate failing the build on violation.

**Risks & mitigations:**

- *Erosion of purity* → the static gate is the mitigation; it turns NFR-13 into a hard check.
- *Over-engineering* → ports are added only where a real external concern exists (the six listed);
  the domain internals remain plain Python.

## Alternatives Considered

### Option A — Layered architecture without enforced purity
Domain can import libraries/`os` directly; rely on convention.

- **Pros:** Less ceremony.
- **Cons:** NFR-13 is unenforced and will silently regress; the decoder-independent test
  strategy becomes impossible; future swaps become invasive. **Rejected.**

### Option B — Service-oriented / heavy DDD framework
Full event-sourced aggregates, CQRS, a DI container.

- **Cons:** Vastly more complexity than a single-process local tool warrants (violates NFR-10);
  the bounded contexts here are module boundaries, not services (ADR 02). **Rejected.**

### Option C — Put everything in one file (no layers)
A flat procedural implementation.

- **Cons:** Directly violates NFR-13 (no isolation); couples tests to real decoders; makes the
  safety reasoning in ADR 09 and the swap path in ADR 02 impossible. **Rejected.**

## Compliance trace

NFR-13 (domain purity, statically enforced), NFR-4/FR-11 (deterministic planning via injected
clock/ID + pure functions), and the structural basis for FR-36 (history port allows the durable
SQLite adapter of ADR 04). Implemented in SPEC §2.2, §6.
