# Architecture Decision Records (ADRs)

> Stage 4 artifact (optional, not gated). Derived from `docs/02-spec/SPEC.md`. Each record uses
> the MADR format (Context · Decision · Consequences · Alternatives Considered) and cites the
> `FR-x` / `NFR-x` that motivate it. Only genuinely significant decisions are recorded;
> mechanical details (e.g. the ` ({c})` collision-token shape, `ByDate` local-civil-date
> semantics, tie-break chains) live in the SPEC, not here.

These ADRs formalize the tradeoffs behind the spec's deferred decisions
(SPEC §1.1: Q16/CQ4, CQ1, CQ2, CQ3, Q1/Q11) and the major framework / data-store / integration /
security / scaling choices.

| # | Title | Category | Resolves | Primary reqs |
| - | ----- | -------- | -------- | ------------ |
| 01 | [Local FastAPI service over filesystem paths](01-local-fastapi-service-over-filesystem-paths.md) | Deployment / interface | Q16 / CQ4 | FR-1, FR-38, NFR-7, NFR-11 |
| 02 | [Single deployable now; split only if detection becomes CPU-bound](02-single-deployable-defer-splitting.md) | Scaling | CQ2 | FR-38, NFR-8/9/10 |
| 03 | [Two-stage perceptual signature for duplicate detection](03-two-stage-perceptual-signature-for-duplicate-detection.md) | Core algorithm | Q1 / Q11 | FR-8/10/11, NFR-1/2/9 |
| 04 | [SQLite (via SQLAlchemy 2.x) for Operation History](04-sqlite-operation-history-via-sqlalchemy.md) | Data store | CQ3 | FR-29/32–37, NFR-3/12 |
| 05 | [Bundled offline reverse geocoder behind a port](05-bundled-offline-reverse-geocoder.md) | Integration / privacy | CQ1 | FR-19, NFR-6/7 |
| 06 | [Loopback-only binding + path allowlist as the security boundary](06-loopback-binding-and-path-allowlist-as-security-boundary.md) | Security | Security model | NFR-5/7, FR-5/28/31 |
| 07 | [Ports & Adapters with a static isolation gate for domain purity](07-ports-and-adapters-with-static-isolation-gate.md) | Architecture pattern | NFR-13 | NFR-13/4, FR-11 |
| 08 | [In-process async job manager with polling + SSE progress](08-in-process-async-jobs-with-sse.md) | Integration / interface | FR-38/39 | FR-30/31/38/39, NFR-5/10/14 |
| 09 | [Transactional execute with inverse-rollback and fingerprint undo-safety](09-transactional-execute-with-inverse-rollback-and-undo-safety.md) | Safety / atomicity | Atomicity & reversibility | FR-28/29/32–35, NFR-3/15 |
| 10 | [Python-wheel media decode stack (streaming, no external binary)](10-python-wheel-media-decode-stack-no-external-binary.md) | Frameworks / portability | Decode dependency strategy | FR-3/6/8/10, NFR-9/11/14 |
| 11 | [Native Tauri commands and events replace the HTTP/SSE sidecar](11-native-tauri-commands-over-http-sse.md) | Deployment / interface | Rust migration | FR-38/39, FR-41 |
| 12 | [czkawka_core as the scanning/detection engine](12-czkawka-core-as-detection-engine.md) | Core algorithm | 14-tool integration | FR-8..11, FR-42..44 |
| 13 | [rusqlite (bundled) for persistence](13-rusqlite-embedded-persistence.md) | Data store | Rust persistence | FR-29/32..37, FR-53 |
| 14 | [Rust media decode stack](14-rust-media-decode-stack.md) | Frameworks / portability | Decode dependency strategy | FR-3/6/40 |
| 15 | [In-process security boundary](15-in-process-security-boundary.md) | Security | Security model | NFR-5/7, FR-28/31 |
| 16 | [All mutations flow through Operation batches (undoable deletion)](16-undoable-deletion-policy.md) | Safety / atomicity | Tool-suite safety | FR-23..37, FR-47 |

## How these relate

- **ADR 01** sets the deployment shape; **ADR 02** defers splitting it; **ADR 08** runs the work
  inside it.
- **ADR 06** is the security consequence of **ADR 01** (a filesystem-mutating local service).
- **ADR 07** is the structural foundation that makes **ADR 02** (swap path), **ADR 03**
  (decoder-independent tests), and **ADR 05/10** (adapter swaps) possible.
- **ADR 03** is the core algorithm; **ADR 10** is how its decode step stays portable and
  memory-bounded.
- **ADR 04** + **ADR 09** together deliver the reversibility guarantee (durable append-only
  history + transactional, safe execution/undo).

## Rust migration (v1.0) — ADRs 11–16

- **ADR 11** supersedes **01/08**: the sidecar is deleted; commands/events run in-process.
- **ADR 12** extends **03**: czkawka_core (MIT) is the scan engine behind the `mo-tools`
  wrapper; Krokiet UX concepts only, zero GPL code.
- **ADR 13** extends **04**: rusqlite reuses the schema verbatim; legacy DBs migrate forward.
- **ADR 14** supersedes **10**: kamadak-exif / image / rawler / libheif-gated HEIC /
  ffmpeg-sidecar (thumbnails only).
- **ADR 15** revises **06**: allowlist kept, loopback retired.
- **ADR 16** generalizes **09** to all 14 tools: every mutation is an undoable Operation
  batch; czkawka's delete helpers are never called.
