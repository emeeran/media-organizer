# ADR 06: Loopback-only binding + path allowlist as the security boundary

- **Status:** Revised by ADR 15 (allowlist retained; loopback retired — no server)
- **Date:** 2026-08-12
- **Resolves deferred item:** Security model for a filesystem-mutating local service
- **Requirements:** NFR-5, NFR-7, FR-5, FR-28, FR-31, FR-35

## Context

The service mutates a real local filesystem (the only mutating endpoint is
`POST /runs/{id}/confirm`, which performs real moves within the Source Tree — ADR 01). Any
client that can reach the service can therefore trigger destructive relocation. Additionally,
`RunPreview`, the skip-report, and `Error` payloads disclose **absolute local paths**, and
`RunConfig` accepts an arbitrary `source_tree`.

There is no notion of multiple users — the design assumes the same local user owns both the
service and the Source Tree (SPEC §2.1). So the security question is not "authenticate which
user" but "ensure only the local user can reach the service at all, and that even a reachable
caller cannot escape the intended directory."

**Decision drivers:**

- NFR-5/NFR-7 (no side effects before confirm; local-only data).
- FR-5 (every path rooted under the Source Tree).
- FR-28 (validate destinations before any side effect).
- The dominant safety posture: it must be hard to do something destructive by accident or from
  outside.

## Decision

Make **reachability the access-control boundary**, composed of two independent controls:

1. **Loopback-only binding.** The HTTP server binds exclusively to `127.0.0.1` and/or `[::1]`.
   This is a **mandate**, not an overridable default: a non-loopback binding is out of scope and
   unsupported. Because only the local user can reach a loopback service, loopback binding *is*
   the authentication/authorization layer — no token, mTLS, or user system is specified.
   Disclosing absolute local paths in responses is acceptable *only* under this assumption.

2. **Path allowlist (`ALLOWED_ROOTS`).** Independent of transport, every `source_tree` and every
   computed `destination` must resolve under a configured root; requests outside the allowlist
   return `403`. `Path.resolve()` dereferences symlinks before the rooting check, so `..`
   escapes and symlink chains that leave the Source Tree are rejected (a symlink whose real
   target escapes is skipped as `unsupported`, FR-6). `ALLOWED_ROOTS` defaults to empty and
   **must be set** in production (SPEC §10/§12).

The two controls are defense-in-depth: loopback limits *who* can call; the allowlist limits
*what* any caller can touch.

## Consequences

**Positive:**

- No credential management: no API keys, tokens, or secrets exist in the design (SPEC §12),
  eliminating a whole class of leak/auth-bug risk.
- Path allowlist is enforced even for a local caller, so a misconfigured `source_tree` or a
  crafted path cannot touch `/etc`, home directories, or escape via symlinks (FR-5/28).
- Symlink deref + rooting check also bounds symlink loops so the walk terminates (NFR-14).

**Negative:**

- The model breaks the moment someone binds non-loopback without adding auth. Mitigated by
  documenting it as a hard mandate and by the path allowlist (which still constrains damage).
- No multi-user isolation: if two local users share a machine, any local user can drive the
  service. Out of scope by the single-owner assumption.
- Absolute paths in error/preview payloads are intentionally not redacted — acceptable only
  because of loopback binding; a future non-loopback deployment would need redaction *and* auth.

**Risks & mitigations:**

- *Misuse (broad binding)* → mandate documented in SPEC §2.1/§12; no auth layer is a deliberate
  consequence of loopback, called out so it is not forgotten.
- *Path traversal / symlink escape* → `Path.resolve()` + `ALLOWED_ROOTS` + per-batch destination
  validation (FR-28, ADR 09).
- *SSRF/egress* → unrelated here (no outbound calls; geocoder is offline — ADR 05).

## Alternatives Considered

### Option A — Add token/mTLS authentication and allow broad binding
Issue a bearer token or mutual TLS; bind `0.0.0.0`.

- **Pros:** Supports remote/multi-client use.
- **Cons:** Introduces secrets to manage (violates the "no secrets" design), token lifecycle,
  and the privacy risk of remote clients enumerating local paths and triggering moves over the
  network — all for a single-user local tool with no stated remote requirement. **Rejected.**
  (Could be layered *on top of* this decision if remote use is ever genuinely required.)

### Option B — OS-level sandbox / container only
Rely solely on filesystem permissions / a sandbox; bind broadly.

- **Cons:** Does not constrain the `source_tree` the service itself is allowed to operate on
  (the service runs as the user and can reach the user's files); still reachable remotely if
  broadly bound. Useful as *additional* hardening, not a substitute for the allowlist + loopback.
  **Rejected as the primary boundary.**

### Option C — Path allowlist only (allow broad binding)
Skip loopback, rely on `ALLOWED_ROOTS`.

- **Cons:** Any reachable client (including remote) could enumerate allowed roots and trigger
  destructive moves on them. The allowlist constrains *scope*, not *who*. **Rejected** without
  loopback.

## Compliance trace

NFR-5 (no side effects before confirm), NFR-7 (local-only: loopback + offline geocoder),
FR-5 (rooted paths), FR-28 (pre-execution destination validation against allowed roots),
FR-31 (confirm is the sole mutating endpoint), FR-35 (undo safety within the tree). Implemented
in SPEC §2.1, §3.1, §10, §12.
