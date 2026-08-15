# ADR 15: In-process security boundary

- **Status:** Accepted
- **Date:** 2026-08-16
- **Revises:** ADR 06 (loopback binding + path allowlist)

## Context

ADR 06 secured an HTTP service with loopback-only binding plus a path allowlist.
With the sidecar deleted (ADR 11) there is no socket to bind — half of that ADR
retires. The filesystem side of the boundary remains essential: the UI must never
cause reads/writes outside user-configured roots.

## Decision

- The **path allowlist stays** and is enforced in the Rust command layer: every
  command taking a path validates it against configured roots before touching
  the fs (semantics unchanged from `infra/security.py`; empty allowlist refuses).
- Loopback binding is retired — no server exists.
- No `tauri-plugin-fs` and no fs capabilities granted to the webview; the
  frontend only ever sends logical requests, never paths it can act on directly
  except allowlist-validated ones for thumbnails.
- CSP remains null only because the SPA is same-origin bundled content with no
  remote resources (unchanged posture; revisit if remote content is ever added).

## Consequences

- One less attack surface (no socket), one retained guardrail (allowlist).
- `path_not_allowed` error codes flow exactly as before (frontend unchanged).
