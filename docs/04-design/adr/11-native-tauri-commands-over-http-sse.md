# ADR 11: Native Tauri commands and events replace the HTTP/SSE sidecar

- **Status:** Accepted
- **Date:** 2026-08-16
- **Supersedes:** ADR 01 (local FastAPI service), ADR 08 (in-process jobs + SSE)
- **Requirements:** FR-38, FR-39, FR-41

## Context

v0.5.0 ships a frozen Python FastAPI sidecar (PyInstaller, ~172 MB) spawned by the
Tauri shell on loopback :8765, speaking REST + SSE to the React frontend. The user
directed a full migration to Rust for speed. Keeping an HTTP hop inside a desktop
app is pure overhead: JSON-over-socket serialization, a listening socket to secure,
a second process lifecycle to manage, and a 172 MB binary to bundle.

## Decision

All backend logic moves into the Tauri process:

- **Commands** (`#[tauri::command]`, snake_case) replace the 31 REST routes 1:1
  where possible (`create_run`, `confirm_run`, `undo_last`, …).
- **Events** replace SSE: `run://progress`, `run://state`, `tool://progress`,
  `tool://state`, emitted from a dedicated thread with a ≥250 ms rate limit
  (port of `_EMIT_INTERVAL_S`).
- Long scans run under `tauri::async_runtime::spawn_blocking` (czkawka blocks on
  rayon); cancellation is an `Arc<AtomicBool>` registry wired into czkawka's stop
  flag (FR-54).
- No `tauri-plugin-fs`: all filesystem access stays in Rust; the webview never
  touches the fs. Attack surface shrinks versus the HTTP era.
- Python `backend/` is deleted at cutover (M8); until then it stays frozen as the
  behavioral oracle for the ported tests.

## Consequences

- Single binary, no sockets, no sidecar lifecycle; startup and IPC latency drop.
- The frontend's `api.ts` swaps `fetch`/`EventSource` for `invoke`/`listen` with
  function names preserved to minimize churn.
- Thumbnails return as binary IPC responses (`tauri::ipc::Response`) instead of
  `http://127.0.0.1/media/thumb?path=...` URLs.
- Losing: a browser-openable dev mode (accepted — Tauri dev mode covers it).
